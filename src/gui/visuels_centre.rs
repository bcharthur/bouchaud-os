//! BOUCHAUD_VISUELS_CENTRE_V2 : le centre de controle est celui de BouchaudVisuels,
//! execute par `/bin/visuels-centre` (anneau 3, leurs blocs C++ intacts).
//!
//! Lance a l'ouverture avec l'etat du systeme dans l'environnement, tue a la
//! fermeture. Le bureau lui transmet le pointeur ; il renvoie les reglages par
//! des titres « visuels:cle=valeur ». Absent, le centre d'Atelier reste.

use alloc::{format, string::String, vec::Vec};

use crate::gui::framebuffer as fb;
use crate::gui::client::Client;
use crate::gui::windowing::Rect;
use crate::kernel::sync::SleepMutex;

const CHEMIN: &str = "/bin/visuels-centre";
/// La surface de `userland/apps/visuels/centre_app.cpp`.
const LARGEUR: usize = 308;
const HAUTEUR: usize = 560;
/// Les plaques de verre de leur grille par defaut (`visuels-centre --image`).
const VERRES: [(i32, i32, u32, u32, u32); 12] = [
    (8, 8, 140, 64, 32), (160, 8, 140, 140, 30), (8, 84, 140, 64, 32), (8, 160, 140, 64, 32),
    (160, 160, 64, 64, 32), (236, 160, 64, 64, 32), (8, 236, 64, 64, 32), (84, 236, 64, 64, 32),
    (160, 236, 140, 64, 32), (8, 312, 292, 64, 26), (8, 388, 292, 64, 26), (98, 464, 112, 24, 12),
];
const BAS: i32 = 496;

struct Panneau {
    client: Client,
    image: Vec<u32>,
    titre: String,
}

static PANNEAU: SleepMutex<Option<Panneau>> = SleepMutex::new(None);

/// Ce que le panneau demande au systeme.
pub enum Reglage {
    Volume(u8),
    Luminosite(u8),
    Sombre(bool),
    /// Une action de `radio_pilotage` : allumer ou chercher, rien d'autre.
    Radio(u8),
}

fn origine() -> (i32, i32) {
    ((fb::width() as i32 - LARGEUR as i32 - 8).max(0), crate::gui::window::BAR_H as i32 + 4)
}

pub fn rect() -> Rect {
    let (x, y) = origine();
    Rect::new(x, y, LARGEUR as u32, HAUTEUR as u32)
}

pub fn dans_panneau(mx: i32, my: i32) -> bool {
    let (x, y) = origine();
    mx >= x && mx < x + LARGEUR as i32 && my >= y && my < y + BAS
}

pub fn actif() -> bool {
    PANNEAU.lock().is_some()
}

/// Lance le panneau. Faux s'il est absent : l'appelant garde celui d'Atelier.
pub fn ouvre(cwd: usize) -> bool {
    use crate::drivers::ac97;
    use crate::gui::atelier::{reglages, theme::Apparence};
    let son = ac97::pret() || ac97::init();
    let wifi = crate::drivers::e1000::wifi_porte_le_trafic();
    // La luminosite du bureau va de 20 a 100 ; le curseur de BouchaudVisuels de 0 a 100.
    let luminosite = (reglages::luminosite().saturating_sub(20) as u32) * 100 / 80;
    let env = [
        format!("VISUELS_SOMBRE={}", (reglages::apparence() == Apparence::Sombre) as u8),
        format!("VISUELS_WIFI={}", if wifi { 1 } else { -1 }),
        format!("VISUELS_VOLUME={}", if son { ac97::volume() } else { 0 }),
        format!("VISUELS_MUET={}", (son && ac97::muet()) as u8),
        format!("VISUELS_LUMINOSITE={}", luminosite),
    ];
    match Client::lance_avec(CHEMIN, "Centre de controle", cwd, (LARGEUR, HAUTEUR), (LARGEUR, HAUTEUR), &env) {
        Ok(mut client) => {
            crate::serial_println!("BOUCHAUD_VISUELS_CENTRE_LANCE pid={}", client.pid);
            client.envoie_configuration(false);
            *PANNEAU.lock() = Some(Panneau { client, image: Vec::new(), titre: String::new() });
            true
        }
        Err(e) => {
            crate::serial_println!("BOUCHAUD_VISUELS_CENTRE_ABSENT {}", e);
            false
        }
    }
}

pub fn ferme() {
    // Le `Drop` du client termine le processus.
    let ancien = PANNEAU.lock().take();
    drop(ancien);
}

/// Transmet le pointeur, en coordonnees du panneau.
pub fn pointeur(mx: i32, my: i32, boutons: u32) {
    let (x, y) = origine();
    if let Some(p) = PANNEAU.lock().as_mut() {
        p.client.envoie_pointeur(mx - x, my - y, boutons);
    }
}

/// Releve le panneau : (son image a change, le reglage demande).
pub fn pompe() -> (bool, Option<Reglage>) {
    let mut garde = PANNEAU.lock();
    let Some(p) = garde.as_mut() else { return (false, None) };
    let trame = p.client.pompe();
    if trame {
        let premiere = p.image.is_empty();
        p.image.resize(LARGEUR * HAUTEUR, 0);
        for (y, ligne) in p.image.chunks_mut(LARGEUR).enumerate() {
            crate::gui::widgets::copie_face_client(&p.client, y, 0, 0, ligne);
        }
        if premiere {
            crate::serial_println!("BOUCHAUD_VISUELS_CENTRE_AFFICHE");
        }
    }
    let mut reglage = None;
    if p.client.titre != p.titre {
        p.titre = p.client.titre.clone();
        reglage = lit_reglage(&p.titre);
    }
    (trame, reglage)
}

/// « visuels:cle=valeur », envoye par le panneau ou par les Reglages dans un
/// message de titre. La valeur va de 0 a 100.
pub fn lit_reglage(titre: &str) -> Option<Reglage> {
    let (cle, valeur) = titre.strip_prefix("visuels:")?.split_once('=')?;
    let v = valeur.parse::<u8>().unwrap_or(0).min(100);
    match cle {
        "volume" => Some(Reglage::Volume(v)),
        "luminosite" => Some(Reglage::Luminosite(20 + (v as u32 * 80 / 100) as u8)),
        "sombre" => Some(Reglage::Sombre(v != 0)),
        "radio" if matches!(v, 1 | 3 | 6 | 7) => Some(Reglage::Radio(v)),
        _ => None,
    }
}

pub fn dessine() {
    let garde = PANNEAU.lock();
    let Some(p) = garde.as_ref() else { return };
    if p.image.is_empty() {
        return;
    }
    let (x, y) = origine();
    for (vx, vy, l, h, rayon) in VERRES {
        crate::gui::atelier::matiere::flou_arriere(Rect::new(x + vx, y + vy, l, h), rayon, 12);
    }
    crate::gui::visuels_widgets::pose_premultiplie(x as usize, y as usize, LARGEUR, &p.image);
}
