//! BOUCHAUD_PERMISSIONS_V1, cote noyau : le registre de `permissions.rs`, tenu
//! pour toute la machine, enregistre sur le disque et montre par le bureau.
//!
//! Deux temps, jamais confondus :
//!   * la PORTE des appels systeme (`syscall.rs`) appelle `demande_*` : elle note
//!     l'usage ou pose la question, et peut donc attendre ;
//!   * le CONTROLE (`filesystem.rs`) appelle `permise_chemin` : sans attente, il
//!     porte sur la cible exacte, et refuse tout ce qui n'est pas accorde.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::permissions::{self, Decision, Editeur, Permission, Reconnue, Registre, Reponse, Retirees};
use super::policy::Snapshot;
use crate::kernel::sync::SpinLock;
use crate::kernel::task;
use crate::kernel::timer::monotonic_ms;

const DOSSIER: &str = ".bouchaud";
const FICHIER: &str = "permissions";
/// Le temps de lire la question et d'y repondre.
const ATTENTE_MS: u64 = 45_000;
const PAS_MS: u64 = 50;

static REGISTRE: SpinLock<Registre> = SpinLock::new(Registre::neuf());
static BUREAU: AtomicBool = AtomicBool::new(false);
static CHARGE: AtomicBool = AtomicBool::new(false);
static A_ENREGISTRER: AtomicBool = AtomicBool::new(false);
/// Change a chaque question posee ou close : le bureau ne repeint qu'alors.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// Le bureau tourne : quelqu'un peut repondre.
pub fn bureau_ouvert(ouvert: bool) {
    BUREAU.store(ouvert, Ordering::Release);
}

const FICHIER_RETIREES: &str = "/usr/share/bouchaud/editeurs-retires";
static CLES_RETIREES: SpinLock<Retirees> = SpinLock::new(Retirees::aucune());
static RETIREES_LUES: AtomicBool = AtomicBool::new(false);

/// Lue une fois, au demarrage, avant le premier programme : aucun ne peut la
/// reecrire. Tant qu'elle manque, chaque verification la cherche encore.
pub fn charge_retirees() {
    if RETIREES_LUES.load(Ordering::Acquire) { return; }
    let texte = {
        let fs = crate::fs::ramfs::fs();
        let Some(n) = fs.resolve(FICHIER_RETIREES, 0) else { return };
        String::from_utf8_lossy(&fs.nodes[n].content).into_owned()
    };
    let (liste, illisibles) = Retirees::lit(&texte);
    crate::serial_println!("BOUCHAUD_CLES_RETIREES nombre={} illisibles={}", liste.nombre(), illisibles);
    *CLES_RETIREES.lock() = liste;
    RETIREES_LUES.store(true, Ordering::Release);
}

/// `nouveau` signe-t-il au nom de `ancien` ? Le meme, le meme qui signe desormais
/// deux fois, ou la cle qui l'a remplace.
pub fn meme_editeur(ancien: &Editeur, nouveau: &Editeur) -> bool { ancien == nouveau || nouveau.renforce(ancien) || CLES_RETIREES.lock().succede(ancien, nouveau) }

pub fn numero(nom: &str) -> u16 { REGISTRE.lock().numero(nom) }

/// Le nom des applications est connu de `policy` sous son verrou : aucun appel
/// d'ici vers `policy` quand REGISTRE est tenu.
pub fn application_de(image: &str) -> u16 {
    permissions::application_de(image).map_or(0, numero)
}

fn change() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
    crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
}

/// Les reponses gardees sur le disque. Relu jusqu'a trouver le fichier : le
/// volume personnel arrive apres le bureau.
fn charge() {
    charge_retirees();
    if CHARGE.load(Ordering::Acquire) { return; }
    let texte = {
        let fs = crate::fs::ramfs::fs();
        let Some(fichier) = fs.resolve("/persist", 0).and_then(|r| fs.find_child(r, DOSSIER))
            .and_then(|d| fs.find_child(d, FICHIER)) else { return };
        String::from_utf8(fs.nodes[fichier].content.to_vec()).unwrap_or_default()
    };
    if CHARGE.swap(true, Ordering::AcqRel) { return; }
    let n = REGISTRE.lock().importe(&texte);
    crate::kernel::dmesg::log_fmt(format_args!("BOUCHAUD_PERMISSIONS_LUES applications={}", n));
}

fn enregistre_maintenant() -> Result<(), &'static str> {
    // Ne pas remplacer des reponses qui n'ont pas encore ete lues.
    charge();
    let contenu = REGISTRE.lock().exporte();
    {
        let mut fs = crate::fs::ramfs::fs();
        let racine = fs.resolve("/persist", 0).ok_or("zone persistante absente")?;
        let dossier = match fs.find_child(racine, DOSSIER) {
            Some(d) => d,
            None => {
                let d = fs.mkdir_at(racine, DOSSIER)?;
                (fs.nodes[d].uid, fs.nodes[d].gid, fs.nodes[d].mode) = (0, 0, 0o700);
                d
            }
        };
        let fichier = fs.touch_at(dossier, FICHIER)?;
        (fs.nodes[fichier].uid, fs.nodes[fichier].gid, fs.nodes[fichier].mode) = (0, 0, 0o600);
        fs.write_node(fichier, &contenu);
    }
    CHARGE.store(true, Ordering::Release);
    crate::fs::persistance::synchronise().map(|_| ()).map_err(|e| e.phrase())
}

fn fil_enregistre() -> ! {
    while A_ENREGISTRER.swap(false, Ordering::AcqRel) {
        match enregistre_maintenant() {
            Ok(()) => crate::serial_println!("BOUCHAUD_PERMISSIONS_ENREGISTREES"),
            Err(e) => crate::serial_println!("BOUCHAUD_PERMISSIONS_NON_ENREGISTREES raison={}", e),
        }
    }
    task::exit_current(0)
}

/// Hors du fil du bureau : le disque peut etre lent.
fn enregistre() {
    A_ENREGISTRER.store(true, Ordering::Release);
    if !task::spawn_noyau(fil_enregistre, "permissions") {
        crate::serial_println!("BOUCHAUD_PERMISSIONS_NON_ENREGISTREES raison=fil-refuse");
    }
}

/// Attend la reponse si la question se pose. Faux : refuse.
fn demande(application: u16, permission: Permission, objet: &str) -> bool { demande_tout(application, permission, objet, objet) }

/// `tout` : ce que la reponse couvrira, `objet` compris ; c'est ce qu'on montre.
fn demande_tout(application: u16, permission: Permission, objet: &str, tout: &str) -> bool {
    charge();
    let bureau = BUREAU.load(Ordering::Acquire);
    let fin = monotonic_ms() + ATTENTE_MS;
    let mut posee = false;
    loop {
        let maintenant = monotonic_ms();
        let reponse = {
            let mut r = REGISTRE.lock();
            let quoi = if r.permise(application, permission) { objet } else { tout };
            r.demande(application, permission, quoi, bureau, maintenant)
        };
        match reponse {
            Reponse::Permis => return true,
            Reponse::Refuse => return false,
            Reponse::Attendre => {}
        }
        if !posee {
            posee = true;
            let nom = REGISTRE.lock().nom(application).to_string();
            crate::serial_println!("BOUCHAUD_PERMISSION_DEMANDE application=\"{}\" permission={} objet=\"{}\"", nom, permission.cle(), tout);
            change();
        }
        // Un signal (Ctrl+C, fermeture) ou la fin du delai valent un non.
        let interrompu = task::sleep_ns_signalable(PAS_MS * 1_000_000).is_some();
        if interrompu { return false; }
        if monotonic_ms() >= fin {
            let nom = {
                let mut r = REGISTRE.lock();
                r.sans_reponse(application, permission, monotonic_ms());
                r.nom(application).to_string()
            };
            crate::gui::notifications::pose(crate::gui::notifications::Icone::Alerte,
                &alloc::format!("{} : accès refusé", nom),
                &alloc::format!("Sans réponse, il ne peut pas {}.", permission.verbe()),
                crate::gui::notifications::Cible::Permissions);
            change();
        }
    }
}

pub fn demande_socket(security: Snapshot, domaine: u32, objet: &str) -> bool {
    security.application == 0
        || permissions::pour_socket(domaine).map_or(true, |p| demande(security.application, p, objet))
}

/// `chemin` : canonique. Peut attendre la reponse de la personne.
pub fn demande_chemin(security: Snapshot, chemin: &str) -> bool {
    security.application == 0
        || permissions::pour_chemin(chemin).map_or(true, |p| demande(security.application, p, chemin))
}

/// BOUCHAUD_API_NATIVE_V1 : une application native demande un acces nomme, sans
/// passer par un chemin ni une socket. Peut attendre la personne.
pub fn demande_acces(application: u16, permission: Permission, objet: &str, tout: &str) -> bool {
    demande_tout(application, permission, objet, tout)
}

/// Un programme natif lance hors des dossiers d'applications (une cle, un
/// telechargement) : son chemin est son identite.
pub fn numero_ailleurs(image: &str) -> u16 {
    if let Some(nom) = permissions::application_de(image) { return numero(nom); }
    numero(if image.len() <= 64 && !image.chars().any(char::is_control) { image } else { permissions::ILLISIBLE })
}

/// BOUCHAUD_EDITEUR_V1 : avant d'executer `node` sous l'identite de `chemin`,
/// verifier que ce fichier vient bien de l'editeur de cette application.
/// L'erreur est pour la personne.
pub fn reconnait(chemin: &str, node: usize) -> Result<(), String> {
    const LIVREES: &str = "/usr/share/bouchaud/applications/";
    let livree = chemin.starts_with(LIVREES);
    // Les programmes du systeme n'ont pas d'identite d'application.
    if !livree && ["/bin/", "/usr/"].iter().any(|r| chemin.starts_with(r)) { return Ok(()); }
    charge();
    let editeur = if livree { Editeur::Systeme } else { editeur_de(node)?.0 };
    let application = numero_ailleurs(chemin);
    let connu = REGISTRE.lock().editeur(application);
    if connu.is_some_and(|c| c != editeur && meme_editeur(&c, &editeur)) {
        crate::serial_println!("BOUCHAUD_EDITEUR_NOUVELLE_CLE chemin={}", chemin);
        REGISTRE.lock().change_de_cle(application, editeur);
        enregistre();
    }
    let garde = a_des_donnees(application);
    let verdict = REGISTRE.lock().reconnait(application, editeur, garde);
    match verdict {
        Reconnue::Connue => Ok(()),
        Reconnue::Nouvelle => { enregistre(); Ok(()) }
        Reconnue::Etrangere => {
            crate::serial_println!("BOUCHAUD_EDITEUR_ETRANGER chemin={}", chemin);
            Err(autre_editeur(application))
        }
    }
}

fn autre_editeur(application: u16) -> String {
    alloc::format!("Ce fichier vient d'un autre \u{e9}diteur. Pour l'accepter, effacez d'abord les donn\u{e9}es de {}.", nom_montre(application))
}

fn a_des_donnees(application: u16) -> bool {
    nom_installee(application).is_some_and(|nom| donnees().iter().any(|d| d.0 == nom && d.1 != 0))
}

/// Ce que `reconnait` refuserait si ce fichier etait installe en `chemin`. Ne
/// retient rien : la personne n'a pas encore dit oui.
pub fn accepterait(chemin: &str, editeur: &Editeur) -> Result<(), String> {
    charge();
    let application = numero_ailleurs(chemin);
    let connu = REGISTRE.lock().editeur(application);
    if connu.is_some_and(|e| !meme_editeur(&e, editeur)) && a_des_donnees(application) { return Err(autre_editeur(application)); }
    Ok(())
}

/// Une fenetre au moins de l'application installee en `chemin` tourne encore.
pub fn ouverte(chemin: &str) -> bool { tourne(numero_ailleurs(chemin)) }

/// Un processus fini reste connu un temps.
fn tourne(application: u16) -> bool {
    super::policy::processus_de(application).into_iter()
        .any(|pid| task::process_by_pid(pid).is_some() && task::code_de_sortie(pid).is_none())
}

/// L'editeur de ce fichier, et l'empreinte de son programme. Une cle retiree ne
/// prouve plus qui l'a signe : c'est une erreur, pour la personne.
pub fn editeur_de(node: usize) -> Result<(Editeur, [u8; 64]), String> {
    charge_retirees();
    let lu = signataire(node)?;
    let (retiree, remplacee) = { let l = CLES_RETIREES.lock(); (l.retiree(&lu.0), l.remplacee(&lu.0)) };
    if retiree {
        crate::serial_println!("BOUCHAUD_CLE_RETIREE_REFUSEE editeur=\"{}\" remplacee={}", lu.0.montre(), remplacee as u8);
        return Err(alloc::format!("La cl\u{e9} qui le signe a \u{e9}t\u{e9} retir\u{e9}e : un autre a pu s'en servir. {}", if remplacee {
            "Installez la version sign\u{e9}e de la nouvelle cl\u{e9}, vos donn\u{e9}es resteront."
        } else { "Son \u{e9}diteur n'en a pas donn\u{e9} d'autre." }));
    }
    Ok(lu)
}

/// Qui a signe ce fichier, meme d'une cle retiree depuis.
pub fn signataire(node: usize) -> Result<(Editeur, [u8; 64]), String> {
    use bouchaud_update_core::{ed25519::Sha512, editeur::{self, Signataire}};
    let debut = monotonic_ms();
    let taille = crate::fs::backing::logical_len(node);
    let illisible = || String::from("Le disque n'a pas rendu tout le fichier.");
    let mut tampon = alloc::vec![0u8; 64 * 1024];
    let n = taille.min(editeur::OCTETS_2);
    if crate::fs::backing::read_at(node, taille - n, &mut tampon[..n]) != n { return Err(illisible()); }
    let queue = Vec::from(&tampon[..n]);
    let fin = taille - editeur::longueur(&queue);
    let (mut h, mut lu) = (Sha512::new(), 0);
    while lu < fin {
        let n = (fin - lu).min(tampon.len());
        if crate::fs::backing::read_at(node, lu, &mut tampon[..n]) != n { return Err(illisible()); }
        h.update(&tampon[..n]);
        lu += n;
    }
    let empreinte = h.finalize();
    let (editeur, signatures) = match editeur::signataire(&queue, &empreinte) {
        None => return Err(String::from("Ce fichier a \u{e9}t\u{e9} modifi\u{e9} apr\u{e8}s sa signature.")),
        Some(Signataire::Personne) => { let mut o = [0; 32]; o.copy_from_slice(&empreinte[..32]); (Editeur::Empreinte(o), 0) }
        Some(Signataire::Cle(cle)) => (Editeur::Cle(cle), 1),
        Some(Signataire::Double(cle, quantique)) => (Editeur::Double(cle, quantique), 2),
    };
    crate::serial_println!("BOUCHAUD_EDITEUR signee={} octets={} ms={}", signatures, taille, monotonic_ms() - debut);
    Ok((editeur, empreinte))
}

/// Le nom d'une application INSTALLEE : une identite faite d'un chemin n'a pas
/// de dossier a elle, et ne laisse donc pas de trace.
pub fn nom_installee(application: u16) -> Option<String> {
    let nom = REGISTRE.lock().nom(application).to_string();
    (!nom.is_empty() && !nom.contains('/') && nom != permissions::ILLISIBLE).then_some(nom)
}

/// Le nom sous lequel la personne la connait.
pub fn nom_montre(application: u16) -> String {
    String::from(crate::gui::bibliotheque::nom_natif(REGISTRE.lock().nom(application)))
}

/// La personne a choisi ce fichier pour elle : le journal le garde.
pub fn note_choix(application: u16, permission: Permission, objet: &str) {
    REGISTRE.lock().choisi(application, permission, objet, monotonic_ms());
}

/// Le controle, sans attente.
pub fn permise_chemin(security: Snapshot, chemin: &str) -> bool {
    security.application == 0
        || permissions::pour_chemin(chemin).map_or(true, |p| REGISTRE.lock().permise(security.application, p))
}

pub fn accordee(application: u16, permission: Permission) -> bool { REGISTRE.lock().permise(application, permission) }

/// Une application se desinstalle : son dossier s'en va, ses droits aussi.
pub fn dossier_retire(chemin: &str) {
    let Some(nom) = permissions::application_de(chemin) else { return };
    if nom != permissions::WINDOWS && chemin.ends_with(nom) && chemin.rsplit('/').next() == Some(nom)
        && REGISTRE.lock().oublie(nom)
    {
        super::retrait::coupe_tout(numero(nom));
        enregistre();
    }
}

// --- Le bureau -------------------------------------------------------------------

#[derive(Clone)]
pub struct Question { pub application: u16, pub nom: String, pub permission: Permission, pub objet: String }

pub fn question() -> Option<Question> {
    REGISTRE.lock().question(monotonic_ms()).map(|d| Question {
        application: d.application, nom: String::from(crate::gui::bibliotheque::nom_natif(&d.nom)), permission: d.permission, objet: d.objet.clone(),
    })
}

pub fn generation() -> u32 { GENERATION.load(Ordering::Acquire) }

pub fn decide(application: u16, permission: Permission, permise: bool) {
    charge();
    let (nom, neuf) = {
        let mut r = REGISTRE.lock();
        let neuf = r.decide(application, permission, permise, monotonic_ms());
        (r.nom(application).to_string(), neuf)
    };
    crate::serial_println!("BOUCHAUD_PERMISSION_DECIDEE application=\"{}\" permission={} permise={}",
        nom, permission.cle(), permise as u8);
    if neuf && !permise { super::retrait::coupe(application, permission); }
    if neuf {
        enregistre();
        let montre = nom_montre(application);
        crate::kernel::historique::note(&alloc::format!("{montre} {} {}", if permise { "peut" } else { "ne peut pas" }, permission.verbe()),
            "Votre réponse, ou votre choix dans Permissions", "", &if permise { alloc::format!("permission:{}={nom}", permission.cle()) } else { String::new() });
    }
    change();
}

/// L'application Permissions change une reponse : numero (u16), permission,
/// accordee. Le bureau a deja verifie qui la fait (`gui::client`).
pub fn action(charge_utile: &[u8]) -> bool {
    let [a, b, p, permise @ (0 | 1)] = charge_utile else { return false };
    let application = u16::from_le_bytes([*a, *b]);
    if (*p, *permise) == (SES_DONNEES, 0) { return demande_retrait(application, false); }
    if (*p, *permise) == (ELLE_MEME, 0) { return demande_retrait(application, true); }
    if *p == SES_AVIS { return avis(application, *permise == 1); }
    let Some(permission) = Permission::depuis(*p) else { return false };
    if !REGISTRE.lock().applications().any(|(n, _)| n == application) { return false; }
    if *permise == 0 { decide(application, permission, false); return true; }
    // BOUCHAUD_QUESTION_SCELLEE_V1 : le clic est passe par le bureau. Retirer un acces ne
    // demande rien ; en donner un se confirme sur le panneau du noyau.
    if accordee(application, permission) { return true; }
    if !crate::gui::question::sollicite() { return false; }
    if !REGISTRE.lock().propose(application, permission, "Votre choix dans Permissions", monotonic_ms()) { return false; }
    change();
    true
}

/// Dans `action`, a la place d'une permission : ses avis, montres ou non.
const SES_AVIS: u8 = 0xFD;

fn avis(application: u16, montres: bool) -> bool {
    if nom_installee(application).is_none() { return false; }
    charge();
    if REGISTRE.lock().rend_muette(application, !montres) { enregistre(); }
    crate::serial_println!("BOUCHAUD_AVIS_REGLES application={} montres={}", application, montres as u8);
    change();
    true
}

/// La personne a fait taire l'application que cette image lance.
pub fn muette(image: &str) -> bool {
    charge();
    let application = numero_ailleurs(image);
    REGISTRE.lock().muette(application)
}

pub fn muette_application(application: u16) -> bool {
    charge();
    REGISTRE.lock().muette(application)
}

// --- Les donnees d'une application -------------------------------------------------

/// Dans `action`, a la place d'une permission : ce que l'application a range chez elle.
const SES_DONNEES: u8 = 0xFF;
/// De meme : l'application, ses donnees et ses acces (BOUCHAUD_DESINSTALLATION_V1).
const ELLE_MEME: u8 = 0xFE;
/// Ce qui vient d'etre retire et reste a ecrire sur le disque ; vrai : l'application aussi.
static RETIREES: SpinLock<Vec<(String, bool)>> = SpinLock::new(Vec::new());

/// (nom, octets) de chaque application native qui a des donnees.
fn donnees() -> Vec<(String, u64)> {
    let rangees: Vec<(String, Vec<usize>)> = {
        let fs = crate::fs::ramfs::fs();
        crate::kernel::native::stockage::dossiers_prives(&fs).into_iter()
            .filter(|d| d.0.ends_with(crate::gui::bibliotheque::NATIVE))
            .map(|(nom, n)| (nom, fs.arbre(n).unwrap_or_default().into_iter()
                .filter(|&n| fs.nodes[n].kind == crate::fs::ramfs::NodeKind::File).collect()))
            .collect()
    };
    let mut v: Vec<(String, u64)> = Vec::new();
    for (nom, fichiers) in rangees {
        // `logical_len` prend l'arborescence : jamais sous sa garde.
        let octets = fichiers.into_iter().map(|n| crate::fs::backing::logical_len(n) as u64).sum();
        match v.iter_mut().find(|d| d.0 == nom) { Some(d) => d.1 += octets, None => v.push((nom, octets)) }
    }
    v
}

/// Les fichiers `NOM.bo` que la personne a installes. Ceux du systeme restent,
/// et un programme fait d'un dossier se retire dans Logiciels.
fn retirables(fs: &crate::fs::ramfs::FileSystem, nom: &str) -> Vec<usize> {
    if !nom.ends_with(crate::gui::bibliotheque::NATIVE) { return Vec::new(); }
    permissions::RACINES.into_iter().filter(|r| !r.starts_with("/usr/"))
        .filter_map(|r| fs.find_child(fs.resolve(r, 0)?, nom))
        .filter(|&n| fs.nodes[n].kind == crate::fs::ramfs::NodeKind::File).collect()
}

/// Rien n'est supprime avant l'accord donne sur le panneau du noyau.
fn demande_retrait(application: u16, entiere: bool) -> bool {
    use crate::gui::question;
    nom_installee(application).is_some()
        && (encore_ouverte(application, entiere) || question::efface(question::Effacement::Application(application, nom_montre(application), entiere)))
}

/// Ouverte, elle reecrirait ses donnees aussitot.
fn encore_ouverte(application: u16, entiere: bool) -> bool {
    use crate::gui::notifications::{pose, Cible, Icone};
    if !tourne(application) { return false; }
    pose(Icone::Alerte, &alloc::format!("Fermez d'abord {}", nom_montre(application)), if entiere { "Puis d\u{e9}sinstallez-la." } else { "Puis effacez ses donn\u{e9}es." }, Cible::Aucune);
    true
}

/// La personne supprime les donnees d'une application, et d'elle seule, ou la
/// desinstalle (`entiere`). Sur le fil du bureau, le seul qui lance des
/// applications : aucune ne demarre pendant.
pub(crate) fn retire(application: u16, entiere: bool) -> bool {
    let Some(nom) = nom_installee(application) else { return false };
    if encore_ouverte(application, entiere) { return true; }
    let montre = nom_montre(application);
    {
        let mut fs = crate::fs::ramfs::fs();
        if entiere {
            let fichiers = retirables(&fs, &nom);
            if fichiers.is_empty() { return false; }
            for n in fichiers {
                let parent = fs.nodes[n].parent;
                fs.libere_noeud(n);
                fs.touche(parent);
            }
        }
        for (_, n) in crate::kernel::native::stockage::dossiers_prives(&fs).into_iter().filter(|d| d.0 == nom) {
            let parent = fs.nodes[n].parent;
            if fs.retire_arbre(n).is_err() { return false; }
            fs.touche(parent);
        }
    }
    // Avec la copie qu'en gardait une mise a jour recente.
    crate::gui::epreuve::oublie(&nom);
    crate::kernel::partage::balaie();
    crate::kernel::incidents::oublie(&montre);
    crate::kernel::pourquoi::oublie(&montre);
    if entiere {
        REGISTRE.lock().desinstalle(&nom);
        super::retrait::coupe_tout(application);
        enregistre();
        change();
    }
    crate::kernel::historique::note(&alloc::format!("{montre} : {}", if entiere { "désinstallée, avec ses données" } else { "ses données sont effacées" }),
        "Vous, dans Permissions", "", "");
    RETIREES.lock().push((montre, entiere));
    if !task::spawn_noyau(fil_efface, "donnees-application") { ecrit_effacement(); }
    true
}

fn ecrit_effacement() {
    use crate::gui::notifications::{pose, Cible, Icone};
    loop {
        let Some((nom, entiere)) = RETIREES.lock().pop() else { return };
        let atelier = !crate::fs::durabilite::perte(&crate::fs::atelier::synchronise());
        let fait = crate::fs::persistance::synchronise().is_ok() && atelier;
        crate::serial_println!("{} application=\"{}\" durable={}",
            if entiere { "BOUCHAUD_DESINSTALLATION" } else { "BOUCHAUD_DONNEES_EFFACEES" }, nom, fait as u8);
        if fait && entiere { pose(Icone::Stockage, &alloc::format!("{nom} est d\u{e9}sinstall\u{e9}"), "Ses donn\u{e9}es et ses acc\u{e8}s sont supprim\u{e9}s.", Cible::Aucune); }
        else if fait { pose(Icone::Stockage, &alloc::format!("{nom} : donn\u{e9}es supprim\u{e9}es"), "Il s'ouvrira comme la premi\u{e8}re fois.", Cible::Aucune); }
        else { pose(Icone::Alerte, &alloc::format!("{nom} : suppression non enregistr\u{e9}e"), "Le disque n'a pas r\u{e9}pondu ; tout peut revenir au red\u{e9}marrage.", Cible::Aucune); }
    }
}

fn fil_efface() -> ! {
    ecrit_effacement();
    task::exit_current(0)
}

fn installees() -> Vec<String> {
    let mut noms = Vec::new();
    let fs = crate::fs::ramfs::fs();
    for racine in permissions::RACINES {
        let Some(dossier) = fs.resolve(racine.trim_end_matches('/'), 0) else { continue };
        for i in fs.enfants(dossier) {
            let nom = fs.nodes[i].name_str();
            // Une application native est UN fichier `.bo`.
            let installee = match fs.nodes[i].kind {
                crate::fs::ramfs::NodeKind::Dir => true,
                crate::fs::ramfs::NodeKind::File => nom.ends_with(".bo"),
                _ => false,
            };
            if !installee { continue; }
            if nom.starts_with('.') && nom != ".wine" { continue; }
            if let Some(nom) = permissions::application_de(&alloc::format!("{racine}{nom}/")) {
                if !noms.iter().any(|n| n == nom) { noms.push(nom.to_string()); }
            }
        }
    }
    noms
}

/// `/proc/bouchaud/permissions`, reserve a `DEBUG` comme les autres releves.
pub fn releve() -> Vec<u8> {
    charge();
    let (installees, donnees) = (installees(), donnees());
    let retirables: Vec<bool> = {
        let fs = crate::fs::ramfs::fs();
        installees.iter().map(|nom| !retirables(&fs, nom).is_empty()).collect()
    };
    let presence = |nom: &str| match installees.iter().position(|n| n == nom) {
        Some(i) if retirables[i] => permissions::Presence::Retirable,
        Some(_) => permissions::Presence::Installee,
        None => permissions::Presence::Absente,
    };
    let mut r = REGISTRE.lock();
    for nom in installees.iter().chain(donnees.iter().map(|d| &d.0)) { r.numero(nom); }
    r.releve(monotonic_ms(), presence,
        |nom| donnees.iter().find(|d| d.0 == nom).map_or(0, |d| d.1)).into_bytes()
}

/// Le journal, le plus recent d'abord.
pub fn journal() -> Vec<permissions::Ligne> { REGISTRE.lock().journal().rev().cloned().collect() }

/// Pour le terminal et l'agent : (application, permissions accordees).
pub fn accordees() -> Vec<(String, Vec<Permission>)> {
    charge();
    let installees = installees();
    let mut r = REGISTRE.lock();
    for nom in &installees { r.numero(nom); }
    r.applications().map(|(n, nom)| (nom.to_string(), permissions::PERMISSIONS.into_iter()
        .filter(|&p| r.decision(n, p) == Decision::Permise).collect())).collect()
}
