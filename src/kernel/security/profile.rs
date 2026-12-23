use super::capability::Capabilities;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecurityProfile {
    System,
    User,
    BrowserBroker,
    /// Les roles de RENDU : WebContent, WebWorker, ImageDecoder.
    ///
    /// Ils analysent des donnees venues du reseau. Ce sont eux qu'un site
    /// hostile atteint en premier, et ce sont donc eux qui doivent avoir le
    /// moins d'autorite : ni reseau, ni exec, ni peripherique.
    BrowserContent,
    /// Le SEUL role de navigateur qui possede le reseau : RequestServer.
    ///
    /// BOUCHAUD_C6_REQUESTSERVER_N_EST_PAS_UN_RENDU_V1
    ///
    /// Il etait classe `BrowserContent`, exactement comme WebContent. Les deux
    /// avaient donc la meme autorite, et l'architecture ou « le reseau
    /// appartient a RequestServer » ne pouvait pas etre appliquee : lui retirer
    /// le reseau l'aurait casse, le lui laisser l'aurait donne au moteur de
    /// rendu. Les separer est ce qui rend la regle exprimable.
    BrowserNetwork,
    /// BOUCHAUD_JIT_RWX_V1 : un programme installe par root qui execute du code
    /// qu'il ecrit lui-meme : lanceur Java, ou Wine.
    RuntimeJit,
    /// Une application telechargee puis installee par l'utilisateur
    /// (`userland/apps/executables`), ou Wine, qui en execute. Ni systeme ni
    /// peripherique, meme lancee par root.
    Installee,
    Untrusted,
}

fn untrusted_path(image: &str) -> bool {
    image.starts_with("/tmp/")
        || image.starts_with("/var/tmp/")
        || image.contains("/Downloads/")
}

/// Une application installee par l'utilisateur, le lanceur de programmes
/// Windows, ou le lecteur de fonds : il ouvre des scenes venues d'ailleurs. L'emplacement decide, jamais le nom.
fn application_installee(image: &str) -> bool {
    ["/home/atelier/Applications/", "/persist/Applications/", "/Applications/", "/usr/bin/wine", "/usr/lib/wine/", "/usr/lib/frame/"]
        .iter()
        .any(|debut| image.starts_with(debut))
}

fn browser_content_image(image: &str) -> bool {
    image.ends_with("/WebContent")
        || image.ends_with("/WebWorker")
        || image.ends_with("/ImageDecoder")
        // BOUCHAUD_SANDBOX_V1 : le Compositor rejoue les listes d'affichage
        // que WebContent -- donc le script d'un site -- a produites. Il etait
        // classe COURTIER : non sandboxe, avec DEVICE_IO, NET_CONNECT et le
        // droit de lancer des processus. C'est un role de RENDU.
        || image.ends_with("/Compositor")
}

/// `image` est-il un lanceur Java installe sous `/usr/lib/jvm` ?
///
/// Forme EXACTE : `/usr/lib/jvm/<jdk>/bin/java` ou
/// `/usr/lib/jvm/<jdk>/jre/bin/java`, `<jdk>` etant un seul composant non
/// vide. Aucun `.`, `..`, double barre ni autre nom : un `java` copie ailleurs,
/// ou nomme autrement, n'est qu'un programme ordinaire. Le chemin seul ne
/// suffit pas : `policy::accorde_jit_rwx` exige aussi que le fichier et ses
/// repertoires appartiennent a root et ne soient pas inscriptibles par d'autres.
pub fn runtime_java_image(image: &str) -> bool {
    let Some(reste) = image.strip_prefix("/usr/lib/jvm/") else {
        return false;
    };
    let mut morceaux = reste.split('/');
    let Some(jdk) = morceaux.next() else { return false };
    if jdk.is_empty() || jdk == "." || jdk == ".." {
        return false;
    }
    let suite: [Option<&str>; 4] = [morceaux.next(), morceaux.next(), morceaux.next(), morceaux.next()];
    matches!(suite, [Some("bin"), Some("java"), None, None])
        || matches!(suite, [Some("jre"), Some("bin"), Some("java"), None])
}

/// `image` est-il le lanceur de programmes Windows du systeme ?
///
/// Wine charge un `.exe` comme le fait Windows : chaque section est posee, puis
/// ses imports ecrits dans des pages deja executables. Deux chemins EXACTS, ceux
/// du paquet ; le `wineserver`, qui n'execute aucun code Windows, n'en est pas.
/// Comme pour Java, `policy::lanceur_jit_de_confiance` exige en plus que root
/// possede le fichier et ses repertoires.
pub fn runtime_wine_image(image: &str) -> bool {
    matches!(image, "/usr/bin/wine" | "/usr/bin/wine-preloader")
}

/// Les seules images qui peuvent recevoir `JIT_RWX`.
pub fn runtime_jit_image(image: &str) -> bool {
    runtime_java_image(image) || runtime_wine_image(image)
}

fn browser_network_image(image: &str) -> bool {
    image.ends_with("/RequestServer")
}

/// Le nom de fichier d'un chemin.
fn nom_de_fichier(image: &str) -> &str {
    match image.rsplit_once('/') {
        Some((_, nom)) => nom,
        None => image,
    }
}

/// Les noms de programme qui recoivent le profil de courtier.
///
/// BOUCHAUD_C24_LE_NOM_REELLEMENT_LIVRE
///
/// `BouchaudBrowserHost` est le nom du binaire construit et copie dans
/// l'image par `tools/ci/run_ladybird_browser_host.sh`. Il n'etait reconnu
/// par aucune des deux tables du navigateur : `ends_with("/BrowserHost")`
/// echoue dessus, parce que le caractere qui precede n'est pas une barre
/// oblique mais un `d`.
const NOMS_DE_COURTIER: [&str; 4] = [
    "bo-navigateur",
    "BrowserHost",
    "BouchaudBrowserHost",
    "WebDriver",
];

/// Les repertoires depuis lesquels un courtier peut etre lance.
///
/// BOUCHAUD_C24_LA_RACINE_DU_RAMFS_EST_UN_EMPLACEMENT_DE_CONFIANCE
///
/// La regle exigeait le chemin exact `/usr/bin/bo-navigateur`. Or le bureau
/// lance `gui::client::CHEMIN_NAVIGATEUR`, qui vaut `/bo-navigateur` : le
/// binaire est deplie a la RACINE du RAMFS. Le courtier tournait donc avec le
/// profil par defaut, sans les droits que son role exige.
///
/// `supervision_corps.rs` avait deja ete corrige pour cette meme raison, avec
/// un commentaire qui l'explique ; cette table-ci ne l'avait pas ete. C'est
/// exactement la divergence que `tools/ladybird/test_roles_livres.rs` refuse
/// desormais.
///
/// L'EMPLACEMENT L'EMPORTE TOUJOURS SUR LE NOM : `untrusted_path` est
/// consultee avant, et un binaire copie dans `/tmp` ne devient pas courtier
/// en s'appelant `BouchaudBrowserHost`.
const REPERTOIRES_DE_COURTIER: [&str; 3] = ["/", "/usr/bin/", "/usr/libexec/ladybird/"];

fn trusted_browser_broker_image(image: &str) -> bool {
    let nom = nom_de_fichier(image);
    if !NOMS_DE_COURTIER.iter().any(|connu| *connu == nom) {
        return false;
    }
    let repertoire = &image[..image.len() - nom.len()];
    REPERTOIRES_DE_COURTIER.iter().any(|connu| *connu == repertoire)
}

pub fn classify(image: &str, uid: u32) -> SecurityProfile {
    // Location wins over name. A binary copied into /tmp cannot become a broker
    // merely by calling itself BrowserHost.
    if untrusted_path(image) {
        return SecurityProfile::Untrusted;
    }

    // Avant les roles du navigateur : une application qui s'appelle
    // `RequestServer` ou `bo-navigateur` reste une application.
    if runtime_jit_image(image) {
        return SecurityProfile::RuntimeJit;
    }

    if application_installee(image) {
        return SecurityProfile::Installee;
    }

    if browser_content_image(image) {
        return SecurityProfile::BrowserContent;
    }

    if browser_network_image(image) {
        return SecurityProfile::BrowserNetwork;
    }

    if trusted_browser_broker_image(image) {
        return SecurityProfile::BrowserBroker;
    }

    if uid == 0 {
        SecurityProfile::System
    } else {
        SecurityProfile::User
    }
}

pub const fn capabilities(profile: SecurityProfile) -> Capabilities {
    match profile {
        SecurityProfile::System => Capabilities::ALL,
        SecurityProfile::User => Capabilities(
            Capabilities::EXEC.0
                | Capabilities::IPC_TRANSFER.0
                | Capabilities::NET_CONNECT.0
                | Capabilities::SECRETS.0
        ),
        SecurityProfile::BrowserBroker => Capabilities(
            Capabilities::EXEC.0
                | Capabilities::JIT.0
                | Capabilities::DEVICE_IO.0
                | Capabilities::IPC_TRANSFER.0
                | Capabilities::NET_CONNECT.0
                | Capabilities::SECRETS.0
        ),
        // Le rendu garde EXEC comme AUTORITE D'IMAGE -- c'est ce que le
        // courtier consulte pour avoir le droit de LANCER un WebContent. Ce
        // qu'il n'a pas, c'est le droit d'exec en tant qu'APPELANT :
        // `execution::appelant_peut_executer` le refuse, et c'est la que se
        // joue la difference entre « ce binaire peut etre lance » et « ce
        // processus peut lancer ».
        SecurityProfile::BrowserContent => Capabilities(
            Capabilities::EXEC.0
                | Capabilities::JIT.0
                | Capabilities::IPC_TRANSFER.0
        ),
        // RequestServer : le reseau, et rien d'autre. Pas de JIT -- il
        // n'execute aucun script --, pas de peripherique.
        SecurityProfile::BrowserNetwork => Capabilities(
            Capabilities::EXEC.0
                | Capabilities::IPC_TRANSFER.0
                | Capabilities::NET_CONNECT.0
        ),
        // BOUCHAUD_JIT_RWX_V1 : ce qu'un programme Java ordinaire utilise --
        // lancer d'autres processus (un lanceur de jeu lance la JVM du jeu),
        // le reseau, le JIT. `JIT_RWX` n'est PAS ici : il ne passe pas par
        // l'intersection des capacites, il est accorde a part, apres
        // verification du proprietaire (`policy::accorde_jit_rwx`).
        SecurityProfile::Installee => Capabilities(
            Capabilities::EXEC.0
                | Capabilities::JIT.0
                | Capabilities::IPC_TRANSFER.0
                | Capabilities::NET_CONNECT.0
        ),
        // `SECRETS` : l'IDE est un programme Java, et lance Git et Claude.
        SecurityProfile::RuntimeJit => Capabilities(
            capabilities(SecurityProfile::Installee).0 | Capabilities::SECRETS.0
        ),
        SecurityProfile::Untrusted => Capabilities::EXEC,
    }
}

/// Ce profil peut-il recevoir `JIT_RWX` ? Jamais sous `no_new_privs` : un
/// processus sandboxe ne gagne aucune autorite en executant `java`.
pub const fn eligible_jit_rwx(profile: SecurityProfile, no_new_privs: bool) -> bool {
    matches!(profile, SecurityProfile::RuntimeJit) && !no_new_privs
}

/// Le plafond de droits d'une image. Wine partage le profil de Java, mais il
/// execute des programmes telecharges : jamais `SECRETS`.
fn capacites_image(image: &str, uid: u32) -> Capabilities {
    let plafond = capabilities(classify(image, uid));
    if runtime_wine_image(image) { plafond.without(Capabilities::SECRETS) } else { plafond }
}

/// Authority available to a brand-new process from its login identity.  A
/// non-root process can therefore never gain DEVICE_IO by choosing a special
/// executable name/path; a root-launched trusted broker can deliberately drop
/// from ALL to the broker set.
pub fn initial_capabilities(image: &str, uid: u32) -> Capabilities {
    let ambient = if uid == 0 {
        Capabilities::ALL
    } else {
        capabilities(SecurityProfile::User)
    };
    ambient.intersection(capacites_image(image, uid))
}

/// Every ordinary security-domain transition is monotonic.  Exec, identity
/// changes and sandboxing may remove authority but never manufacture a bit that
/// the process did not already own.
/// BOUCHAUD_HERITAGE_APRES_EXEC_V1 : ce que devient un contexte de securite
/// quand son image change (exec), a partir de l'etat qu'il portait avant :
/// profil reclasse depuis la nouvelle image, droits INTERSECTES (un exec ne
/// gagne rien), `no_new_privs` monotone (pose par un role sandboxe, jamais
/// retire). C'est aussi ce que subit un fils de `fork`/`posix_spawn` qui a
/// deja execute son image quand le pere lui transmet son contexte.
pub fn transition_exec(
    capacites: Capabilities,
    no_new_privs: bool,
    nouvelle_image: &str,
    euid: u32,
) -> (SecurityProfile, Capabilities, bool) {
    let nouveau = classify(nouvelle_image, euid);
    (nouveau, capacites.intersection(capacites_image(nouvelle_image, euid)), no_new_privs || sandboxe(nouveau))
}

pub const fn transition_capabilities(
    current: Capabilities,
    wanted: SecurityProfile,
) -> Capabilities {
    current.intersection(capabilities(wanted))
}

/// Ce profil est-il SANDBOXE ?
///
/// Un role sandboxe traite des donnees venues du reseau, ou vient d'un
/// emplacement qui n'est pas de confiance. Il porte `no_new_privs` d'office,
/// n'a pas le droit d'exec en tant qu'appelant, et son acces au systeme de
/// fichiers est restreint a des chemins nommes.
///
/// Le rendre explicite evite que chaque controle reconstruise sa propre liste
/// -- et qu'un profil ajoute plus tard soit oublie dans l'une d'elles.
pub const fn sandboxe(profile: SecurityProfile) -> bool {
    matches!(
        profile,
        SecurityProfile::BrowserContent
            | SecurityProfile::BrowserNetwork
            | SecurityProfile::Untrusted
    )
}
