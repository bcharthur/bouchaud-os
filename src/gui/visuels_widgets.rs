//! BOUCHAUD_WIDGETS_RAPIDES_V1 : reglages rapides, calendrier, etat de la
//! machine, dessines par `/bin/visuels-widgets` (anneau 3). Le bureau compose
//! leur image, ARGB premultiplie, sous les fenetres ; il leur transmet le
//! pointeur et applique les reglages qu'ils demandent. Sans le programme, les widgets d'Atelier restent.

use alloc::{string::String, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::{Acquire, Release}};

use crate::gui::framebuffer as fb;
use crate::gui::client::Client;
use crate::gui::windowing::Rect;
use crate::kernel::sync::SleepMutex;

const CHEMIN: &str = "/bin/visuels-widgets";
/// La disposition de `userland/apps/visuels/widgets_app.cpp`.
pub const LARGEUR: usize = 356;
pub const HAUTEUR: usize = 516;
// Plus grand, le GPU ne les composerait plus.
const _: () = assert!(LARGEUR as u32 <= crate::drivers::amd::bureau::CALQUE_MAX.0 && HAUTEUR as u32 <= crate::drivers::amd::bureau::CALQUE_MAX.1);
pub const CARTES: [(i32, i32, u32, u32); 3] = [(0, 0, 356, 172), (0, 188, 356, 196), (0, 400, 356, 116)];
pub const RAYON: u32 = 26;

static IMAGE: SleepMutex<Vec<u32>> = SleepMutex::new(Vec::new());
/// Change a chaque image recue.
static NUMERO: AtomicU64 = AtomicU64::new(0);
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

/// Transmet un geste. `nu` : rien ne recouvre le bureau sous le pointeur. Un
/// geste commence sur une carte lui reste jusqu'au relachement.
pub fn pointeur(client: &mut Client, x: i32, y: i32, boutons: u32, nu: bool) {
    static TENU: AtomicBool = AtomicBool::new(false);
    static AVANT: AtomicBool = AtomicBool::new(false);
    let appuye = boutons & 1 != 0;
    let debute = !AVANT.swap(appuye, Release) && appuye;
    let dedans = CARTES.iter().any(|&(cx, cy, l, h)| x >= cx && x < cx + l as i32 && y >= cy && y < cy + h as i32);
    if debute && nu && dedans && prets() { TENU.store(true, Release); }
    if TENU.load(Acquire) {
        client.envoie_pointeur(x, y, boutons);
        if !appuye { TENU.store(false, Release); }
    }
}

/// Releve le programme : (son image a change, le reglage demande).
pub fn pompe(client: &mut Client) -> (bool, Option<crate::gui::reglage_demande::Reglage>) {
    let trame = client.pompe();
    let reglage = crate::gui::reglage_demande::lit_reglage(&client.titre);
    if reglage.is_some() { client.titre.clear(); }
    if !trame { return (false, reglage); }
    let mut image = IMAGE.lock();
    image.resize(LARGEUR * HAUTEUR, 0);
    for (y, ligne) in image.chunks_mut(LARGEUR).enumerate() {
        crate::gui::widgets::copie_face_client(client, y, 0, 0, ligne);
    }
    redresse(&mut image);
    NUMERO.fetch_add(1, Release);
    if !PRETE.swap(true, Release) {
        crate::serial_println!("BOUCHAUD_VISUELS_WIDGETS_AFFICHES");
    }
    (true, reglage)
}

pub fn prets() -> bool {
    PRETE.load(Acquire)
}

pub fn numero() -> u64 {
    NUMERO.load(Acquire)
}

/// L'image des widgets, `LARGEUR` pixels par ligne.
pub fn avec_image<T>(lit: impl FnOnce(&[u32]) -> T) -> T {
    lit(&IMAGE.lock())
}

/// Les cartes, pour des widgets poses en (x, y).
pub fn cartes(x: i32, y: i32) -> [Rect; 3] {
    CARTES.map(|(cx, cy, l, h)| Rect::new(x + cx, y + cy, l, h))
}

/// Pose les widgets en (x, y) : le verre (fond floute) sous chaque carte, puis
/// leurs pixels par-dessus.
pub fn dessine(x: usize, y: usize) {
    let cartes = cartes(x as i32, y as i32);
    let image = IMAGE.lock();
    let ligne = |ecran: usize| {
        let debut = ecran.wrapping_sub(y).wrapping_mul(LARGEUR);
        if let Some(l) = image.get(debut..debut.wrapping_add(LARGEUR)) {
            fb::blit_argb_span(x, ecran, l);
        }
    };
    // Rien que le fond d'ecran sous les widgets : son flou est deja pret.
    if crate::gui::atelier::fond::dessine_verre(&cartes, RAYON as i32, &ligne) {
        return;
    }
    for carte in cartes {
        crate::gui::atelier::matiere::flou_arriere(carte, RAYON, 12);
    }
    let (_, y0, _, y1) = fb::clip_rect();
    (y0.max(y)..y1.min(y + HAUTEUR)).for_each(ligne);
}

/// Une seule conversion par image du client, quelle que soit la frequence
/// de recomposition de son fond. Conserver les arrondis du chemin scalaire.
pub fn redresse(image: &mut [u32]) {
    for p in image {
        let a = *p >> 24;
        if a == 0 || a == 255 { continue; }
        let droit = |c:u32| (c * 255 / a).min(255);
        *p = (a<<24) | droit((*p>>16)&255)<<16 | droit((*p>>8)&255)<<8 | droit(*p&255);
    }
}

pub fn pose_argb(x: usize, y: usize, largeur: usize, image: &[u32]) {
    let (_,y0,_,y1) = fb::clip_rect();
    for (j,ligne) in image.chunks(largeur).enumerate().take(y1.saturating_sub(y)).skip(y0.saturating_sub(y)) {
        fb::blit_argb_span(x, y+j, ligne);
    }
}
