//! BOUCHAUD_LAB_OBSERVATION_V1 : les yeux et les mains du laboratoire.
//!
//! LAB seulement : BRDP n'existe que dans une image construite avec le jeton
//! LAB, et chaque commande exige une session authentifiee.
//!
//! * Yeux : le bureau compose (le double tampon, ce qui est presente a
//!   l'ecran) copie a la demande par le fil du bureau, entre deux trames,
//!   compresse en QOI, lu par tranches. Rien n'est capture sans demande.
//! * Mains : souris et clavier injectes au MEME endroit que les peripheriques
//!   USB. Ce sont des entrees SYNTHETIQUES : elles prouvent le bureau et les
//!   applications, pas le materiel. Des que l'utilisateur bouge sa vraie
//!   souris, elles sont refusees pendant dix secondes.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

use crate::kernel::sync::SleepMutex;

/// Echelle demandee (1, 2 ou 4) ; 0 : aucune demande.
static DEMANDE: AtomicU32 = AtomicU32::new(0);
static SEQUENCE: AtomicU32 = AtomicU32::new(0);

struct Image {
    octets: Vec<u8>,
    largeur: usize,
    hauteur: usize,
    prise_ms: u64,
    encodage_ms: u64,
}

static IMAGE: SleepMutex<Image> =
    SleepMutex::new(Image { octets: Vec::new(), largeur: 0, hauteur: 0, prise_ms: 0, encodage_ms: 0 });

/// Demande une capture ; rend le numero qu'elle portera.
pub fn demande(echelle: u32) -> u32 {
    DEMANDE.store(echelle.clamp(1, 4), Release);
    SEQUENCE.load(Acquire).wrapping_add(1)
}

pub fn demandee() -> bool {
    DEMANDE.load(Acquire) != 0
}

/// Appele par le fil du bureau entre deux trames.
pub fn pompe() {
    let e = DEMANDE.swap(0, AcqRel) as usize;
    if e == 0 {
        return;
    }
    let debut = crate::kernel::timer::monotonic_ms();
    let (le, he) = (crate::drivers::gfx::width(), crate::drivers::gfx::height());
    let (l, h) = (le / e, he / e);
    let image = super::qoi::encode(l, h, |x, y| {
        if e == 1 {
            return crate::drivers::gfx::get_pixel_rgb(x, y);
        }
        // Reduction par moyenne d'un bloc e x e.
        let (mut r, mut v, mut b) = (0u32, 0u32, 0u32);
        for j in 0..e {
            for &p in crate::drivers::gfx::ligne_mut(x * e, y * e + j, e).iter() {
                r += (p >> 16) & 0xff;
                v += (p >> 8) & 0xff;
                b += p & 0xff;
            }
        }
        let n = (e * e) as u32;
        (r / n) << 16 | (v / n) << 8 | (b / n)
    });
    let Some(octets) = image else {
        crate::serial_println!("BOUCHAUD_LAB_CAPTURE memoire insuffisante");
        return;
    };
    let fin = crate::kernel::timer::monotonic_ms();
    *IMAGE.lock() = Image { octets, largeur: l, hauteur: h, prise_ms: debut, encodage_ms: fin - debut };
    SEQUENCE.fetch_add(1, AcqRel);
}

/// (sequence, largeur, hauteur, octets, instant, duree d'encodage).
pub fn etat() -> (u32, usize, usize, usize, u64, u64) {
    let i = IMAGE.lock();
    (SEQUENCE.load(Acquire), i.largeur, i.hauteur, i.octets.len(), i.prise_ms, i.encodage_ms)
}

/// Appelle `sortie` avec chaque octet de la tranche demandee ; rend sa taille.
pub fn lit(debut: usize, n: usize, mut sortie: impl FnMut(u8)) -> usize {
    let i = IMAGE.lock();
    let debut = debut.min(i.octets.len());
    let fin = debut.saturating_add(n).min(i.octets.len());
    i.octets[debut..fin].iter().for_each(|o| sortie(*o));
    fin - debut
}

// --- Entrees synthetiques ----------------------------------------------------

/// Duree pendant laquelle l'activite reelle garde la main.
const PRIORITE_UTILISATEUR_MS: u64 = 10_000;
static ACTIVITE_REELLE_MS: AtomicU64 = AtomicU64::new(0);
/// Source de boutons des entrees synthetiques ; 0 : pas encore reservee.
static SOURCE: AtomicUsize = AtomicUsize::new(0);

fn source() -> usize {
    let s = SOURCE.load(Acquire);
    if s != 0 {
        return s;
    }
    let neuve = crate::drivers::mouse::reserve_source_souris();
    SOURCE.store(neuve, Release);
    neuve
}

/// Appele par le chemin souris pour tout rapport qui bouge ou clique.
pub fn note_souris(source_du_rapport: usize) {
    let s = SOURCE.load(Acquire);
    if source_du_rapport != s || s == 0 {
        ACTIVITE_REELLE_MS.store(crate::kernel::timer::monotonic_ms().max(1), Release);
        // Un bouton synthetique ne reste jamais enfonce sous la main de
        // l'utilisateur.
        if s != 0 {
            crate::drivers::mouse::relache_source(s);
        }
    }
}

fn utilisateur_actif() -> bool {
    let t = ACTIVITE_REELLE_MS.load(Acquire);
    t != 0 && crate::kernel::timer::monotonic_ms().saturating_sub(t) < PRIORITE_UTILISATEUR_MS
}

/// Place le pointeur en (x, y), puis pose les boutons et la molette.
pub fn souris(x: usize, y: usize, boutons: u8, molette: i8) -> bool {
    if utilisateur_actif() {
        return false;
    }
    let s = source();
    let avant = crate::drivers::mouse::buttons();
    // Le deplacement se fait avec les boutons en place : un glisser-deposer
    // est une suite de positions bouton tenu.
    for _ in 0..64 {
        let (cx, cy) = crate::drivers::mouse::pos();
        let dx = (x as i64 - cx as i64).clamp(-127, 127) as i8;
        let dy = (y as i64 - cy as i64).clamp(-127, 127) as i8;
        if dx == 0 && dy == 0 {
            break;
        }
        crate::drivers::mouse::inject_usb_report(s, avant, dx, dy, 0);
        let (nx, ny) = crate::drivers::mouse::pos();
        if (nx, ny) == (cx, cy) {
            break; // bord de l'ecran
        }
    }
    crate::drivers::mouse::inject_usb_report(s, boutons, 0, 0, molette);
    true
}

/// Les gestes a jouer. La machine les joue elle-meme, mille rapports par
/// seconde comme une vraie souris : le reseau n'en fait pas trembler un.
static GESTES: SleepMutex<super::gestes::File> = SleepMutex::new(super::gestes::File::neuve());

/// Met un geste en file ; rend ce qui reste a jouer (ms), `None` s'il est refuse.
pub fn geste(g: super::gestes::Geste) -> Option<u32> {
    static JOUEUR: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    if utilisateur_actif() { return None; }
    if !JOUEUR.swap(true, AcqRel) && !crate::kernel::task::spawn_noyau_priorite(joue, "gestes-lab", crate::kernel::task::Priorite::Normale) {
        JOUEUR.store(false, Release);
        return None;
    }
    let mut f = GESTES.lock();
    f.ajoute(g).then(|| f.attente_ms())
}

pub fn gestes_en_attente() -> u32 { GESTES.lock().attente_ms() }

fn joue() -> ! {
    let mut avant = 0;
    loop {
        let t = crate::kernel::timer::monotonic_ns() / 1000;
        let (x, y) = crate::drivers::mouse::pos();
        let mut f = GESTES.lock();
        let rapport = f.rapport(t.saturating_sub(avant) as u32, (x as i32, y as i32));
        drop(f);
        avant = t;
        let Some(r) = rapport else {
            crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(10));
            avant = crate::kernel::timer::monotonic_ns() / 1000;
            continue;
        };
        if !souris(r.x.max(0) as usize, r.y.max(0) as usize, r.boutons, r.molette) { GESTES.lock().vide(); }
        crate::kernel::task::sleep_ticks(1);
    }
}

/// Un octet de scancode (jeu 1) : appui, relachement (| 0x80) ou prefixe 0xE0.
pub fn touche(sc: u8) -> bool {
    if utilisateur_actif() {
        return false;
    }
    crate::drivers::keyboard::push_scancode(sc);
    true
}
