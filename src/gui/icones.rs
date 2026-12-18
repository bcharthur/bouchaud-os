//! Les icones applicatives : des ASSETS Atelier, decodes une fois.
//!
//! # D'ou elles viennent (BOUCHAUD_ATELIER_ASSETS_V1)
//!
//! Chaque icone est une tuile Atelier -- carre arrondi en degrade, glyphe
//! Lucide (ISC) -- ecrite en SVG dans `assets/atelier/sources/apps/` par
//! `tools/assets/fabrique-atelier.py`, puis RENDUE par resvg a chaque taille
//! posee (18, 48, 56, 72 px). Rien n'est dessine ici : ce module choisit le PNG de
//! la bonne taille, le decode une fois, et le recopie.
//!
//! Les anciennes icones (disques et rectangles, puis PNG reduits a la volee,
//! icone Services en sur-echantillonnage) n'existent plus. Une taille rendue
//! depuis le vecteur est plus nette qu'une grande image reduite.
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
const SOURCES: [[&[u8]; 6]; 13] = [
    tuile!("navigateur"),
    tuile!("calculatrice"),
    tuile!("terminal"),
    tuile!("fichiers"),
    tuile!("edition"),
    tuile!("services"),
    tuile!("notes"),
    tuile!("insights"),
    tuile!("moniteur"),
    tuile!("journal"),
    tuile!("parametres"),
    tuile!("doom"),
    tuile!("lanceur"),
];

pub const NOMBRE: usize = SOURCES.len();

// Le dock a ses propres sources. Les menus, le bureau et la grille
// conservent leurs icones, y compris les ressources du profil local.
macro_rules! pictogramme {
    ($nom:literal) => {
        [
            include_bytes!(concat!("../assets/atelier/dock/", $nom, "-64.png")).as_slice(),
            include_bytes!(concat!("../assets/atelier/dock/", $nom, "-104.png")).as_slice(),
        ]
    };
}
pub const DOCK_LOGICIELS: usize = NOMBRE;
pub const DOCK_RUSTROVER: usize = NOMBRE + 1;
const DOCK: [[&[u8]; 2]; NOMBRE + 2] = [
    pictogramme!("navigateur"), pictogramme!("calculatrice"), pictogramme!("terminal"),
    pictogramme!("fichiers"), pictogramme!("edition"), pictogramme!("services"),
    pictogramme!("notes"), pictogramme!("insights"), pictogramme!("moniteur"),
    pictogramme!("journal"), pictogramme!("services"), pictogramme!("doom"),
    pictogramme!("lanceur"), pictogramme!("logiciels"), pictogramme!("rustrover"),
];

pub fn dessine_dock(index: usize, x: usize, y: usize, cote: usize) {
    if index < DOCK.len() {
        dessine(NOMBRE + index, x, y, cote);
    }
}

/// Indice de la tuile Parametres (pas encore d'application).
pub const PARAMETRES: usize = 10;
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
    if index >= NOMBRE + DOCK.len() || cote == 0 {
        return None;
    }
    // SAFETY : fil unique du gestionnaire de fenetres (voir l'en-tete).
    unsafe {
        let cache = &mut *core::ptr::addr_of_mut!(CACHE);
        if let Some(i) = cache.iter().position(|p| p.index == index && p.cote == cote) {
            return cache.get(i);
        }
        let pixels = if index >= NOMBRE {
            let pictos = DOCK.get(index - NOMBRE)?;
            let image = crate::gui::png::decode(pictos[usize::from(cote != TAILLE_DOCK)])?;
            if image.largeur == cote && image.hauteur == cote {
                image.pixels
            } else {
                icone_image::rend(&image.pixels, image.largeur, image.hauteur, cote, None)
            }
        } else {
            match depuis_disque(index, cote).or_else(|| octets(index, cote).map(|o| o.to_vec())) {
                Some(png) => {
                    let image = crate::gui::png::decode(&png)?;
                    if image.largeur != cote || image.hauteur != cote {
                        return None;
                    }
                    image.pixels
                }
                None => {
                    // Taille non fabriquee : on reduit depuis la plus petite taille
                    // fabriquee qui la couvre (net), jamais depuis une plus petite.
                    let source = icone_image::source_proche(&TAILLES, cote)?;
                    let grande = match depuis_disque(index, source) {
                        Some(png) => crate::gui::png::decode(&png)?,
                        None => crate::gui::png::decode(octets(index, source)?)?,
                    };
                    icone_image::rend(&grande.pixels, grande.largeur, grande.hauteur, cote,
                        Some(icone_image::Forme::Carree))
                }
            }
        };
        cache.push(Prete { index, cote, pixels });
        cache.last()
    }
}

/// BOUCHAUD_VISUELS_ICONES_V1 : l'icone d'origine de BouchaudVisuels, si le systeme la
/// porte (`userland/apps/visuels/prepare_icones.sh`) ; sinon la tuile d'Atelier.
fn depuis_disque(index: usize, cote: usize) -> Option<Vec<u8>> {
    let chemin = alloc::format!("/usr/share/visuels/icones/dock/{}-{}.png", index, cote);
    let fs = crate::fs::ramfs::fs();
    let noeud = fs.resolve(&chemin, 0)?;
    Some(fs.nodes[noeud].content.clone())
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
        let image = crate::gui::png::decode(png)?;
        Some(icone_image::rend(&image.pixels, image.largeur, image.hauteur, cote, None))
    }) else { return };
    for ligne in 0..cote {
        crate::gui::framebuffer::blit_argb_span(x, y + ligne, &pixels[ligne * cote..(ligne + 1) * cote]);
    }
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
        5 => Some(4), // Rustpad
        crate::gui::window::KIND_SERVICES => Some(5),
        crate::gui::window::KIND_NOTES => Some(6),
        crate::gui::window::KIND_INSIGHTS => Some(7),
        crate::gui::window::KIND_LOGICIELS => Some(12),
        3 => Some(8), // Moniteur
        // Icone provisoire : celle du Moniteur, en attendant l'image definitive.
        crate::gui::window::KIND_TACHES => Some(8),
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
            crate::gui::window_manager::CHEMIN_LOGICIELS => 12,
            crate::gui::window_manager::CHEMIN_JOURNAL => 9,
            crate::gui::window_manager::CHEMIN_CALCULATRICE => 1,
            crate::gui::window_manager::CHEMIN_MONITEUR => 8,
            crate::gui::window_manager::CHEMIN_TACHES => 8,
            crate::gui::window_manager::CHEMIN_REGLAGES => 5,
            _ => return None,
        },
        App::Navigateur { .. } => 0,
        App::Doom { .. } => 11,
        App::Terminal { .. } => 2,
        App::Files { .. } => 3,
        App::Rustpad { .. } => 4,
        App::Services => 5,
        App::Notes { .. } => 6,
        App::Insights => 7,
        App::Monitor => 8,
        App::Journal { .. } => 9,
    })
}
