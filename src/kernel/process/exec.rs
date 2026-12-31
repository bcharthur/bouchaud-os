//! Execution d'un programme : du fichier ELF a la premiere instruction ring 3.
//!
//! Enchaine les couches : espace d'adressage neuf ([`vmm`]), chargement de
//! l'image ELF (et de son interpreteur si le binaire est dynamique), pile
//! initiale avec argv/envp/auxv, puis creation de la tache et bascule en ring 3.
//!
//! Le noyau ne fait aucune resolution de symbole : pour un binaire dynamique il
//! charge `ld.so` a une base separee, donne le controle a **son** point
//! d'entree, et c'est `ld.so` qui mappe les bibliotheques via `mmap` et saute
//! ensuite dans le programme. C'est exactement le contrat de Linux, ce qui
//! permet d'utiliser un `ld-musl-x86_64.so.1` non modifie.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::arch::x86_64::usermode::TrapFrame;
use crate::kernel::{elf, task, vmm};

/// Variables d'environnement fournies par defaut a tout programme.
///
/// `QT_QPA_PLATFORM=linuxfb` oriente Qt vers le backend framebuffer, seul
/// disponible ici (pas de X11 ni de Wayland) ; les chemins `/dev/fb0` et
/// `/dev/input/*` correspondent aux peripheriques exposes par `kernel::fd`.
pub fn default_environment() -> Vec<String> {
    let session = crate::users::session();
    let (width, height) = crate::drivers::gfx::resolution();
    alloc::vec![
        "PATH=/bin:/usr/bin:/usr/local/bin".to_string(),
        alloc::format!("HOME={}", session.home()),
        alloc::format!("USER={}", session.username()),
        "SHELL=/bin/sh".to_string(),
        "TERM=linux".to_string(),
        "LANG=C.UTF-8".to_string(),
        "LD_LIBRARY_PATH=/lib:/usr/lib".to_string(),
        "TMPDIR=/tmp".to_string(),
        "XDG_RUNTIME_DIR=/var/run".to_string(),
        // --- Qt -----------------------------------------------------------
        // linuxfb : le seul backend possible ici (ni X11, ni Wayland, ni DRM).
        // On lui impose la geometrie pour lui epargner une autodetection, et on
        // le laisse prendre la main sur le terminal.
        "QT_QPA_PLATFORM=linuxfb".to_string(),
        alloc::format!(
            "QT_QPA_PLATFORM_PLUGIN_ARGS=fb=/dev/fb0:size={}x{}",
            width,
            height
        ),
        "QT_QPA_FB_DRM=0".to_string(),
        "QT_QPA_FB_TTY=/dev/tty0".to_string(),
        "QT_QPA_FB_HIDECURSOR=0".to_string(),
        "QT_QPA_FONTDIR=/usr/share/fonts/truetype/dejavu".to_string(),
        "QT_QPA_EVDEV_KEYBOARD_PARAMETERS=/dev/input/event0:grab=0".to_string(),
        "QT_QPA_EVDEV_MOUSE_PARAMETERS=/dev/input/event1:grab=0".to_string(),
        // Sans fontconfig ni dbus dans le systeme, autant le dire tout de suite.
        "QT_NO_FONTCONFIG=1".to_string(),
        "QT_LOGGING_RULES=qt.qpa.*=false".to_string(),
        "DBUS_SESSION_BUS_ADDRESS=disabled:".to_string(),
        // --- SDL ----------------------------------------------------------
        "SDL_VIDEODRIVER=fbcon".to_string(),
        "SDL_FBDEV=/dev/fb0".to_string(),
        // --- Python -------------------------------------------------------
        "PYTHONHOME=/usr".to_string(),
        "PYTHONDONTWRITEBYTECODE=1".to_string(),
        "PYTHONUNBUFFERED=1".to_string(),
    ]
}

/// Environnement transmis a un programme lance depuis le shell.
///
/// Les valeurs par defaut ci-dessus decrivent la machine ; celles que
/// l'utilisateur a posees avec `export` les recouvrent. C'est l'ordre attendu :
/// sans lui, `export QT_QPA_PLATFORM=vnc` n'aurait aucun effet, la valeur
/// compilee gagnant toujours.
pub fn shell_environment() -> Vec<String> {
    let mut env = default_environment();
    for entree in crate::shell::exported() {
        let nom = match entree.find('=') {
            Some(position) => entree[..position + 1].to_string(),
            None => continue,
        };
        env.retain(|existante| !existante.starts_with(&nom));
        env.push(entree);
    }
    env
}

/// Resout un executable sans recopier son contenu.
fn resolve_file_node(path: &str, cwd: usize) -> Result<usize, String> {
    let node = {
        let fs = crate::fs::ramfs::fs();
        match fs.resolve(path, cwd) {
            Some(node) if fs.nodes[node].kind == crate::fs::ramfs::NodeKind::File => node,
            Some(_) => return Err(alloc::format!("{} : est un repertoire", path)),
            None => return Err(alloc::format!("{} : fichier introuvable", path)),
        }
    };

    crate::kernel::security::execution::authorize_node(path, node, cwd)
        .map_err(|reason| alloc::format!("{} : {}", path, reason))?;

    Ok(node)
}

/// Niveaux d'un script dont l'interpreteur est lui-meme un script.
pub(crate) const SCRIPTS_MAX: usize = 4;

/// L'interpreteur d'un script `#!`, et les arguments sous lesquels le lancer :
/// comme Linux, (interpreteur, argument, chemin du script, arguments d'origine).
/// La meme lecture pour `execve` et pour un lancement par le noyau.
pub(crate) fn script(node: usize, path: &str, argv: &[String]) -> Result<Option<(String, Vec<String>)>, ()> {
    let mut tete = [0u8; crate::kernel::loader::format::TETE_SCRIPT];
    let lu = crate::fs::backing::read_at(node, 0, &mut tete).min(tete.len());
    let Some((interprete, argument)) = crate::kernel::loader::format::shebang(&tete[..lu])? else { return Ok(None) };
    let mut neuf = alloc::vec![interprete.to_string()];
    if !argument.is_empty() { neuf.push(argument.to_string()); }
    neuf.push(path.to_string());
    neuf.extend(argv.iter().skip(1).cloned());
    Ok(Some((interprete.to_string(), neuf)))
}

/// BOUCHAUD_API_NATIVE_V1 : le manifeste de cette image, si elle est native.
/// Illisible, ou ecrit pour un systeme plus recent : elle ne se lance pas, et
/// la raison se lit.
pub(crate) fn manifeste(node: usize) -> Result<Option<crate::kernel::security::natif::Manifeste>, String> {
    use crate::kernel::native::abi::{ABI_MAJOR, ABI_MINOR};
    use crate::kernel::security::natif;
    let Some(contenu) = note(node, natif::NOTE_GENRE) else { return Ok(None) };
    let m = natif::Manifeste::lit(&contenu).map_err(String::from)?;
    if !m.servie_par((ABI_MAJOR, ABI_MINOR)) {
        // Ce qu'il faut faire d'abord : une notification coupe la fin.
        return Err(alloc::format!("Mettez Bouchaud à jour : {} {} demande l'API {}.{}, ce système offre {}.{}.",
            m.nom, m.version, m.api.0, m.api.1, ABI_MAJOR, ABI_MINOR));
    }
    Ok(Some(m))
}

/// L'icone que porte cet executable, RVBA, s'il en a une a la bonne taille.
pub(crate) fn icone(node: usize) -> Option<Vec<u8>> {
    use crate::kernel::security::natif;
    note(node, natif::NOTE_ICONE).filter(|o| o.len() == natif::ICONE_OCTETS)
}

fn note(node: usize, genre: u32) -> Option<Vec<u8>> {
    use crate::kernel::security::natif;
    const PT_NOTE: u32 = 4;
    let entete = elf::parse_node(node).ok()?;
    for ph in entete.headers.iter().filter(|ph| ph.kind == PT_NOTE && ph.filesz <= natif::NOTES_MAX as u64) {
        let mut octets = alloc::vec![0u8; ph.filesz as usize];
        let lus = crate::fs::backing::read_at(node, ph.offset as usize, &mut octets).min(octets.len());
        if let Some(contenu) = natif::note(&octets[..lus], genre) { return Some(contenu.to_vec()); }
    }
    None
}

#[derive(Clone, Copy)]
enum ImageSource<'a> {
    Node(usize),
    Memory(&'a [u8]),
}

/// Charge et execute un programme ELF, et attend sa fin.
///
/// Renvoie le code de sortie du processus.
///
/// `entree` : ce que le programme lira ; `None`, le clavier du shell texte.
pub fn exec(path: &str, argv: &[String], envp: &[String], cwd: usize, entree: Option<Vec<u8>>) -> Result<i32, String> {
    if !crate::arch::x86_64::usermode::ready() {
        return Err("user-mode non initialise (ring 3 indisponible)".to_string());
    }
    let node = resolve_file_node(path, cwd)?;
    exec_source(path, ImageSource::Node(node), argv, envp, cwd, entree)
}

/// Parent et identite d'un processus lance comme FILS d'un processus ring 3.
#[derive(Clone, Copy)]
pub struct Filiation {
    pub parent: u32,
    pub uid: u32,
    pub gid: u32,
}

/// Lance `path` comme FILS du processus ring 3 courant, sans attendre sa fin.
///
/// BOUCHAUD_NATIVE_SPAWN_FILIATION_V1 -- le chemin de `bo_process_spawn`.
///
/// Differences avec [`lance_detache`], toutes de securite :
///
///  * le fils a pour parent l'appelant et en prend l'uid/gid (pas ceux de la
///    session) ;
///  * la porte d'execution est celle de l'appelant (`authorize_node` voit une
///    tache ring 3 courante : un role sandboxe ne lance rien) ;
///  * `security::policy::inherit` est applique DANS `prepare`, c'est-a-dire
///    avant que la premiere tache du fils ne soit enregistree : le fils n'est
///    jamais ordonnancable avec un contexte de securite non confine.
pub fn lance_enfant(
    path: &str,
    argv: &[String],
    envp: &[String],
    cwd: usize,
    filiation: Filiation,
    prepare: &mut dyn FnMut(&task::Process) -> Vec<String>,
) -> Result<u32, String> {
    if !crate::arch::x86_64::usermode::ready() {
        return Err("user-mode non initialise (ring 3 indisponible)".to_string());
    }
    let node = resolve_file_node(path, cwd)?;
    let parent = filiation.parent;
    let mut prepare_confine = |process: &task::Process| -> Vec<String> {
        crate::kernel::security::policy::inherit(parent, process.pid);
        prepare(process)
    };
    let (process, task) = construit_tache(
        path,
        ImageSource::Node(node),
        argv,
        envp,
        cwd,
        Some(&mut prepare_confine),
        Some(filiation),
    )?;
    let pid = process.pid;
    task::register(task);
    Ok(pid)
}

/// Charge un programme et lance sa premiere tache **sans attendre sa fin**.
///
/// Rend le pid. C'est ce que `lance_navigateur` emploie : le gestionnaire de
/// fenetres etant lui-meme une tache ([`task::run_noyau`]), il n'a plus besoin
/// de bloquer sur `exec` — et il ne le peut plus, puisqu'il doit continuer a
/// composer pendant que le programme tourne.
///
/// `prepare` recoit le processus neuf avant que sa pile ne soit construite : il
/// y installe les descripteurs herites (surface, canal du protocole GUI) et rend
/// les variables d'environnement qui les designent. L'ordre compte — les numeros
/// de descripteur doivent etre connus avant d'ecrire `envp` dans la pile.
pub fn lance_detache(
    path: &str,
    argv: &[String],
    envp: &[String],
    cwd: usize,
    prepare: &mut dyn FnMut(&task::Process) -> Vec<String>,
) -> Result<u32, String> {
    lance_detache_avec_affinite(path, argv, envp, cwd, prepare, 0)
}

/// Le masque est applique avant la mise en file. Zero garde le placement libre.
pub fn lance_detache_avec_affinite(
    path: &str,
    argv: &[String],
    envp: &[String],
    cwd: usize,
    prepare: &mut dyn FnMut(&task::Process) -> Vec<String>,
    affinite: u64,
) -> Result<u32, String> {
    if !crate::arch::x86_64::usermode::ready() {
        return Err("user-mode non initialise (ring 3 indisponible)".to_string());
    }
    let node = resolve_file_node(path, cwd)?;
    let (process, mut task) = construit_tache(
        path,
        ImageSource::Node(node),
        argv,
        envp,
        cwd,
        Some(prepare),
        None,
    )?;
    task.affinity_mask = affinite;
    let pid = process.pid;
    task::register(task);
    // BOUCHAUD_C8_SUPERVISION_V1
    //
    // Le noyau ne connaissait qu'UN client graphique. Ladybird en a plusieurs,
    // et le passage a plusieurs onglets demande de savoir lequel est mort. Le
    // role se deduit du chemin de l'image, comme la classification de securite
    // -- les deux doivent s'accorder, sinon un processus serait supervise sans
    // etre sandboxe, ou l'inverse.
    if let Some(role) = crate::kernel::navigateur::supervision::Role::depuis_image(path) {
        let courtier = task::try_current().map(|t| t.process.pid).unwrap_or(0);
        crate::kernel::navigateur::supervision::note_lancement(
            pid, role, courtier, pid,
            crate::kernel::timer::monotonic_ns(),
        );
    }
    Ok(pid)
}

/// Meme chose a partir d'une image ELF deja en memoire (autotest embarque).
/// Refuse une image que ce noyau ne sait pas executer, en NOMMANT ce qu'elle est.
///
/// `elf::parse` repondait « signature ELF absente » a un `.exe`, ce qui est
/// vrai et n'apprend rien. Un `.exe` compile pour Windows echouera de toute
/// facon ; la difference est qu'il le dira, et pourquoi.
/// Verdict detaille sur une image PE32+.
///
/// Le format est reconnu, les sections et les dependances sont lues. Ce qui
/// manque est la PROJECTION en memoire ; le message le dit, plutot que de
/// laisser croire a un format non supporte. Un binaire Windows, lui, est
/// refuse pour ce qu'il est -- pas parce que le chargeur est incomplet.
fn verdict_pe(name: &str, data: &[u8]) -> String {
    use crate::kernel::loader::pe;

    let entete = match pe::lit_entete(data) {
        Ok(entete) => entete,
        Err(refus) => return alloc::format!("{} : PE32+ illisible ({:?})", name, refus),
    };

    let mut tampon = [pe::Section {
        nom: [0; 8],
        taille_virtuelle: 0,
        rva: 0,
        taille_brute: 0,
        offset_brut: 0,
        caracteristiques: 0,
    }; 32];
    let nombre = match pe::lit_sections(data, &entete, &mut tampon) {
        Ok(nombre) => nombre,
        Err(refus) => return alloc::format!("{} : sections illisibles ({:?})", name, refus),
    };
    let sections = &tampon[..nombre];

    // Toute la geometrie est verifiee AVANT la moindre projection : une image
    // invalide qu'on projette quand meme ne faute pas la ou elle est fausse.
    if let Err(refus) = pe::valide_avant_projection(&entete, sections) {
        return alloc::format!("{} : image PE32+ invalide ({:?})", name, refus);
    }

    match pe::classe_dependances(data, &entete, |rva| pe::offset_de_rva(sections, rva)) {
        Err(refus) => alloc::format!("{} : table d'import illisible ({:?})", name, refus),
        Ok(pe::Dependances::Windows { offset_nom }) => {
            let nom = pe::chaine_c(data, offset_nom).unwrap_or(b"?");
            alloc::format!(
                "{} : Windows imports unsupported ({}) — il faudrait une couche Win32, qui n'existe pas",
                name,
                core::str::from_utf8(nom).unwrap_or("?"),
            )
        }
        Ok(dependances) => alloc::format!(
            "{} : PE32+ Bouchaud valide ({} sections, entree {:#x}, {:?}), mais la projection memoire n'est pas encore implementee",
            name, nombre, entete.point_entree_rva, dependances,
        ),
    }
}

fn verifie_format(name: &str, data: &[u8]) -> Result<(), String> {
    use crate::kernel::loader::{identifie, pe, Format};

    match identifie(data) {
        Format::Elf64 => Ok(()),
        Format::Pe32Plus => Err(verdict_pe(name, data)),
        Format::Script => Err(alloc::format!(
            "{} : script #! -- l'interpreteur doit etre lance explicitement",
            name
        )),
        Format::Inconnu => Err(alloc::format!(
            "{} : format non reconnu (ni ELF64, ni PE32+, ni script)",
            name
        )),
    }
}

pub fn exec_image(
    name: &str,
    data: &[u8],
    argv: &[String],
    envp: &[String],
    cwd: usize,
) -> Result<i32, String> {
    exec_source(name, ImageSource::Memory(data), argv, envp, cwd, None)
}

fn exec_source(
    name: &str,
    source: ImageSource<'_>,
    argv: &[String],
    envp: &[String],
    cwd: usize,
    entree: Option<Vec<u8>>,
) -> Result<i32, String> {
    // Un `exec` synchrone bloque le fil qui l'appelle jusqu'a la fin du
    // programme. Depuis une tache — le bureau, par exemple, qui est un fil
    // noyau —, cela ecraserait le contexte du fil noyau appelant, qui est
    // unique. Refuser est la seule reponse : le message arrive dans le terminal
    // du bureau, la ou l'utilisateur a tape la commande, au lieu que la machine
    // parte en silence.
    if task::in_user_task() {
        return Err(alloc::format!(
            "{} : exec synchrone impossible depuis le bureau (lancer depuis le shell texte)",
            name
        ));
    }
    // Vers un tube ou un fichier de la ligne : ce qu'il ecrit ne va pas a l'ecran.
    let recueil = |oui: bool| oui.then(|| crate::kernel::fd::Recueil::neuf(crate::gui::apps::terminal_exec::TRANSMIS_MAX));
    let (sortie, erreurs) = (recueil(crate::shell::transmet()), recueil(crate::shell::erreurs_a_part()));
    let mut pose_entree = |p: &task::Process| {
        if let Some(octets) = &entree { crate::kernel::fd::pose_entree(p, octets); }
        match (&sortie, &erreurs) {
            (Some(s), None) => s.recoit(p, &[1, 2]),
            (s, e) => {
                if let Some(s) = s { s.recoit(p, &[1]); }
                if let Some(e) = e { e.recoit(p, &[2]); }
            }
        }
        Vec::new()
    };
    let (process, first) = construit_tache(name, source, argv, envp, cwd, Some(&mut pose_entree), None)?;
    let _ = &process;

    // Un programme qui ouvre /dev/fb0 fait basculer la carte en mode graphique ;
    // il faut rendre le mode texte au shell quand il se termine, sinon la
    // console redevient invisible.
    let graphics_before = crate::drivers::gfx::is_active();

    let code = task::run(first);
    if let Some(s) = sortie {
        match s.prend() {
            Some(octets) => { crate::drivers::vga::capture_octets(&octets); }
            None => crate::shell::deborde(),
        }
    }
    if let Some(octets) = erreurs.and_then(|e| e.prend()) { crate::shell::note_erreurs(&octets); }

    // BOUCHAUD_COMPOSITORD_PRESENTATION_V1 : si c'est le compositeur ring 3
    // qui a pris l'ecran pendant ce programme, ce n'est pas a ce programme de
    // le lui reprendre.
    if !graphics_before {
        crate::kernel::native::affichage::rend_au_texte();
    }
    Ok(code)
}

/// Fabrique un processus, y charge l'image ELF, et rend sa premiere tache.
///
/// Ce qui suit etait le corps d'`exec_image`. Il en est sorti pour qu'un
/// lancement synchrone et un lancement detache partagent exactement le meme
/// chargeur : deux copies auraient diverge des le premier correctif d'`auxv`.
fn construit_tache(
    name: &str,
    source: ImageSource<'_>,
    argv: &[String],
    envp: &[String],
    cwd: usize,
    prepare: Option<&mut dyn FnMut(&task::Process) -> Vec<String>>,
    filiation: Option<Filiation>,
) -> Result<
    (
        alloc::sync::Arc<task::Process>,
        alloc::boxed::Box<task::Task>,
    ),
    String,
> {
    // BOUCHAUD_SCRIPT_DEPUIS_LE_SHELL_V1 : `pip3` tape au shell repondait
    // « signature ELF absente ». Seul `execve` savait suivre un `#!`.
    let (mut nom_image, mut arguments, mut source) = (name.to_string(), argv.to_vec(), source);
    let mut scripts: Vec<String> = Vec::new();
    while let ImageSource::Node(node) = source {
        let lu = script(node, &nom_image, &arguments)
            .map_err(|_| alloc::format!("{} : premiere ligne #! illisible", nom_image))?;
        let Some((interprete, neufs)) = lu else { break };
        if scripts.len() == SCRIPTS_MAX {
            return Err(alloc::format!("{} : trop de scripts imbriques", name));
        }
        let suivant = resolve_file_node(&interprete, cwd)
            .map_err(|motif| alloc::format!("{} : interpreteur refuse, {}", nom_image, motif))?;
        scripts.push(core::mem::replace(&mut nom_image, interprete));
        (arguments, source) = (neufs, ImageSource::Node(suivant));
    }
    let (name, argv) = (nom_image.as_str(), &arguments[..]);
    crate::kernel::perf::exec_start(name);
    // BOUCHAUD_C24_COUT_DE_L_EXEC
    //
    // `PERF_EXEC_START` datait le DEBUT de l'exec et rien d'autre. Or le
    // chargement d'une image est l'une des etapes que le profil de demarrage
    // designe, et on ne pouvait pas savoir ce qu'elle coute : entre « exec a
    // pris 4 ms » et « exec a pris 900 ms », le remede n'est pas le meme, et
    // les binaires Ladybird sont des static-pie de plusieurs dizaines de
    // mebioctets.
    let debut_exec_ns = crate::kernel::timer::monotonic_ns();
    let cree = match filiation {
        Some(f) => task::new_process_avec(name, cwd, f.parent, f.uid, f.gid),
        None => task::new_process(name, cwd),
    };
    let process = match cree {
        Some(process) => process,
        None => return Err("memoire physique insuffisante (espace d'adressage)".to_string()),
    };
    // BOUCHAUD_EXEC_POIGNEES_AVORTEES_V1 (temoin B0 du banc bureau ring 3,
    // revue #295) : `prepare` peut installer des poignees natives dans la table
    // de CE pid (capacite d'affichage, `Fenetre` d'un client...). Si l'image
    // est ensuite refusee, le processus ne tournera jamais, et la table
    // restait au registre jusqu'au menage opportuniste -- avec les objets
    // qu'elle tient : une `Fenetre` y gardait son client vivant, orphelin.
    // Tout echec apres ce point rend la table ; seul le succes la garde.
    let mut avortee = TablePoigneesAvortee { pid: process.pid, armee: true };
    process.metadata.lock().arguments = task::ligne_de_commande(argv);
    let apres_espace_ns = crate::kernel::timer::monotonic_ns();

    // Les descripteurs herites sont poses avant la construction de la pile :
    // l'environnement doit pouvoir citer leurs numeros.
    //
    // Les variables rendues par `prepare` **recouvrent** celles de base, elles
    // ne s'y ajoutent pas. La distinction n'est pas cosmetique : la libc rend la
    // premiere occurrence trouvee, donc une seconde definition de
    // `QT_QPA_PLATFORM_PLUGIN_ARGS` placee a la fin n'aurait aucun effet — Qt
    // aurait garde la taille de la dalle alors que sa surface fait celle d'une
    // fenetre, et aurait peint au-dela de ce qui lui est projete.
    let envp = match prepare {
        Some(prepare) => {
            let mut complet = envp.to_vec();
            for entree in prepare(&process) {
                let nom = match entree.find('=') {
                    Some(position) => entree[..position + 1].to_string(),
                    None => continue,
                };
                complet.retain(|existante| !existante.starts_with(&nom));
                complet.push(entree);
            }
            complet
        }
        None => envp.to_vec(),
    };
    let envp = &envp[..];
    // Apres `prepare`, qui pose l'heritage de securite : un script appartient a
    // son application, pas a celle de son interpreteur.
    for s in &scripts { crate::kernel::security::policy::script_de(&process, s); }
    if let ImageSource::Node(node) = source {
        if let Some(m) = manifeste(node).map_err(|m| alloc::format!("{} : {}", name, m))? {
            // Le terminal et les scripts lancent par ici : la meme regle que le bureau.
            let chemin = process.metadata.lock().name.clone();
            crate::kernel::security::autorisations::reconnait(&chemin, node).map_err(|m| alloc::format!("{} : {}", name, m))?;
            crate::kernel::security::policy::confine_natif(&process, m);
        }
    }

    let mut noeuds = Vec::new();
    if let ImageSource::Node(node) = source {
        noeuds.push(node);
    }
    let (entry, stack, apres_espace_ns, apres_image_ns) = {
        let metadata = process.metadata.lock();
        let uid = metadata.uid;
        let gid = metadata.gid;
        drop(metadata);
        let mut borrowed = process.mm.lock();

        let image = match source {
            ImageSource::Memory(data) => {
                verifie_format(name, data)?;
                elf::load(&mut borrowed.space, data, vmm::user_load_base())
            }
            ImageSource::Node(node) => {
                elf::load_node_lazy(node, vmm::user_load_base(), &mut borrowed.promesses)
            }
        }
        .map_err(|message| alloc::format!("{} : {}", name, message))?;
        let apres_image_ns = crate::kernel::timer::monotonic_ns();

        // Binaire dynamique : on charge aussi l'editeur de liens et on lui donne
        // la main. Le programme est deja en memoire, ld.so le trouvera via
        // AT_PHDR/AT_ENTRY.
        let (entry, interp_base) = match image.interp.as_deref() {
            None => (image.entry, 0),
            Some(interp_path) => {
                let interp_node = resolve_file_node(interp_path, cwd).map_err(|_| {
                    alloc::format!(
                        "{} : interpreteur {} absent du namespace",
                        name,
                        interp_path
                    )
                })?;
                noeuds.push(interp_node);
                let interp = elf::load_node_lazy(
                    interp_node,
                    vmm::user_interp_base(),
                    &mut borrowed.promesses,
                )
                .map_err(|message| alloc::format!("{} : {}", interp_path, message))?;
                (interp.entry, interp.base)
            }
        };

        // Le tas `brk` commence apres l'image, avec un espace de garde.
        borrowed.brk_start = (image.end + 0x10_0000) & !0xFFF;
        borrowed.brk = borrowed.brk_start;

        let layout = elf::StackLayout {
            argv,
            envp,
            image: &image,
            interp_base,
            uid,
            gid,
        };
        // `borrowed` est un seul garde : emprunter ses deux champs en meme
        // temps demande de les nommer separement, sinon l'emprunteur voit deux
        // emprunts mutables du meme objet.
        let mm = &mut *borrowed;
        let stack = elf::build_stack(&mut mm.space, &mut mm.promesses, &layout)
            .map_err(|message| message.to_string())?;
        (entry, stack, apres_espace_ns, apres_image_ns)
    };
    // Comme `execve` : un programme supprime garde ses pages tant qu'il tourne.
    for node in noeuds.into_iter().filter(|&n| !crate::fs::backing::est_systeme(n)) {
        crate::kernel::partage::mappe(node);
        process.mm.lock().partages.push(task::Partage { base: 0, length: 0, node });
    }

    crate::kernel::dmesg::log_fmt(format_args!(
        "exec: {} entree={:#x} pile={:#x}",
        name, entry, stack
    ));

    let frame = TrapFrame::new_user(entry, stack);
    let first = task::Task::new(process.clone(), frame);
    // Ce que l'exec a coute, de bout en bout : espace d'adressage, lecture de
    // l'image, promesses de pages, editeur de liens s'il y en a un, pile.
    //
    // La duree est celle du CHARGEMENT, pas celle du programme. Les fautes de
    // page que l'image provoquera ensuite ne sont PAS comptees ici -- elles
    // appartiennent au livre des fautes, qui les attribue au processus. Les
    // additionner donnerait un « cout de demarrage » ou la meme milliseconde
    // serait comptee deux fois.
    //
    // TROIS PHASES, PARCE QUE LEURS REMEDES SONT TROIS.
    //
    // `espace` est la creation de l'espace d'adressage : allocation du PML4 et
    // recopie des projections noyau. Elle ne depend pas de la taille du
    // binaire.
    // `image` est la lecture de l'en-tete ELF et la pose des promesses de
    // pages. Elle depend du nombre de segments, pas de leur taille -- le
    // chargement est PARESSEUX.
    // `pile` est la construction de la pile initiale : argv, envp, auxv.
    //
    // Un total ne dirait pas laquelle des trois grandit avec le nombre de
    // processus du navigateur.
    let fin_exec_ns = crate::kernel::timer::monotonic_ns();
    crate::kernel::dmesg::log_fmt(format_args!(
        "PERF_EXEC_PRET image={} pid={} duree_us={} espace_us={} image_us={} pile_us={} base={:#x}",
        name,
        process.pid,
        fin_exec_ns.saturating_sub(debut_exec_ns) / 1_000,
        apres_espace_ns.saturating_sub(debut_exec_ns) / 1_000,
        apres_image_ns.saturating_sub(apres_espace_ns) / 1_000,
        fin_exec_ns.saturating_sub(apres_image_ns) / 1_000,
        // BOUCHAUD_SYMBOLISE_FAUTES_V1 : base de chargement d'un PIE, pour
        // symboliser un `rip` de PROCESS_FAULT contre le binaire exact
        // (tools/ci/symbolise_fautes.py).
        vmm::user_load_base(),
    ));
    avortee.armee = false;
    Ok((process, first))
}

/// Rend la table de poignees natives d'un processus dont la construction a
/// echoue (BOUCHAUD_EXEC_POIGNEES_AVORTEES_V1).
struct TablePoigneesAvortee {
    pid: u32,
    armee: bool,
}

impl Drop for TablePoigneesAvortee {
    fn drop(&mut self) {
        if self.armee {
            crate::kernel::native::handle::registry::release_process(self.pid);
            crate::serial_println!("BOUCHAUD_EXEC_AVORTE poignees_liberees pid={}", self.pid);
        }
    }
}

/// Petit programme ELF64 statique genere a la volee, entierement en langage
/// machine : il valide la chaine complete (chargement, ring 3, `syscall`,
/// `mmap`, retour) sans dependre d'une libc externe.
///
/// Il execute :
/// `write(1, msg)`, `mmap(anonyme 4 KiB)`, ecrit dans la page obtenue,
/// `write(1, page)`, `getpid()`, `exit_group(0)`.
pub fn selftest_image() -> Vec<u8> {
    let base: u64 = vmm::user_load_base();
    const EHDR: usize = 64;
    const PHDR: usize = 56;
    const CODE_OFF: usize = EHDR + PHDR;

    let message = b"[ring3] ecriture directe par syscall write\n";

    let mut code: Vec<u8> = Vec::new();
    // write(1, message, len) -- l'adresse du message est calculee plus bas.
    code.extend_from_slice(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1 (write)
    code.extend_from_slice(&[0xBF, 0x01, 0x00, 0x00, 0x00]); // mov edi, 1 (stdout)
    let lea_patch = code.len() + 3;
    code.extend_from_slice(&[0x48, 0x8D, 0x35, 0, 0, 0, 0]); // lea rsi, [rip+disp32]
    code.extend_from_slice(&[0xBA]); // mov edx, imm32
    code.extend_from_slice(&(message.len() as u32).to_le_bytes());
    code.extend_from_slice(&[0x0F, 0x05]); // syscall

    // mmap(NULL, 4096, PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0)
    code.extend_from_slice(&[0xB8, 0x09, 0x00, 0x00, 0x00]); // mov eax, 9
    code.extend_from_slice(&[0x31, 0xFF]); // xor edi, edi
    code.extend_from_slice(&[0xBE, 0x00, 0x10, 0x00, 0x00]); // mov esi, 4096
    code.extend_from_slice(&[0xBA, 0x03, 0x00, 0x00, 0x00]); // mov edx, 3
    code.extend_from_slice(&[0x41, 0xBA, 0x22, 0x00, 0x00, 0x00]); // mov r10d, 0x22
    code.extend_from_slice(&[0x49, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]); // mov r8, -1
    code.extend_from_slice(&[0x4D, 0x31, 0xC9]); // xor r9, r9
    code.extend_from_slice(&[0x0F, 0x05]); // syscall
    code.extend_from_slice(&[0x48, 0x89, 0xC3]); // mov rbx, rax (adresse mappee)

    // Ecrit "[ring3] page mmap ok\n" dans la page fraichement mappee.
    let mapped = b"[ring3] page mmap anonyme accessible en ecriture\n";
    for (index, byte) in mapped.iter().enumerate() {
        // mov byte ptr [rbx+index], imm8
        code.extend_from_slice(&[0xC6, 0x83]);
        code.extend_from_slice(&(index as u32).to_le_bytes());
        code.push(*byte);
    }
    code.extend_from_slice(&[0xB8, 0x01, 0x00, 0x00, 0x00]); // mov eax, 1
    code.extend_from_slice(&[0xBF, 0x01, 0x00, 0x00, 0x00]); // mov edi, 1
    code.extend_from_slice(&[0x48, 0x89, 0xDE]); // mov rsi, rbx
    code.extend_from_slice(&[0xBA]);
    code.extend_from_slice(&(mapped.len() as u32).to_le_bytes());
    code.extend_from_slice(&[0x0F, 0x05]); // syscall

    // getpid() puis exit_group(0).
    code.extend_from_slice(&[0xB8, 0x27, 0x00, 0x00, 0x00]); // mov eax, 39
    code.extend_from_slice(&[0x0F, 0x05]); // syscall
    code.extend_from_slice(&[0xB8, 0xE7, 0x00, 0x00, 0x00]); // mov eax, 231 (exit_group)
    code.extend_from_slice(&[0x31, 0xFF]); // xor edi, edi
    code.extend_from_slice(&[0x0F, 0x05]); // syscall
    code.extend_from_slice(&[0xEB, 0xFE]); // jmp $ (filet de securite)

    // Le message est place juste apres le code ; `lea` est relatif a la fin de
    // l'instruction (rip pointe alors sur l'octet suivant).
    let message_offset = code.len();
    let lea_end = lea_patch + 4;
    let displacement = (message_offset - lea_end) as u32;
    code[lea_patch..lea_patch + 4].copy_from_slice(&displacement.to_le_bytes());
    code.extend_from_slice(message);

    // En-tetes ELF64 : un seul segment PT_LOAD, lecture + execution.
    let filesz = (CODE_OFF + code.len()) as u64;
    let mut image = Vec::with_capacity(filesz as usize);
    image.extend_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0]); // e_ident
    image.extend_from_slice(&[0; 8]);
    image.extend_from_slice(&2u16.to_le_bytes()); // e_type = ET_EXEC
    image.extend_from_slice(&62u16.to_le_bytes()); // e_machine = x86-64
    image.extend_from_slice(&1u32.to_le_bytes()); // e_version
    image.extend_from_slice(&(base + CODE_OFF as u64).to_le_bytes()); // e_entry
    image.extend_from_slice(&(EHDR as u64).to_le_bytes()); // e_phoff
    image.extend_from_slice(&0u64.to_le_bytes()); // e_shoff
    image.extend_from_slice(&0u32.to_le_bytes()); // e_flags
    image.extend_from_slice(&(EHDR as u16).to_le_bytes()); // e_ehsize
    image.extend_from_slice(&(PHDR as u16).to_le_bytes()); // e_phentsize
    image.extend_from_slice(&1u16.to_le_bytes()); // e_phnum
    image.extend_from_slice(&0u16.to_le_bytes()); // e_shentsize
    image.extend_from_slice(&0u16.to_le_bytes()); // e_shnum
    image.extend_from_slice(&0u16.to_le_bytes()); // e_shstrndx

    image.extend_from_slice(&1u32.to_le_bytes()); // p_type = PT_LOAD
    image.extend_from_slice(&5u32.to_le_bytes()); // p_flags = R|X
    image.extend_from_slice(&0u64.to_le_bytes()); // p_offset
    image.extend_from_slice(&base.to_le_bytes()); // p_vaddr
    image.extend_from_slice(&base.to_le_bytes()); // p_paddr
    image.extend_from_slice(&filesz.to_le_bytes()); // p_filesz
    image.extend_from_slice(&filesz.to_le_bytes()); // p_memsz
    image.extend_from_slice(&0x1000u64.to_le_bytes()); // p_align

    image.extend_from_slice(&code);
    image
}

/// Petit ELF64 autonome, genere en memoire, qui reproduit le reveil utilise par
/// Ladybird LibIPC sans aucune libc ni outil Linux hote.
///
/// Deux threads du meme processus partagent un `pipe2`. Le parent entre dans
/// `poll(..., -1)` ; le second thread dort 50 ms puis ecrit un octet. Le succes
/// prouve le chemin exact qui bloquait `TransportSocket::wake_io_thread()` :
///
///     clone(CLONE_THREAD) -> pipe2 -> poll(-1) <- write depuis l'autre thread
///
/// L'image n'est jamais stockee dans le userland : elle est construite par le
/// noyau a l'execution de `poll-selftest`.
pub fn poll_selftest_image() -> Vec<u8> {
    let base: u64 = vmm::user_load_base();
    const EHDR: usize = 64;
    const PHDR: usize = 56;
    const CODE_OFF: usize = EHDR + PHDR;

    let succes = b"[poll-selftest] OK : poll reveille par write(pipe) depuis un autre thread\n";
    let echec = b"[poll-selftest] ECHEC : le reveil inter-thread n'a pas traverse poll\n";

    let mut code: Vec<u8> = Vec::new();
    let mut vers_echec: Vec<usize> = Vec::new();

    // mmap(NULL, 4096, RW, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0)
    // La page porte pipefd[2], pollfd, timespec et les octets de test.
    code.extend_from_slice(&[0xB8, 0x09, 0x00, 0x00, 0x00]); // mov eax, 9
    code.extend_from_slice(&[0x31, 0xFF]); // xor edi, edi
    code.extend_from_slice(&[0xBE, 0x00, 0x10, 0x00, 0x00]); // mov esi, 4096
    code.extend_from_slice(&[0xBA, 0x03, 0x00, 0x00, 0x00]); // mov edx, PROT_READ|PROT_WRITE
    code.extend_from_slice(&[0x41, 0xBA, 0x22, 0x00, 0x00, 0x00]); // mov r10d, MAP_PRIVATE|MAP_ANON
    code.extend_from_slice(&[0x49, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]); // mov r8, -1
    code.extend_from_slice(&[0x45, 0x31, 0xC9]); // xor r9d, r9d
    code.extend_from_slice(&[0x0F, 0x05]); // syscall
    code.extend_from_slice(&[0x48, 0x85, 0xC0]); // test rax, rax
    code.extend_from_slice(&[0x0F, 0x88, 0, 0, 0, 0]); // js fail
    vers_echec.push(code.len() - 4);
    code.extend_from_slice(&[0x49, 0x89, 0xC4]); // mov r12, rax

    // pipe2(state, O_NONBLOCK|O_CLOEXEC)
    code.extend_from_slice(&[0xB8, 0x25, 0x01, 0x00, 0x00]); // mov eax, 293
    code.extend_from_slice(&[0x4C, 0x89, 0xE7]); // mov rdi, r12
    code.extend_from_slice(&[0xBE, 0x00, 0x08, 0x08, 0x00]); // mov esi, 0x80800
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0x48, 0x85, 0xC0]);
    code.extend_from_slice(&[0x0F, 0x88, 0, 0, 0, 0]); // js fail
    vers_echec.push(code.len() - 4);

    // mmap(NULL, 64 KiB, RW, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0) pour la pile enfant.
    code.extend_from_slice(&[0xB8, 0x09, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x31, 0xFF]);
    code.extend_from_slice(&[0xBE, 0x00, 0x00, 0x01, 0x00]); // 65536
    code.extend_from_slice(&[0xBA, 0x03, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x41, 0xBA, 0x22, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x49, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF]);
    code.extend_from_slice(&[0x45, 0x31, 0xC9]);
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0x48, 0x85, 0xC0]);
    code.extend_from_slice(&[0x0F, 0x88, 0, 0, 0, 0]); // js fail
    vers_echec.push(code.len() - 4);
    code.extend_from_slice(&[0x49, 0x89, 0xC5]); // mov r13, rax

    // timespec { 0 s, 50 000 000 ns } a state+32.
    code.extend_from_slice(&[0x49, 0xC7, 0x44, 0x24, 0x20, 0, 0, 0, 0]);
    code.extend_from_slice(&[0x49, 0xC7, 0x44, 0x24, 0x28, 0x80, 0xF0, 0xFA, 0x02]);

    // clone(CLONE_VM|CLONE_FS|CLONE_FILES|CLONE_SIGHAND|CLONE_THREAD,
    //       stack_top, 0, 0, 0)
    code.extend_from_slice(&[0xB8, 0x38, 0x00, 0x00, 0x00]); // mov eax, 56
    code.extend_from_slice(&[0xBF, 0x00, 0x0F, 0x01, 0x00]); // mov edi, 0x10f00
    code.extend_from_slice(&[0x49, 0x8D, 0xB5, 0xF0, 0xFF, 0x00, 0x00]); // lea rsi,[r13+0xfff0]
    code.extend_from_slice(&[0x31, 0xD2]); // xor edx, edx
    code.extend_from_slice(&[0x45, 0x31, 0xD2]); // xor r10d, r10d
    code.extend_from_slice(&[0x45, 0x31, 0xC0]); // xor r8d, r8d
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0x48, 0x85, 0xC0]); // test rax,rax
    code.extend_from_slice(&[0x0F, 0x88, 0, 0, 0, 0]); // js fail
    vers_echec.push(code.len() - 4);
    code.extend_from_slice(&[0x0F, 0x84, 0, 0, 0, 0]); // jz child
    let vers_enfant = code.len() - 4;

    // Parent : pollfd { fd=pipe[0], events=POLLIN, revents=0 } a state+16.
    code.extend_from_slice(&[0x41, 0x8B, 0x3C, 0x24]); // mov edi,[r12]
    code.extend_from_slice(&[0x41, 0x89, 0x7C, 0x24, 0x10]); // mov [r12+16],edi
    code.extend_from_slice(&[0x66, 0x41, 0xC7, 0x44, 0x24, 0x14, 0x01, 0x00]); // events=POLLIN
    code.extend_from_slice(&[0x66, 0x41, 0xC7, 0x44, 0x24, 0x16, 0x00, 0x00]); // revents=0

    // poll(&pollfd, 1, -1)
    code.extend_from_slice(&[0xB8, 0x07, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x49, 0x8D, 0x7C, 0x24, 0x10]);
    code.extend_from_slice(&[0xBE, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0xBA, 0xFF, 0xFF, 0xFF, 0xFF]);
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0x48, 0x83, 0xF8, 0x01]); // cmp rax,1
    code.extend_from_slice(&[0x0F, 0x85, 0, 0, 0, 0]); // jne fail
    vers_echec.push(code.len() - 4);

    // revents & POLLIN
    code.extend_from_slice(&[0x41, 0x0F, 0xB7, 0x44, 0x24, 0x16]); // movzx eax,word [r12+22]
    code.extend_from_slice(&[0xA9, 0x01, 0x00, 0x00, 0x00]); // test eax,1
    code.extend_from_slice(&[0x0F, 0x84, 0, 0, 0, 0]); // jz fail
    vers_echec.push(code.len() - 4);

    // read(pipe[0], state+65, 1)
    code.extend_from_slice(&[0x41, 0x8B, 0x3C, 0x24]);
    code.extend_from_slice(&[0x49, 0x8D, 0x74, 0x24, 0x41]);
    code.extend_from_slice(&[0xBA, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x31, 0xC0]);
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0x48, 0x83, 0xF8, 0x01]);
    code.extend_from_slice(&[0x0F, 0x85, 0, 0, 0, 0]); // jne fail
    vers_echec.push(code.len() - 4);
    code.extend_from_slice(&[0x41, 0x80, 0x7C, 0x24, 0x41, 0xA5]); // cmp byte [r12+65],0xa5
    code.extend_from_slice(&[0x0F, 0x85, 0, 0, 0, 0]); // jne fail
    vers_echec.push(code.len() - 4);

    // write(stdout, success, len)
    code.extend_from_slice(&[0xB8, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0xBF, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x48, 0x8D, 0x35, 0, 0, 0, 0]);
    let succes_lea = code.len() - 4;
    code.extend_from_slice(&[0xBA]);
    code.extend_from_slice(&(succes.len() as u32).to_le_bytes());
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0xB8, 0xE7, 0x00, 0x00, 0x00]); // exit_group(0)
    code.extend_from_slice(&[0x31, 0xFF]);
    code.extend_from_slice(&[0x0F, 0x05]);

    // Enfant : attendre assez pour que le parent soit deja dans poll(-1).
    let enfant = code.len();
    code.extend_from_slice(&[0xB8, 0x23, 0x00, 0x00, 0x00]); // nanosleep
    code.extend_from_slice(&[0x49, 0x8D, 0x7C, 0x24, 0x20]);
    code.extend_from_slice(&[0x31, 0xF6]);
    code.extend_from_slice(&[0x0F, 0x05]);
    // state+64 = 0xa5 ; write(pipe[1], state+64, 1)
    code.extend_from_slice(&[0x41, 0xC6, 0x44, 0x24, 0x40, 0xA5]);
    code.extend_from_slice(&[0x41, 0x8B, 0x7C, 0x24, 0x04]);
    code.extend_from_slice(&[0x49, 0x8D, 0x74, 0x24, 0x40]);
    code.extend_from_slice(&[0xBA, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0xB8, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x0F, 0x05]);
    // exit(0) : termine uniquement ce thread.
    code.extend_from_slice(&[0xB8, 0x3C, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x31, 0xFF]);
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0xEB, 0xFE]);

    // Echec commun.
    let fail = code.len();
    code.extend_from_slice(&[0xB8, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0xBF, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x48, 0x8D, 0x35, 0, 0, 0, 0]);
    let echec_lea = code.len() - 4;
    code.extend_from_slice(&[0xBA]);
    code.extend_from_slice(&(echec.len() as u32).to_le_bytes());
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0xB8, 0xE7, 0x00, 0x00, 0x00]); // exit_group(1)
    code.extend_from_slice(&[0xBF, 0x01, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&[0x0F, 0x05]);
    code.extend_from_slice(&[0xEB, 0xFE]);

    let succes_offset = code.len();
    code.extend_from_slice(succes);
    let echec_offset = code.len();
    code.extend_from_slice(echec);

    // Patcher les branches rel32 et les LEA RIP-relatifs.
    let patch_rel32 = |code: &mut Vec<u8>, at: usize, target: usize| {
        let disp = target as i64 - (at + 4) as i64;
        code[at..at + 4].copy_from_slice(&(disp as i32).to_le_bytes());
    };
    patch_rel32(&mut code, vers_enfant, enfant);
    for at in vers_echec {
        patch_rel32(&mut code, at, fail);
    }
    patch_rel32(&mut code, succes_lea, succes_offset);
    patch_rel32(&mut code, echec_lea, echec_offset);

    let filesz = (CODE_OFF + code.len()) as u64;
    let mut image = Vec::with_capacity(filesz as usize);
    image.extend_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0]);
    image.extend_from_slice(&[0; 8]);
    image.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    image.extend_from_slice(&62u16.to_le_bytes()); // x86-64
    image.extend_from_slice(&1u32.to_le_bytes());
    image.extend_from_slice(&(base + CODE_OFF as u64).to_le_bytes());
    image.extend_from_slice(&(EHDR as u64).to_le_bytes());
    image.extend_from_slice(&0u64.to_le_bytes());
    image.extend_from_slice(&0u32.to_le_bytes());
    image.extend_from_slice(&(EHDR as u16).to_le_bytes());
    image.extend_from_slice(&(PHDR as u16).to_le_bytes());
    image.extend_from_slice(&1u16.to_le_bytes());
    image.extend_from_slice(&0u16.to_le_bytes());
    image.extend_from_slice(&0u16.to_le_bytes());
    image.extend_from_slice(&0u16.to_le_bytes());

    image.extend_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    image.extend_from_slice(&5u32.to_le_bytes()); // R|X
    image.extend_from_slice(&0u64.to_le_bytes());
    image.extend_from_slice(&base.to_le_bytes());
    image.extend_from_slice(&base.to_le_bytes());
    image.extend_from_slice(&filesz.to_le_bytes());
    image.extend_from_slice(&filesz.to_le_bytes());
    image.extend_from_slice(&0x1000u64.to_le_bytes());
    image.extend_from_slice(&code);
    image
}

/// Commande bare-metal `poll-selftest`.
///
/// Aucun binaire userland preconstruit, aucune libc, aucun WSL : le noyau
/// fabrique un ELF x86-64 minimal en RAM et l'execute en ring 3.
pub fn poll_selftest(cwd: usize) -> i32 {
    crate::println!("Autotest Ladybird M5 : poll/pipe/reveil inter-thread");
    crate::println!("  mode     : ELF genere par Bouchaud OS, sans dependance hote");
    crate::println!("  scenario : parent poll(-1), enfant clone dort 50 ms puis write(pipe)");

    let image = poll_selftest_image();
    let argv = alloc::vec!["poll-selftest".to_string()];
    let before = crate::kernel::abi::syscall_count();
    match exec_image("poll-selftest", &image, &argv, &default_environment(), cwd) {
        Ok(code) => {
            let used = crate::kernel::abi::syscall_count().saturating_sub(before);
            crate::println!("  sortie   : code {} ({} appels systeme)", code, used);
            if code == 0 {
                crate::println!("  RESULTAT : M5 wakeup poll/pipe OK");
                0
            } else {
                crate::println!("  RESULTAT : ECHEC M5 wakeup poll/pipe");
                code
            }
        }
        Err(message) => {
            crate::println!("  ECHEC : {}", message);
            crate::println!(
                "  note  : depuis le bureau, relancer ce test dans le shell texte avant `desktop`"
            );
            1
        }
    }
}

/// Autotest complet du mode utilisateur (commande `usermode`).
pub fn selftest(cwd: usize) {
    crate::println!("Autotest ring 3 / ELF / syscalls");
    crate::println!("  GDT      : {}", crate::arch::x86_64::gdt::state());
    crate::println!("  user-mode: {}", crate::arch::x86_64::usermode::state());
    let (_, free, total) = vmm::frame_stats();
    crate::println!("  frames   : {} libres sur {}", free, total);

    let image = selftest_image();
    crate::println!(
        "  image    : ELF64 genere en memoire, {} octets",
        image.len()
    );

    let before = crate::kernel::abi::syscall_count();
    let argv = alloc::vec!["usermode-selftest".to_string()];
    match exec_image(
        "usermode-selftest",
        &image,
        &argv,
        &default_environment(),
        cwd,
    ) {
        Ok(code) => {
            let used = crate::kernel::abi::syscall_count() - before;
            crate::println!(
                "  resultat : sortie avec le code {} ({} appels systeme)",
                code,
                used
            );
            if code == 0 {
                crate::println!("  OK : ring 3, syscall/sysret, mmap et exit_group fonctionnels");
            }
        }
        Err(message) => crate::println!("  ECHEC : {}", message),
    }
}
