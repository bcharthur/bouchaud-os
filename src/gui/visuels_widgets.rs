//! BOUCHAUD_VISUELS_WIDGETS_V2 : les widgets du bureau sont ceux de BouchaudVisuels,
//! executes par `/bin/visuels-widgets` (anneau 3, leur code C++ intact). Le
//! bureau ne fait que composer leur image, ARGB premultiplie, sous les
//! fenetres. Sans le programme, les widgets d'Atelier restent.

use alloc::{string::String, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::{Acquire, Release}};

use crate::gui::framebuffer as fb;
use crate::gui::client::Client;
use crate::gui::windowing::Rect;
use crate::kernel::sync::SleepMutex;

const CHEMIN: &str = "/bin/visuels-widgets";
/// La disposition de `userland/apps/visuels/widgets_app.cpp`.
pub const LARGEUR: usize = 356;
pub const HAUTEUR: usize = 356;
const CARTES: [(i32, i32, u32, u32); 3] = [(0, 0, 170, 170), (186, 0, 170, 170), (0, 186, 356, 170)];
const RAYON: u32 = 26;

static IMAGE: SleepMutex<Vec<u32>> = SleepMutex::new(Vec::new());
static PRETE: AtomicBool = AtomicBool::new(false);

/// Lance le programme des widgets, une fois, au demarrage du bureau.
pub fn lance(cwd: usize) -> Option<Client> {
    let sombre = crate::gui::atelier::reglages::apparence() == crate::gui::atelier::theme::Apparence::Sombre;
    let env = [String::from(if sombre { "VISUELS_SOMBRE=1" } else { "VISUELS_SOMBRE=0" })];
    match Client::lance_avec(CHEMIN, "Widgets", cwd, (LARGEUR, HAUTEUR), (LARGEUR, HAUTEUR), &env) {
        Ok(mut client) => {
            crate::serial_println!("BOUCHAUD_VISUELS_WIDGETS_LANCE pid={}", client.pid);
            client.envoie_configuration(false);
            Some(client)
        }
        Err(e) => {
            crate::serial_println!("BOUCHAUD_VISUELS_WIDGETS_ABSENT {}", e);
            None
        }
    }
}

/// Releve les trames du programme. Vrai quand l'image a change.
pub fn pompe(client: &mut Client) -> bool {
    if !client.pompe() {
        return false;
    }
    let mut image = IMAGE.lock();
    image.resize(LARGEUR * HAUTEUR, 0);
    for (y, ligne) in image.chunks_mut(LARGEUR).enumerate() {
        crate::gui::widgets::copie_face_client(client, y, 0, 0, ligne);
    }
    if !PRETE.swap(true, Release) {
        crate::serial_println!("BOUCHAUD_VISUELS_WIDGETS_AFFICHES");
    }
    true
}

pub fn prets() -> bool {
    PRETE.load(Acquire)
}

/// Pose les widgets en (x, y) : le verre (fond floute) sous chaque carte, puis
/// leurs pixels par-dessus.
pub fn dessine(x: usize, y: usize) {
    for (cx, cy, l, h) in CARTES {
        crate::gui::atelier::matiere::flou_arriere(Rect::new(x as i32 + cx, y as i32 + cy, l, h), RAYON, 12);
    }
    pose_premultiplie(x, y, LARGEUR, &IMAGE.lock());
}

/// Compose une image ARGB premultiplie de `largeur` pixels par ligne.
pub fn pose_premultiplie(x: usize, y: usize, largeur: usize, image: &[u32]) {
    for (j, ligne) in image.chunks(largeur).enumerate() {
        for (i, &p) in ligne.iter().enumerate() {
            let a = p >> 24;
            if a == 0 {
                continue;
            }
            // Premultiplie vers droit : ce qu'attend le melange du tampon.
            let droit = |c: u32| (c * 255 / a).min(255);
            let rgb = droit((p >> 16) & 255) << 16 | droit((p >> 8) & 255) << 8 | droit(p & 255);
            fb::blend_rgb(x + i, y + j, rgb, a as u8);
        }
    }
}
