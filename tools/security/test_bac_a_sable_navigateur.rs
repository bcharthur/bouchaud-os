//! Preuve hote du bac a sable des roles du navigateur.
//!
//! Les modules de production sont inclus tels quels. Ce qui est mis a
//! l'epreuve ici n'est pas ce qui est PERMIS -- cela, un systeme sans aucune
//! verification le fait aussi -- mais ce qui doit etre REFUSE.
//!
//! # Les deux defauts que ces tests ont attrapes
//!
//! 1. RequestServer etait classe `BrowserContent`, exactement comme
//!    WebContent. Les deux avaient donc la meme autorite, et l'architecture ou
//!    « le reseau appartient a RequestServer » ne pouvait pas etre appliquee :
//!    retirer le reseau au profil aurait casse RequestServer, le lui laisser
//!    l'aurait donne au moteur de rendu.
//!
//! 2. Seules les sockets BRUTES demandaient un droit. Toute autre socket etait
//!    ouverte a tout le monde -- un moteur de rendu compromis pouvait donc
//!    ouvrir une connexion TCP vers n'importe quel hote, ce qui transforme une
//!    faille d'analyse HTML en canal de sortie.

#![allow(dead_code)]

extern crate alloc;

mod capability {
    include!("../../src/kernel/security/capability.rs");
}
mod credentials {
    include!("../../src/kernel/security/credentials.rs");
}
mod profile {
    include!("../../src/kernel/security/profile.rs");
}
mod chemins {
    include!("../../src/kernel/security/chemins.rs");
}

use capability::Capabilities;
use chemins::{
    ecriture_permise, lecture_permise, DOSSIER_TELECHARGEMENTS, MAGASIN_DU_CHROME,
    PROFIL_NAVIGATEUR,
};
use profile::{
    capabilities, classify, initial_capabilities, sandboxe, transition_capabilities,
    SecurityProfile,
};

const UTILISATEUR: u32 = 1000;
const ROOT: u32 = 0;

// --- Ce que le controle reseau fait, reproduit a l'identique ----------------

const AF_PACKET: u32 = 17;
const SOCK_TYPE_MASK: u32 = 0xf;
const SOCK_RAW: u32 = 3;
const SOCK_STREAM: u32 = 1;
const AF_INET: u32 = 2;

/// La regle de `security::network::socket_allowed`, sans le `Snapshot` que
/// seul le noyau sait construire.
fn socket_permise(caps: Capabilities, domaine: u32, genre: u32) -> bool {
    if !caps.contains(Capabilities::NET_CONNECT) {
        return false;
    }
    let brute = genre & SOCK_TYPE_MASK == SOCK_RAW || domaine == AF_PACKET;
    !brute || caps.contains(Capabilities::NETWORK_ADMIN)
}

/// La regle de `security::execution::appelant_peut_executer`.
fn appelant_peut_executer(profil: SecurityProfile) -> bool {
    matches!(
        profil,
        SecurityProfile::System | SecurityProfile::User | SecurityProfile::BrowserBroker
    )
}

fn caps_de(image: &str) -> Capabilities {
    initial_capabilities(image, UTILISATEUR)
}

// ---------------------------------------------------------------------------
// La classification : chaque role a le SIEN.
// ---------------------------------------------------------------------------

#[test]
fn chaque_role_du_navigateur_a_son_profil() {
    for image in [
        "/usr/libexec/ladybird/WebContent",
        "/usr/libexec/ladybird/WebWorker",
        "/usr/libexec/ladybird/ImageDecoder",
    ] {
        assert_eq!(
            classify(image, UTILISATEUR), SecurityProfile::BrowserContent,
            "{image} est un role de RENDU"
        );
    }
    assert_eq!(
        classify("/usr/libexec/ladybird/RequestServer", UTILISATEUR),
        SecurityProfile::BrowserNetwork,
        "RequestServer POSSEDE le reseau : le classer comme un rendu rendait la \
         regle inexprimable"
    );
    assert_eq!(
        classify("/usr/libexec/ladybird/BrowserHost", UTILISATEUR),
        SecurityProfile::BrowserBroker
    );
}

/// L'emplacement l'emporte sur le nom. Un binaire copie dans /tmp ne devient
/// pas RequestServer en s'appelant ainsi.
#[test]
fn l_emplacement_l_emporte_sur_le_nom() {
    assert_eq!(
        classify("/tmp/RequestServer", UTILISATEUR), SecurityProfile::Untrusted
    );
    assert_eq!(
        classify("/var/tmp/BrowserHost", ROOT), SecurityProfile::Untrusted
    );
}

// ---------------------------------------------------------------------------
// LE RESEAU : au seul proprietaire.
// ---------------------------------------------------------------------------

/// LE CAS QUI N'ETAIT PAS COUVERT : une socket TCP ordinaire depuis un moteur
/// de rendu.
#[test]
fn un_moteur_de_rendu_ne_peut_pas_ouvrir_de_socket() {
    let rendu = caps_de("/usr/libexec/ladybird/WebContent");
    assert!(
        !socket_permise(rendu, AF_INET, SOCK_STREAM),
        "un WebContent compromis pouvait parler a n'importe quel hote : c'est \
         une faille d'analyse HTML transformee en canal de sortie"
    );
    assert!(!socket_permise(rendu, AF_INET, SOCK_RAW));
    assert!(!socket_permise(rendu, AF_PACKET, SOCK_STREAM));
}

#[test]
fn le_serveur_de_requetes_garde_le_reseau() {
    let reseau = caps_de("/usr/libexec/ladybird/RequestServer");
    assert!(
        socket_permise(reseau, AF_INET, SOCK_STREAM),
        "RequestServer POSSEDE le reseau : le lui retirer casserait le navigateur"
    );
    assert!(
        !socket_permise(reseau, AF_INET, SOCK_RAW),
        "mais pas les sockets brutes : il n'a aucune raison de forger des paquets"
    );
    assert!(!socket_permise(reseau, AF_PACKET, SOCK_STREAM));
}

#[test]
fn les_roles_legitimes_gardent_leur_reseau() {
    for (image, uid) in [
        ("/usr/bin/curl", UTILISATEUR),
        ("/usr/libexec/ladybird/BrowserHost", UTILISATEUR),
        ("/usr/libexec/ladybird/BrowserHost", ROOT),
    ] {
        let caps = initial_capabilities(image, uid);
        assert!(
            socket_permise(caps, AF_INET, SOCK_STREAM),
            "{image} doit garder le reseau : une regle qui casse tout n'est pas \
             appliquee, elle est desactivee"
        );
    }
    // Root garde tout, sockets brutes comprises.
    let systeme = initial_capabilities("/usr/sbin/quelque-chose", ROOT);
    assert!(socket_permise(systeme, AF_INET, SOCK_RAW));
}

#[test]
fn un_binaire_non_fiable_n_a_pas_le_reseau() {
    let caps = caps_de("/tmp/charge-utile");
    assert!(!socket_permise(caps, AF_INET, SOCK_STREAM));
}

// ---------------------------------------------------------------------------
// L'EXEC : les deux moities de la question.
// ---------------------------------------------------------------------------

/// Le courtier doit pouvoir LANCER un WebContent. La capacite `EXEC` du profil
/// de la CIBLE est ce qui l'autorise, et elle doit rester.
#[test]
fn le_courtier_peut_lancer_un_moteur_de_rendu() {
    assert!(
        capabilities(SecurityProfile::BrowserContent).contains(Capabilities::EXEC),
        "sans EXEC sur l'image, le courtier ne pourrait plus lancer WebContent"
    );
    assert!(appelant_peut_executer(SecurityProfile::BrowserBroker));
}

/// Et le moteur de rendu, lui, ne doit rien pouvoir lancer. C'est l'autre
/// moitie de la question, et elle n'etait posee NULLE PART.
#[test]
fn un_moteur_de_rendu_ne_peut_rien_lancer() {
    for profil in [
        SecurityProfile::BrowserContent,
        SecurityProfile::BrowserNetwork,
        SecurityProfile::Untrusted,
    ] {
        assert!(
            !appelant_peut_executer(profil),
            "{profil:?} pouvait lancer n'importe quel binaire du systeme : la \
             verification ne regardait jamais QUI appelait"
        );
    }
}

#[test]
fn les_roles_legitimes_peuvent_encore_lancer() {
    assert!(appelant_peut_executer(SecurityProfile::System));
    assert!(appelant_peut_executer(SecurityProfile::User));
    assert!(appelant_peut_executer(SecurityProfile::BrowserBroker));
}

// ---------------------------------------------------------------------------
// LES PERIPHERIQUES.
// ---------------------------------------------------------------------------

#[test]
fn aucun_role_de_navigateur_hors_courtier_n_ouvre_de_peripherique() {
    for image in [
        "/usr/libexec/ladybird/WebContent",
        "/usr/libexec/ladybird/WebWorker",
        "/usr/libexec/ladybird/ImageDecoder",
        "/usr/libexec/ladybird/RequestServer",
    ] {
        assert!(
            !caps_de(image).contains(Capabilities::DEVICE_IO),
            "{image} ne doit pas pouvoir ouvrir un peripherique arbitraire"
        );
    }
    // Le courtier, lui, en a besoin : c'est lui qui tient l'affichage. Mais il
    // ne l'obtient que de l'autorite AMBIANTE de son lanceur : un courtier
    // lance par un utilisateur ordinaire ne gagne pas DEVICE_IO en s'appelant
    // BrowserHost.
    assert!(
        !caps_de("/usr/libexec/ladybird/BrowserHost").contains(Capabilities::DEVICE_IO),
        "un utilisateur ordinaire ne fabrique pas DEVICE_IO par le nom de son \
         binaire"
    );
    assert!(
        initial_capabilities("/usr/libexec/ladybird/BrowserHost", ROOT)
            .contains(Capabilities::DEVICE_IO),
        "lance par root, le courtier garde de quoi tenir l'affichage"
    );

    // Et meme lance par root, un role de RENDU ne l'obtient pas.
    assert!(
        !initial_capabilities("/usr/libexec/ladybird/WebContent", ROOT)
            .contains(Capabilities::DEVICE_IO)
    );
}

// ---------------------------------------------------------------------------
// L'ACQUISITION DE PRIVILEGES.
// ---------------------------------------------------------------------------

/// Aucun role sandboxe ne doit pouvoir changer d'identite ni administrer.
#[test]
fn aucun_role_sandboxe_n_acquiert_de_privilege() {
    for image in [
        "/usr/libexec/ladybird/WebContent",
        "/usr/libexec/ladybird/RequestServer",
        "/tmp/charge-utile",
    ] {
        let caps = caps_de(image);
        for interdit in [
            Capabilities::SET_IDENTITY,
            Capabilities::SYSTEM_ADMIN,
            Capabilities::FS_ADMIN,
            Capabilities::NETWORK_ADMIN,
            Capabilities::PROCESS_CONTROL,
            Capabilities::DEBUG,
            Capabilities::EXEC_UNTRUSTED,
        ] {
            assert!(
                !caps.contains(interdit),
                "{image} ne doit pas porter {interdit:?}"
            );
        }
    }
}

/// `no_new_privs` est pose PAR LE PROFIL, pas demande par le programme.
///
/// Le demander soi-meme suppose que le programme le fasse -- or c'est
/// precisement celui dont on suppose qu'il peut etre compromis.
#[test]
fn un_role_sandboxe_porte_no_new_privs_d_office() {
    assert!(sandboxe(SecurityProfile::BrowserContent));
    assert!(sandboxe(SecurityProfile::BrowserNetwork));
    assert!(sandboxe(SecurityProfile::Untrusted));
    assert!(!sandboxe(SecurityProfile::System));
    assert!(!sandboxe(SecurityProfile::User));
    assert!(
        !sandboxe(SecurityProfile::BrowserBroker),
        "le courtier lance des processus et tient l'affichage : le sandboxer \
         comme un rendu casserait le navigateur"
    );
}

/// Meme lance par root, un role de navigateur ne remonte pas.
#[test]
fn root_ne_releve_pas_un_role_sandboxe() {
    for image in [
        "/usr/libexec/ladybird/WebContent",
        "/usr/libexec/ladybird/RequestServer",
    ] {
        let caps = initial_capabilities(image, ROOT);
        assert!(!caps.contains(Capabilities::SYSTEM_ADMIN));
        assert!(!caps.contains(Capabilities::DEVICE_IO));
        assert!(
            !caps.contains(Capabilities::NETWORK_ADMIN),
            "{image} lance par root ne doit pas gagner l'administration reseau"
        );
    }
}

/// Une transition ne fabrique jamais d'autorite, quelle que soit sa direction.
#[test]
fn une_transition_ne_fabrique_jamais_de_reseau() {
    let rendu = caps_de("/usr/libexec/ladybird/WebContent");
    assert!(!rendu.contains(Capabilities::NET_CONNECT));

    // Le rendu tente de devenir RequestServer : il n'y gagne pas le reseau.
    let tentative = transition_capabilities(rendu, SecurityProfile::BrowserNetwork);
    assert!(
        !tentative.contains(Capabilities::NET_CONNECT),
        "un exec vers RequestServer ne doit pas donner le reseau a qui ne \
         l'avait pas"
    );

    // Et dans l'autre sens, RequestServer qui tombe vers le rendu le PERD.
    let reseau = caps_de("/usr/libexec/ladybird/RequestServer");
    let degrade = transition_capabilities(reseau, SecurityProfile::BrowserContent);
    assert!(!degrade.contains(Capabilities::NET_CONNECT));
}

/// `Capabilities::ALL` doit contenir le nouveau droit : un droit hors de ALL
/// serait invisible a root, et la regle « root peut tout » deviendrait fausse
/// sans que rien ne le dise.
#[test]
fn le_droit_reseau_fait_partie_de_toute_l_autorite() {
    assert!(Capabilities::ALL.contains(Capabilities::NET_CONNECT));
    assert!(capabilities(SecurityProfile::System).contains(Capabilities::NET_CONNECT));
}

// ---------------------------------------------------------------------------
// Le profil persistant : qui y ecrit, et surtout qui n'y ecrit pas
//
// BOUCHAUD_C19_PROFIL_PERSISTANT_DU_NAVIGATEUR
//
// La couche plateforme du portage demandait un profil sur `/persist`, et le bac
// a sable ne connaissait que `/tmp`. RequestServer se voyait donc refuser son
// propre magasin -- soixante-cinq refus par session, aucun cache HTTP, aucun
// HSTS conserve d'un demarrage a l'autre.
//
// Ce que ces tests gardent n'est pas l'autorisation. C'est le REFUS : que
// l'ouverture faite pour RequestServer ne s'etende pas au moteur de rendu, qui
// est le processus qu'un site hostile atteint en premier. Un rendu compromis
// qui pourrait ecrire sur `/persist` survivrait a un redemarrage.
// ---------------------------------------------------------------------------

// BOUCHAUD_PROFIL_XDG_V1 : le profil `default` d'upstream sous
// `XDG_CACHE_HOME`, plus `--profile-path`.
const CACHE_ALT_SVC: &str = "/persist/ladybird/cache/Ladybird/Profiles/default/alt-svc-cache.txt";

#[test]
fn le_serveur_de_requetes_possede_son_cache_et_rien_d_autre_du_profil() {
    // Le chemin exact que le journal montrait refuse, soixante-cinq fois.
    assert!(lecture_permise(SecurityProfile::BrowserNetwork, CACHE_ALT_SVC));
    assert!(ecriture_permise(SecurityProfile::BrowserNetwork, CACHE_ALT_SVC));
    assert!(ecriture_permise(
        SecurityProfile::BrowserNetwork,
        "/persist/ladybird/cache/Ladybird/Profiles/default/Cache/index.db-wal"
    ));
    // BOUCHAUD_PROFIL_PAR_ROLE_V1 : la base SQL (cookies, stockage local) et
    // les reglages appartiennent au processus navigateur. RequestServer n'y
    // lit ni n'y ecrit plus rien, et ne peut plus ecrire a la racine du profil.
    for interdit in [
        "/persist/ladybird/data/Ladybird/Profiles/default/Ladybird.db",
        "/persist/ladybird/data/Ladybird/Profiles/default/Ladybird.db-wal",
        "/persist/ladybird/config/Ladybird/Profiles/default/Settings.json",
        "/persist/ladybird/data",
        "/persist/ladybird/config",
        "/persist/ladybird/ailleurs",
    ] {
        assert!(!lecture_permise(SecurityProfile::BrowserNetwork, interdit), "lecture {interdit}");
        assert!(!ecriture_permise(SecurityProfile::BrowserNetwork, interdit), "ecriture {interdit}");
    }
    assert!(!ecriture_permise(SecurityProfile::BrowserNetwork, PROFIL_NAVIGATEUR));
    assert!(!ecriture_permise(SecurityProfile::BrowserNetwork, "/persist/ladybird/cache-vole/x"));
}

// BOUCHAUD_PROFIL_PAR_ROLE_V1 : en mode EPHEMERE le profil vit sous `/tmp`,
// que tous les roles sandboxes lisent et ecrivent. Ses racines restent
// privees : le rendu n'y voit rien, le role reseau n'y voit que son cache.
#[test]
fn le_profil_ephemere_sous_tmp_reste_prive() {
    let rendus = [SecurityProfile::BrowserContent, SecurityProfile::Untrusted];
    for chemin in [
        "/tmp/ladybird-data/Ladybird/Profiles/default/Ladybird.db",
        "/tmp/ladybird-config/Ladybird/Profiles/default/Settings.json",
        "/tmp/ladybird-cache/Ladybird/Profiles/default/Cache/index.db",
        "/tmp/ladybird/.config",
        "/tmp/ladybird-data",
        "/tmp/ladybird-cache",
    ] {
        for profil in rendus {
            assert!(!lecture_permise(profil, chemin), "{profil:?} lit {chemin}");
            assert!(!ecriture_permise(profil, chemin), "{profil:?} ecrit {chemin}");
        }
    }
    let cache = "/tmp/ladybird-cache/Ladybird/Profiles/default/Cache/index.db";
    assert!(lecture_permise(SecurityProfile::BrowserNetwork, cache));
    assert!(ecriture_permise(SecurityProfile::BrowserNetwork, cache));
    for interdit in ["/tmp/ladybird-data/Ladybird/Profiles/default/Ladybird.db", "/tmp/ladybird-config/x", "/tmp/ladybird/x"] {
        assert!(!lecture_permise(SecurityProfile::BrowserNetwork, interdit), "{interdit}");
        assert!(!ecriture_permise(SecurityProfile::BrowserNetwork, interdit), "{interdit}");
    }
    // Ce qui n'est PAS le profil reste commun : runtime, voisins de nom.
    for profil in [SecurityProfile::BrowserContent, SecurityProfile::BrowserNetwork] {
        assert!(ecriture_permise(profil, "/tmp/ladybird-runtime/socket"));
        assert!(ecriture_permise(profil, "/tmp/ladybird-cachex/y"));
        assert!(ecriture_permise(profil, "/tmp/fontconfig/cache"));
    }
}

// BOUCHAUD_MKDIR_EEXIST_AVANT_EACCES_V1 : `mkdir` d'un ancetre existant rend
// EEXIST quand le role le VOIT (`filesystem::existence_visible`). Le role
// reseau doit voir chaque ancetre de son profil -- sinon
// `Core::Directory::ensure_directory` echoue sur `/persist` et le cache disque
// n'est jamais cree --, et un rendu ne doit voir aucun d'eux : `mkdir` ne
// devient pas un oracle d'existence pour lui.
#[test]
fn le_role_reseau_voit_chaque_ancetre_de_son_profil_et_un_rendu_aucun() {
    let cache = "/persist/ladybird/cache/Ladybird/Profiles/default/Cache";
    let mut ancetre = String::new();
    for morceau in cache.split('/').filter(|m| !m.is_empty()) {
        ancetre.push('/');
        ancetre.push_str(morceau);
        assert!(
            lecture_permise(SecurityProfile::BrowserNetwork, &ancetre),
            "le role reseau ne voit pas {ancetre}"
        );
        for rendu in [SecurityProfile::BrowserContent] {
            if ancetre.starts_with("/persist") {
                assert!(!lecture_permise(rendu, &ancetre), "un rendu voit {ancetre}");
            }
        }
    }
    // Ce que le role reseau ne voit pas reste un refus, existant ou non.
    for invisible in ["/persist/Downloads", "/persist/Downloads/x", "/persist/ladybird-chrome", "/"] {
        assert!(!lecture_permise(SecurityProfile::BrowserNetwork, invisible), "{invisible}");
    }
}

// BOUCHAUD_AUDIO_DSP_V1 : le rendu ECRIT sur /dev/dsp, et rien de plus.
#[test]
fn le_rendu_ecrit_sur_dev_dsp_et_rien_de_plus() {
    assert!(ecriture_permise(SecurityProfile::BrowserContent, "/dev/dsp"));
    // Pas de lecture : une capture future ne serait pas accordee par accident.
    assert!(!lecture_permise(SecurityProfile::BrowserContent, "/dev/dsp"));
    // Ni les autres noms du peripherique, ni un voisin de nom.
    for autre in ["/dev/dsp0", "/dev/audio", "/dev/sound/dsp", "/dev/dspx", "/dev/dsp/x"] {
        assert!(!ecriture_permise(SecurityProfile::BrowserContent, autre), "{autre}");
    }
    // Ni le role reseau.
    assert!(!ecriture_permise(SecurityProfile::BrowserNetwork, "/dev/dsp"));
}

#[test]
fn un_moteur_de_rendu_n_ecrit_rien_de_persistant() {
    // LE test de ce chantier. WebContent, WebWorker et ImageDecoder analysent
    // ce qui vient du reseau : leur donner un octet d'ecriture persistante
    // transformerait une faille d'analyse en implantation durable.
    for chemin in [
        CACHE_ALT_SVC,
        "/persist/ladybird/data/cookies.sqlite",
        PROFIL_NAVIGATEUR,
        "/persist",
        // Voisin de nom du dossier de telechargement, qui lui EST ouvert :
        // c'est exactement la ou un prefixe mal compare ferait un trou.
        "/persist/Downloads-vole/charge.exe",
    ] {
        assert!(
            !ecriture_permise(SecurityProfile::BrowserContent, chemin),
            "un role de rendu ne doit pas pouvoir ecrire {}",
            chemin
        );
        assert!(
            !lecture_permise(SecurityProfile::BrowserContent, chemin),
            "un role de rendu ne doit meme pas pouvoir lire {}",
            chemin
        );
    }
}

#[test]
fn aucun_role_sandboxe_n_atteint_le_depot_ni_le_magasin_du_chrome() {
    // BOUCHAUD_UI_V1 / BOUCHAUD_SANDBOX_V1
    //
    // Le depot de telechargements et le magasin du chrome (historique,
    // favoris) etaient ouverts au RENDU parce que le chrome vivait dans
    // WebContent. Il vit maintenant dans le processus navigateur, qui n'est
    // pas sandboxe : aucun role sandboxe ne doit plus y lire ni y ecrire.
    // C'est le test qui echouera le jour ou quelqu'un rouvrira ce droit « pour
    // simplifier ».
    for profil in [
        SecurityProfile::BrowserContent,
        SecurityProfile::BrowserNetwork,
        SecurityProfile::Untrusted,
    ] {
        for chemin in [
            DOSSIER_TELECHARGEMENTS,
            "/persist/Downloads/rapport.pdf",
            "/home/atelier/Downloads/rapport.pdf",
            MAGASIN_DU_CHROME,
            "/persist/ladybird-chrome/favoris",
            "/persist/ladybird-chrome/historique",
            "/persist/Downloads-vole/charge.exe",
            "/persist/ladybird-chrome-vole/favoris",
        ] {
            assert!(
                !ecriture_permise(profil, chemin),
                "{:?} ne doit pas pouvoir ecrire {}",
                profil,
                chemin
            );
            assert!(
                !lecture_permise(profil, chemin),
                "{:?} ne doit pas pouvoir lire {}",
                profil,
                chemin
            );
        }
    }
}

#[test]
fn le_compositor_est_un_role_de_rendu_confine() {
    // BOUCHAUD_SANDBOX_V1 : le Compositor rejoue des listes d'affichage
    // produites par le script d'un site. Il etait classe courtier (non
    // sandboxe, DEVICE_IO, NET_CONNECT).
    for image in ["/usr/libexec/ladybird/Compositor", "/Compositor"] {
        let profil = classify(image, UTILISATEUR);
        assert_eq!(profil, SecurityProfile::BrowserContent, "{}", image);
        assert!(sandboxe(profil));
        let droits = initial_capabilities(image, 0);
        assert!(!droits.contains(Capabilities::NET_CONNECT), "{} : reseau", image);
        assert!(!droits.contains(Capabilities::DEVICE_IO), "{} : peripheriques", image);
    }
    for chemin in [CACHE_ALT_SVC, PROFIL_NAVIGATEUR, "/persist/Downloads/x"] {
        assert!(!ecriture_permise(classify("/usr/libexec/ladybird/Compositor", UTILISATEUR), chemin));
    }
    // Le processus navigateur, lui, reste le courtier.
    assert_eq!(
        classify("/usr/libexec/ladybird/BouchaudBrowserHost", 0),
        SecurityProfile::BrowserBroker
    );
}

#[test]
fn un_binaire_non_fiable_reste_dehors() {
    for chemin in [CACHE_ALT_SVC, PROFIL_NAVIGATEUR, "/persist"] {
        assert!(!lecture_permise(SecurityProfile::Untrusted, chemin));
        assert!(!ecriture_permise(SecurityProfile::Untrusted, chemin));
    }
}

#[test]
fn la_racine_du_volume_persistant_n_est_inscriptible_par_personne() {
    // `/persist` est LISIBLE pour RequestServer -- un magasin qui verifie
    // d'abord que son volume existe echouerait sinon avant d'atteindre son
    // propre sous-arbre -- mais sa racine appartient a la couche plateforme,
    // qui n'est pas sandboxee.
    assert!(lecture_permise(SecurityProfile::BrowserNetwork, "/persist"));
    assert!(!ecriture_permise(SecurityProfile::BrowserNetwork, "/persist"));
    assert!(!ecriture_permise(SecurityProfile::BrowserNetwork, "/persist/Downloads"));
    assert!(!ecriture_permise(SecurityProfile::BrowserNetwork, "/persist/autre"));
}

#[test]
fn un_voisin_de_nom_n_est_pas_un_descendant() {
    // La comparaison va jusqu'au separateur. Sans cela, `/persist/ladybird-vole`
    // passerait pour un descendant de `/persist/ladybird`, et le prefixe
    // accorde ouvrirait ses voisins de nom -- la facon classique de
    // transformer une autorisation en trou.
    assert!(!ecriture_permise(
        SecurityProfile::BrowserNetwork,
        "/persist/ladybird-vole/charge"
    ));
    assert!(!lecture_permise(
        SecurityProfile::BrowserNetwork,
        "/persist/ladybird-vole/charge"
    ));
    // Et la reciproque, pour que le test ne passe pas en refusant tout.
    assert!(ecriture_permise(
        SecurityProfile::BrowserNetwork,
        "/persist/ladybird/cache/x"
    ));
}

#[test]
fn le_profil_persistant_n_ouvre_rien_d_autre() {
    // Le droit accorde a RequestServer porte sur UN sous-arbre. Il ne doit pas
    // avoir elargi le reste du bac a sable au passage.
    for chemin in ["/usr/bin/sh", "/etc/passwd", "/root/.ssh/id_rsa", "/dev/fb0"] {
        assert!(
            !ecriture_permise(SecurityProfile::BrowserNetwork, chemin),
            "{} ne doit pas devenir inscriptible",
            chemin
        );
    }
    // Ce qui etait deja lisible le reste, pour tous les roles sandboxes.
    for profil in [
        SecurityProfile::BrowserNetwork,
        SecurityProfile::BrowserContent,
        SecurityProfile::Untrusted,
    ] {
        assert!(lecture_permise(profil, "/usr/share/ladybird/fonts"));
        assert!(ecriture_permise(profil, "/tmp/ladybird-runtime/socket"));
    }
}

/// BOUCHAUD_SECRETS_V1 : les chemins fermes a une application installee.
#[test]
fn les_identifiants_et_le_systeme_sont_nommes() {
    for path in ["/home/atelier/.secrets/wifi", "/home/atelier/.pourquoi", "/avant/2026-12-30 23h40/.secrets/bluetooth", "/avant/2026-12-30 23h40/.pourquoi",
        "/avant/2026-12-30 23h40/.navigateur-bouchaud/ladybird/data/cookies", "/persist/.bouchaud/wifi",
        "/home/atelier/.ssh/id_ed25519", "/home/atelier/.claude/.credentials.json", "/home/atelier/.claude.json",
        "/home/atelier/.config/gh/hosts.yml", "/home/atelier/x/gh/hosts.yml", "/persist/home/root/.git-credentials",
        "/persist/.bouchaud/wifi", "/home/atelier/.donnees/Carnet.bo/lignes", "/persist/.donnees/Autre/a", "/persist/.donnees",
        "/home/atelier/.avant", "/home/atelier/.avant/Carnet.bo/donnees/lignes", "/persist/.avant/Carnet.bo/programme", "/persist/ladybird/data/Ladybird.db", "/persist/ladybird-chrome/historique",
        "/tmp/.X11-unix/X64", "/tmp/xfb/64/Xvfb_screen0", "/tmp/xfb/99.verrou", "/tmp/xfb/99999999999", "/home/atelier/.ash_history",
        "/home/atelier/.ssh", "/home/autre/.ssh/known_hosts", "/home/atelier/.cargo/credentials.toml",
        "/avant/2026-12-30 23h40/.donnees/Carnet/notes", "/avant/2026-12-30 23h40/.avant/Carnet/notes", "/avant/2026-12-30 23h40/.ssh/id",
    ] {
        assert!(chemins::secret(path), "{path}");
    }
    for path in ["/home/atelier", "/home/atelier/.config", "/home/atelier/.config/putty/x", "/home/atelier/.wine/system.reg",
        "/tmp/.X11-unix/X0", "/tmp/xfb/63/Xvfb_screen0", "/tmp/xfb", "/tmp/.X11-unix", "/tmp/xfb/rustrover.verrou",
        "/home/atelier/bouchaud-os/.git/config", "/persist", "/persist/Downloads/a.zip", "/etc/resolv.conf", "/tmp/x.ssh",
        "/home/atelier/.avantage", "/persist/.donnees-x/a", "/tmp/.avant/a"] {
        assert!(!chemins::secret(path), "{path}");
    }
    for path in ["/home/atelier/bouchaud-os/build.rs", "/home/atelier/a/.git/hooks/pre-commit", "/home/atelier/a/.cargo/config.toml",
        "/home/atelier/.local/bin/ls", "/bin/bash", "/usr/bin/wine", "/etc/passwd", "/home/atelier/.logiciels/etat", "/home/atelier/.bashrc",
        "/tmp/xfb", "/tmp/.X11-unix", "/home/atelier/.local/share/JetBrains/RustRover2026.1/x", "/home/atelier/.rustup/toolchains",
        "/home/atelier/Applications", "/home/atelier/Applications/putty", "/home/atelier/Applications/putty/programme",
        "/home/atelier/Applications/mGBA/squashfs-root/AppRun", "/Applications/x/programme", "/home/atelier/.opengl/lib/libGL.so.1", "/home/atelier",
        "/home/atelier/.gitconfig", "/home/atelier/.config/git/config", "/home/atelier/.config"] {
        assert!(chemins::reserve_au_systeme(path), "{path}");
    }
    for path in ["/home/atelier/bouchaud-os-notes.txt", "/home/atelier/.local/share/jeu/partie", "/home/atelier/.wine/drive_c/x", "/home/atelier/.config/putty/x", "/home/atelier/.local/share/Prism/x",
        "/home/atelier/Applications/.maison/.config/x", "/home/atelier/Applications/.wine/system.reg", "/home/atelier/ApplicationsX/y",
        "/tmp/.wine-0/x", "/var/cache/fontconfig/x", "/home/atelier/Documents/x", "/usrx/y"] {
        assert!(!chemins::reserve_au_systeme(path), "{path}");
    }
    assert!(chemins::fige("/avant") && chemins::fige("/avant/2026-12-30 23h40/a") && !chemins::fige("/avantage") && !chemins::fige("/home/avant"));
}
