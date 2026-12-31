//! Les icones applicatives : des ASSETS Atelier, decodes une fois.
//!
//! # D'ou elles viennent (BOUCHAUD_ATELIER_ASSETS_V1)
//!
//! Chaque icone est une tuile « matiere douce », dessin original du projet
//! ecrit par `tools/assets/icones.py` (BOUCHAUD_ICONES_MATIERE_V1), puis RENDUE
//! par resvg a chaque taille posee. Rien n'est dessine ici : ce module choisit
//! le PNG de la bonne taille, le decode une fois, et le recopie. Le dock, le
//! bureau, les menus et les barres montrent la MEME image.
//!
//! # Le cache
//!
//! Une entree par (icone, taille), creee a la premiere demande. Une taille non
//! fabriquee est reduite depuis la plus grande (moyenne de blocs sur l'alpha
//! premultiplie), pour ne jamais montrer un trou -- mais aucun appelant du
//! bureau ne la demande : dock 40, bureau 56, barres et menu 18.
//!
//! # Icones tierces, HiDPI, formes
//!
//! `icone_image` (pur, teste sur l'hote) porte l'echelle sur alpha premultiplie,
//! le cadrage sans deformation (carre, rectangle, disque) et le cache borne ;
//! `dessine_externe` l'applique aux icones livrees par les paquets. Les tailles
//! physiques d'un ecran a fort facteur d'echelle se calculent par
//! `icone_image::physique`.
//!
//! `static mut` sur le meme regime que le reste du bureau : le gestionnaire de
//! fenetres est un fil unique, et c'est lui seul qui dessine.

use alloc::vec::Vec;
use crate::gui::icone_image;

/// Cote d'une icone du bureau, en pixels.
pub const TAILLE_BUREAU: usize = 56;
/// Cote d'une icone dans une barre ou un menu.
pub const TAILLE_PETITE: usize = 18;
/// Cote d'une icone dans le dock Atelier (`atelier::dock::ICONE`).
pub const TAILLE_DOCK: usize = 64;
/// Cote d'une icone du dock agrandie au maximum (`atelier::dock::ICONE_MAX`).
pub const TAILLE_DOCK_MAX: usize = 104;

/// Tailles fabriquees, dans l'ordre des colonnes de `SOURCES`.
const TAILLES: [usize; 6] = [TAILLE_PETITE, 48, TAILLE_BUREAU, TAILLE_DOCK, 72, TAILLE_DOCK_MAX];

macro_rules! tuile {
    ($nom:literal) => {
        [
            include_bytes!(concat!("../assets/atelier/apps/", $nom, "-18.png")).as_slice(),
            include_bytes!(concat!("../assets/atelier/apps/", $nom, "-48.png")).as_slice(),
            include_bytes!(concat!("../assets/atelier/apps/", $nom, "-56.png")).as_slice(),
            include_bytes!(concat!("../assets/atelier/apps/", $nom, "-64.png")).as_slice(),
            include_bytes!(concat!("../assets/atelier/apps/", $nom, "-72.png")).as_slice(),
            include_bytes!(concat!("../assets/atelier/apps/", $nom, "-104.png")).as_slice(),
        ]
    };
}

/// Les tuiles dans leur ordre propre (INDEPENDANT de `window::ICONS`).
/// Le bureau comme le dock doivent utiliser `pour_kind` / `pour_app`, jamais
/// le rang d'une icone de bureau : l'index 8 est Moniteur, 11 est DOOM.
macro_rules! tuiles {
    ($(tuile!($nom:literal)),+ $(,)?) => {
        const SOURCES: [[&[u8]; 6]; 22] = [$(tuile!($nom)),+];
        /// Le nom de chaque tuile : celui de son image, pour la barre en anneau 3.
        pub const NOMS: [&str; 22] = [$($nom),+];
    };
}
tuiles!(
    tuile!("navigateur"),
    tuile!("calculatrice"),
    tuile!("terminal"),
    tuile!("fichiers"),
    tuile!("connexions"),
    tuile!("services"),
    tuile!("notes"),
    tuile!("insights"),
    tuile!("moniteur"),
    tuile!("journal"),
    tuile!("taches"),
    tuile!("doom"),
    tuile!("lanceur"),
    tuile!("logiciels"),
    tuile!("reseau"),
    tuile!("usb"),
    tuile!("fonds"),
    tuile!("permissions"),
    tuile!("assistant"),
    tuile!("energie"),
    tuile!("stockage"),
    tuile!("personnalisation"),
);

pub const NOMBRE: usize = SOURCES.len();

/// Logos OFFICIELS des logiciels exterieurs, deposes tels quels dans l'image
/// systeme par `tools/release/assemble_systeme.sh`. Jamais une icone redessinee :
/// sans le fichier de l'editeur, l'appelant montre l'initiale du nom.
/// Lu une fois : le bureau le redemande a chaque trame.
pub fn logo_officiel(nom: &'static str) -> Option<&'static [u8]> {
    static mut LOGOS: Vec<(&'static str, &'static [u8])> = Vec::new();
    // SAFETY : fil unique du gestionnaire de fenetres (voir l'en-tete).
    let logos = unsafe { &mut *core::ptr::addr_of_mut!(LOGOS) };
    if let Some(&(_, png)) = logos.iter().find(|l| l.0 == nom) {
        return Some(png);
    }
    let fs = crate::fs::ramfs::fs();
    let noeud = fs.resolve(&alloc::format!("/usr/share/logos/{nom}.png"), 0)?;
    let png: &'static [u8] = fs.nodes[noeud].content.clone().leak();
    logos.push((nom, png));
    Some(png)
}

/// Indice de la tuile du gestionnaire de taches.
pub const TACHES: usize = 10;
/// Indice de la tuile Logiciels, partagee par la Bibliotheque.
pub const LOGICIELS: usize = 13;
/// Reseau OSI : il montrait la tuile d'Insights.
const RESEAU: usize = 14;
/// Peripheriques USB.
const USB: usize = 15;
/// Fonds d'ecran.
const FONDS: usize = 16;
/// Permissions des applications.
const PERMISSIONS: usize = 17;
/// L'Assistant.
const ASSISTANT: usize = 18;
const ENERGIE: usize = 19;
const STOCKAGE: usize = 20;
const CONNEXIONS: usize = 4;
const PERSONNALISATION: usize = 21;
/// Indice de la tuile du lanceur d'applications (cellule du Dock).
pub const LANCEUR: usize = 12;

/// Une icone prete a poser : `cote x cote` pixels `0xAARRGGBB`.
struct Prete {
    index: usize,
    cote: usize,
    pixels: Vec<u32>,
}

static mut CACHE: Vec<Prete> = Vec::new();

/// Icones tierces preparees : ~4 Mpixels (16 Mo) au plus, quel que soit le
/// nombre d'applications installees.
static mut EXTERNES: icone_image::Cache = icone_image::Cache::neuf(4 * 1024 * 1024);

/// Octets d'une icone a la taille exacte, si elle est fabriquee.
pub fn octets(index: usize, cote: usize) -> Option<&'static [u8]> {
    let colonne = TAILLES.iter().position(|&t| t == cote)?;
    SOURCES.get(index).map(|ligne| ligne[colonne])
}

fn prepare(index: usize, cote: usize) -> Option<&'static Prete> {
    if index >= NOMBRE || cote == 0 {
        return None;
    }
    // SAFETY : fil unique du gestionnaire de fenetres (voir l'en-tete).
    unsafe {
        let cache = &mut *core::ptr::addr_of_mut!(CACHE);
        if let Some(i) = cache.iter().position(|p| p.index == index && p.cote == cote) {
            return cache.get(i);
        }
        // Une taille non fabriquee se reduit depuis la plus petite qui la
        // couvre (net), jamais depuis une plus petite.
        let png = octets(index, icone_image::source_proche(&TAILLES, cote)?)?;
        let image = crate::gui::png::decode(png)?;
        let pixels = if image.largeur == cote && image.hauteur == cote {
            image.pixels
        } else {
            icone_image::rend(&image.pixels, image.largeur, image.hauteur, cote,
                Some(icone_image::Forme::Carree))
        };
        cache.push(Prete { index, cote, pixels });
        cache.last()
    }
}

/// Pose l'icone `index`, coin superieur gauche en `(x, y)`.
///
/// Ne dessine rien si l'image manque : une icone absente vaut mieux qu'un
/// carre gris, et le fond du bureau est deja peint dessous.
pub fn dessine(index: usize, x: usize, y: usize, cote: usize) {
    // BOUCHAUD_GFX_CULLING_AMONT_V1 : rien a composer si la trame ne presente
    // pas un pixel de l'icone -- verifie AVANT un eventuel decodage.
    if !crate::gui::framebuffer::decoupe_touche(x, y, cote, cote) {
        return;
    }
    let Some(prete) = prepare(index, cote) else { return };
    for ligne in 0..prete.cote {
        let debut = ligne * prete.cote;
        crate::gui::framebuffer::blit_argb_span(
            x,
            y + ligne,
            &prete.pixels[debut..debut + prete.cote],
        );
    }
}

/// Icone d'une application TIERCE (celle de son paquet, voir `app::manifest`).
///
/// `png` est le fichier tel que l'editeur l'a livre : taille, forme et
/// transparence quelconques. Il est decode, cadre sans deformation dans une
/// cellule de `cote` pixels PHYSIQUES (taille logique x echelle, voir
/// `icone_image::physique`), puis garde dans un cache borne. Un fichier
/// illisible ne dessine rien : jamais d'icone de remplacement qui ferait
/// passer l'application pour une autre.
pub fn dessine_externe(png: &[u8], x: usize, y: usize, cote: usize) {
    if cote == 0 || !crate::gui::framebuffer::decoupe_touche(x, y, cote, cote) {
        return;
    }
    let cle = icone_image::Cle::neuve(icone_image::empreinte(png), cote, None);
    // SAFETY : fil unique du gestionnaire de fenetres (voir l'en-tete).
    let cache = unsafe { &mut *core::ptr::addr_of_mut!(EXTERNES) };
    let Some(pixels) = cache.obtient(cle, || {
        use crate::kernel::security::natif::{ICONE_COTE, ICONE_OCTETS};
        // Un PNG commence par sa signature : la taille ne suffit pas a s'y tromper.
        if png.len() == ICONE_OCTETS && !png.starts_with(b"\x89PNG") {
            let pixels: Vec<u32> = png.chunks_exact(4).map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
            return Some(icone_image::rend(&pixels, ICONE_COTE, ICONE_COTE, cote, None));
        }
        let image = crate::gui::png::decode(png)?;
        Some(icone_image::rend(&image.pixels, image.largeur, image.hauteur, cote, None))
    }) else { return };
    for ligne in 0..cote {
        crate::gui::framebuffer::blit_argb_span(x, y + ligne, &pixels[ligne * cote..(ligne + 1) * cote]);
    }
}

/// L'icone d'un fichier ou d'un dossier, celle que montre Fichiers.
pub fn dessine_fichier(nom: &str, dossier: bool, x: usize, y: usize, cote: usize) {
    use crate::gui::genre_fichier::{genre, Genre};
    macro_rules! type_fichier {
        ($nom:literal) => { include_bytes!(concat!("../assets/atelier/fichiers/", $nom, "-48.png")).as_slice() };
    }
    dessine_externe(match genre(nom, dossier) {
        Genre::Dossier => type_fichier!("dossier"),
        Genre::Fichier => type_fichier!("fichier"),
        Genre::Texte => type_fichier!("texte"),
        Genre::Image => type_fichier!("image"),
        Genre::Code => type_fichier!("code"),
        Genre::Archive => type_fichier!("archive"),
        Genre::Executable => type_fichier!("executable"),
        Genre::Corbeille => type_fichier!("corbeille"),
    }, x, y, cote);
}

/// L'icone associee a un `kind` d'application, s'il en a une.
///
/// Le `kind` est ce que portent les fenetres et les entrees de menu ; l'indice
/// d'icone est celui de `window::ICONS`. Une seule traduction, ici, pour que la
/// barre des taches et le bureau ne puissent pas montrer deux images
/// differentes pour la meme application.
pub fn pour_kind(kind: usize) -> Option<usize> {
    match kind {
        crate::gui::window::KIND_NAVIGATEUR => Some(0),
        crate::gui::window::KIND_DOOM => Some(11),
        4 => Some(1), // Calculatrice
        0 => Some(2), // Terminal
        1 => Some(3), // Fichiers
        crate::gui::window::KIND_SERVICES => Some(5),
        crate::gui::window::KIND_NOTES => Some(6),
        crate::gui::window::KIND_OSI => Some(RESEAU),
        crate::gui::window::KIND_USB => Some(USB),
        crate::gui::window::KIND_FONDS => Some(FONDS),
        crate::gui::window::KIND_PERMISSIONS => Some(PERMISSIONS),
        crate::gui::window::KIND_ASSISTANT => Some(ASSISTANT),
        crate::gui::window::KIND_ENERGIE => Some(ENERGIE),
        crate::gui::window::KIND_STOCKAGE => Some(STOCKAGE),
        crate::gui::window::KIND_CONNEXIONS => Some(CONNEXIONS),
        crate::gui::window::KIND_PERSONNALISATION => Some(PERSONNALISATION),
        crate::gui::window::KIND_INSIGHTS => Some(7),
        crate::gui::window::KIND_LOGICIELS => Some(LOGICIELS),
        3 => Some(8), // Moniteur
        crate::gui::window::KIND_TACHES => Some(TACHES),
        crate::gui::window::KIND_JOURNAL => Some(9),
        _ => None,
    }
}

/// L'icone d'une fenetre, d'apres l'application qu'elle porte.
///
/// `Win` ne retient pas le `kind` qui l'a creee : c'est `App` qui dit ce
/// qu'elle est. Une seule traduction, ici, pour que la barre des taches et le
/// bureau ne puissent pas montrer deux images differentes pour la meme chose.
pub fn pour_app(app: &crate::gui::window::App) -> Option<usize> {
    use crate::gui::window::App;
    Some(match app {
        // BOUCHAUD_ICONE_PAR_IMAGE_V1 : une application d'Atelier passee en
        // ring 3 garde l'icone qu'elle avait dans le noyau -- designee par
        // le programme lance, pas par le titre que le client choisit.
        App::Application { client } => match client.image.as_str() {
            crate::gui::window_manager::CHEMIN_NOTES => 6,
            crate::gui::window_manager::CHEMIN_FICHIERS => 3,
            crate::gui::window_manager::CHEMIN_COMMANDE => 2,
            crate::gui::window_manager::CHEMIN_LOGICIELS => LOGICIELS,
            crate::gui::window_manager::CHEMIN_JOURNAL => 9,
            crate::gui::window_manager::CHEMIN_CALCULATRICE => 1,
            crate::gui::window_manager::CHEMIN_MONITEUR => 8,
            crate::gui::window_manager::CHEMIN_OSI => RESEAU,
            crate::gui::window_manager::CHEMIN_USB => USB,
            crate::gui::window_manager::CHEMIN_FONDS => FONDS,
            crate::gui::window_manager::CHEMIN_PERMISSIONS => PERMISSIONS,
            crate::gui::window_manager::CHEMIN_ASSISTANT => ASSISTANT,
            crate::gui::window_manager::CHEMIN_ENERGIE => ENERGIE,
            crate::gui::window_manager::CHEMIN_STOCKAGE => STOCKAGE,
            crate::gui::window_manager::CHEMIN_CONNEXIONS => CONNEXIONS,
            crate::gui::window_manager::CHEMIN_PERSONNALISATION => PERSONNALISATION,
            crate::gui::window_manager::CHEMIN_TACHES => TACHES,
            crate::gui::window_manager::CHEMIN_REGLAGES => 5,
            crate::gui::window_manager::CHEMIN_INSIGHTS => 7,
            _ => return None,
        },
        App::Navigateur { .. } => 0,
        App::Doom { .. } => 11,
    })
}
