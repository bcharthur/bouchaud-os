//! Le fond vivant du bureau, calcule par le GPU dans la surface que l'ecran va
//! lire (etape 7 de `PILOTE_AMD_3D.md`).
//!
//! Une trame : le bureau depose le champ de vagues et les rectangles ou seul le
//! fond se voit ; le moteur de calcul les peint ; le moteur de copie porte le
//! reste, attend la borne du premier, puis echange la page. L'image du bureau
//! en memoire ordinaire ne contient PAS ces rectangles : qui la lit les demande
//! d'abord (`composition::materialise`).
//!
//! Sur ordre du labo seulement (`gpu gfx etape=11`, 12 pour rendre la main).
//! Au moindre doute, le bureau repeint tout au processeur.

use super::acces::{jusqua, pause, Gpu};
use super::calcul;
use super::memoire::{BUREAU, BUREAU_OCTETS, MC, ZONE};
use super::programmes::{Calque, Fond, CALQUE_HAUTEUR, CALQUE_LIGNE, FOND, VERRE};
use crate::drivers::composition_gpu::R;
use crate::kernel::sync::SpinLock;
use crate::kernel::timer::monotonic_ns;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};

pub const ZONES_MAX: usize = 24;
/// Le plus grand calque de widgets que le GPU sait poser.
pub const CALQUE_MAX: (u32, u32) = (CALQUE_LIGNE, CALQUE_HAUTEUR);
const L: u32 = 1920;
const H: u32 = 1080;
// Dans `memoire::BUREAU` : l'image, puis deux tables (celle d'un travail en
// cours n'est jamais reecrite).
pub(super) const IMAGE: u64 = 0;
pub(super) const TABLES: [u64; 2] = [8 << 20, (8 << 20) + 0x1_0000];
/// Le calque des widgets, puis le fond deja floute qu'on voit sous eux.
pub(super) const CALQUE: u64 = 9 << 20;
pub(super) const FLOUTEE: u64 = 24 << 20;
const CALQUE_OCTETS: u64 = 8 * (CALQUE_LIGNE * CALQUE_HAUTEUR) as u64;
const _: () = assert!(4 * (L * H) as u64 <= TABLES[0] && TABLES[0] + TABLES_OCTETS <= CALQUE
    && CALQUE + CALQUE_OCTETS <= 16 << 20 && FLOUTEE + 4 * (L * H) as u64 <= BUREAU_OCTETS);

const TABLES_OCTETS: u64 = 0x2_0000;

static EN_SERVICE: AtomicBool = AtomicBool::new(false);
/// Generation du fond que porte la memoire graphique.
static EPOQUE: AtomicU64 = AtomicU64::new(0);
static VOULUE: AtomicBool = AtomicBool::new(false);
/// Epoque, fond net, fond floute.
static DEPOSEE: SpinLock<Option<(u64, [Vec<u32>; 2])>> = SpinLock::new(None);

struct Trame {
    g: Option<Gpu>,
    zones: [R; ZONES_MAX],
    n: usize,
    table: usize,
    colonnes: u32,
    /// Ce que couvre le calque depose ; vide : aucun.
    vitre: R,
    /// Numero du dernier travail confie ; 0 : aucun.
    attendu: u32,
}
static TRAME: SpinLock<Trame> = SpinLock::new(Trame {
    g: None, zones: [R { x: 0, y: 0, l: 0, h: 0 }; ZONES_MAX], n: 0, table: 0, colonnes: 0, vitre: R { x: 0, y: 0, l: 0, h: 0 }, attendu: 0,
});

static TRAMES: AtomicU64 = AtomicU64::new(0);
static POINTS: AtomicU64 = AtomicU64::new(0);
static PERTES: AtomicU32 = AtomicU32::new(0);
static DEPOT_NS: AtomicU64 = AtomicU64::new(0);
static ENVOI_NS: AtomicU64 = AtomicU64::new(0);

pub fn en_service() -> bool { EN_SERVICE.load(Acquire) }

/// Le bureau doit-il deposer une copie de son fond ?
pub fn image_voulue() -> bool { VOULUE.load(Acquire) }
pub fn depose(epoque: u64, images: [Vec<u32>; 2]) {
    *DEPOSEE.lock() = Some((epoque, images));
    VOULUE.store(false, Release);
}

/// Monte le fond en memoire graphique, le relit, puis prend le service.
/// `calcul` tourne deja et aucune autre etape ne l'emploie.
pub(super) fn commence(g: Gpu) -> Result<&'static str, &'static str> {
    if en_service() {
        return Ok("fond-en-service");
    }
    *DEPOSEE.lock() = None;
    VOULUE.store(true, Release);
    let mut recue = None;
    // Le bureau la depose a sa prochaine trame.
    jusqua(3000, || { pause(5); recue = DEPOSEE.lock().take(); recue.is_some() });
    VOULUE.store(false, Release);
    let (epoque, images) = recue.ok_or("fond-non-depose")?;
    for (ou, image) in [IMAGE, FLOUTEE].into_iter().zip(&images) {
        if image.len() != (L * H) as usize {
            return Err("fond-autre-taille");
        }
        for (i, v) in image.iter().enumerate() {
            g.pose_bureau(ou + 4 * i as u64, *v);
        }
        g.relit_bureau(ou);
        g.vidange();
        if image.iter().enumerate().step_by(61).any(|(i, v)| g.relit_bureau(ou + 4 * i as u64) != *v) {
            return Err("fond-mal-monte");
        }
    }
    // La table part a chaque avance du champ : mot par mot en memoire non
    // cachee, elle coutait 1,5 ms par trame, plus que le calcul evite.
    crate::kernel::vmm::passe_en_ecriture_combinee(g.mem_bureau(TABLES[0]) as u64, TABLES_OCTETS)?;
    crate::kernel::vmm::passe_en_ecriture_combinee(g.mem_bureau(CALQUE) as u64, CALQUE_OCTETS)?;
    calcul::place(g, calcul::VIVANT, FOND);
    calcul::place(g, calcul::VITRE, VERRE);
    calcul::prouve(g)?;
    {
        let mut t = TRAME.lock();
        (t.g, t.n, t.attendu, t.vitre) = (Some(g), 0, 0, R::default());
    }
    EPOQUE.store(epoque, Release);
    EN_SERVICE.store(true, Release);
    crate::serial_println!("BOUCHAUD_AMD_BUREAU fond=gpu epoque={}", epoque);
    Ok("fond-en-service")
}

/// Rend la main au processeur ; le bureau repeint a sa prochaine trame.
pub(super) fn cesse() -> &'static str {
    EN_SERVICE.store(false, Release);
    // La trame en cours, s'il y en a une, finit avec le moteur.
    pause(40);
    "fond-retire"
}

/// Le labo bloque la file au milieu du service.
pub(super) fn bloque() -> Result<(), &'static str> {
    let mut t = TRAME.lock();
    let g = t.g.ok_or("hors-service")?;
    let attendu = t.attendu;
    if attendu != 0 && !jusqua(20, || calcul::fini(g, attendu)) {
        return Err("borne-muette");
    }
    t.attendu = calcul::confie_un_blocage(g)?;
    Ok(())
}

/// La trame n'a pas pu partir ainsi : une seconde au processeur, plutot que de
/// tout repeindre a chaque trame.
pub fn suspend() {
    REPRISE_NS.store(monotonic_ns() + 1_000_000_000, Release);
}
static REPRISE_NS: AtomicU64 = AtomicU64::new(0);

fn perd(t: &mut Trame, cause: &str) {
    EN_SERVICE.store(false, Release);
    if let (Some(g), true) = (t.g, t.attendu != 0) {
        calcul::libere(g, t.attendu);
    }
    (t.n, t.attendu) = (0, 0);
    PERTES.fetch_add(1, Relaxed);
    crate::serial_println!("BOUCHAUD_AMD_BUREAU fond=processeur cause={}", cause);
}

/// Le GPU peut-il peindre le fond `epoque` a cette trame ? Son travail
/// precedent doit etre fini : c'est ici qu'un moteur bloque se voit.
pub fn pret(epoque: u64) -> bool {
    if !en_service() || EPOQUE.load(Acquire) != epoque || monotonic_ns() < REPRISE_NS.load(Acquire) {
        return false;
    }
    let mut t = TRAME.lock();
    let Some(g) = t.g else { return false };
    let attendu = t.attendu;
    if attendu != 0 && !jusqua(4, || calcul::fini(g, attendu)) {
        perd(&mut t, "borne-muette");
        return false;
    }
    true
}

/// Le moteur de copie attend trop : si c'est apres nous, le liberer.
pub(super) fn delivre() {
    let mut t = TRAME.lock();
    let (Some(g), attendu) = (t.g, t.attendu) else { return };
    if attendu != 0 && !calcul::fini(g, attendu) {
        perd(&mut t, "copie-en-attente");
    }
}

/// Les rectangles de cette trame, et le champ s'il a change.
pub fn prepare(zones: &[R], champ: Option<(u32, impl Iterator<Item = i32>)>) {
    let mut t = TRAME.lock();
    t.n = zones.len().min(ZONES_MAX);
    let n = t.n;
    t.zones[..n].copy_from_slice(&zones[..n]);
    let (Some(g), Some((colonnes, table))) = (t.g, champ) else { return };
    let debut = monotonic_ns();
    t.table ^= 1;
    t.colonnes = colonnes;
    let ou = TABLES[t.table];
    let mut dernier = ou;
    for (i, v) in table.enumerate() {
        dernier = ou + 4 * i as u64;
        g.pose_bureau(dernier, v as u32);
    }
    // Les ecritures combinees sortent du processeur avant la sonnette.
    unsafe { core::arch::asm!("sfence", options(nostack, preserves_flags)) };
    g.relit_bureau(dernier);
    DEPOT_NS.fetch_add(monotonic_ns() - debut, Relaxed);
}

/// Depose le calque des widgets : `ligne(y)` rend ce qui a change de cette
/// ligne -- la premiere colonne, ses couleurs ARGB, et les segments sous
/// lesquels le fond est floute. A appeler apres `pret` : plus aucun travail ne le lit.
pub fn depose_calque<'a>(ou: R, ligne: impl Fn(usize) -> Option<(usize, &'a [u32], [(i32, i32); 3])>) {
    let mut t = TRAME.lock();
    let Some(g) = t.g else { return };
    if ou.vide() || ou.l > CALQUE_LIGNE as i32 || ou.h > CALQUE_HAUTEUR as i32 || ou.x < 0 || ou.y < 0 {
        t.vitre = R::default();
        return;
    }
    let mut dernier = CALQUE;
    for y in 0..ou.h as usize {
        let Some((g0, couleurs, flous)) = ligne(y) else { continue };
        for (x, &argb) in (g0..ou.l as usize).zip(couleurs) {
            let flou = flous.iter().any(|(a, b)| (*a..*b).contains(&(x as i32)));
            dernier = CALQUE + 8 * (y * CALQUE_LIGNE as usize + x) as u64;
            g.pose_bureau(dernier, argb);
            g.pose_bureau(dernier + 4, if flou { (FLOUTEE - IMAGE) as u32 } else { 0 });
        }
    }
    unsafe { core::arch::asm!("sfence", options(nostack, preserves_flags)) };
    g.relit_bureau(dernier);
    t.vitre = ou;
}

/// Ce que couvre le calque depose.
pub fn vitre() -> R { TRAME.lock().vitre }

/// Les rectangles que l'image du bureau ne contient pas.
pub fn zones() -> ([R; ZONES_MAX], usize) {
    let t = TRAME.lock();
    (t.zones, if en_service() { t.n } else { 0 })
}

/// Lance la peinture de `morceaux` dans la surface `vers`. Rend la borne a
/// attendre avant de montrer cette surface.
pub(super) fn peint(vers: u64, morceaux: &[R]) -> Option<(u64, u32)> {
    let mut t = TRAME.lock();
    let g = t.g.filter(|_| en_service() && t.colonnes != 0)?;
    let debut = monotonic_ns();
    let f = Fond { image: MC + BUREAU + IMAGE, vers, table: MC + BUREAU + TABLES[t.table], largeur: L, hauteur: H, colonnes: t.colonnes };
    let mut mots = Vec::with_capacity(morceaux.len() * super::programmes::MOTS);
    for r in morceaux {
        // Aucun rectangle n'est a cheval : `fond::confie_au_gpu` les separe.
        let v = t.vitre;
        let calque = v.touche(r).then_some(Calque { ecart: (CALQUE - IMAGE) as u32, ou: (v.x as u32, v.y as u32, v.l as u32, v.h as u32) });
        let programme = if calque.is_some() { calcul::VITRE } else { calcul::VIVANT };
        mots.extend_from_slice(&f.commandes(MC + ZONE + programme,
            (r.x as u32, r.y as u32, r.droite() as u32, r.bas() as u32), calque)?);
    }
    let Ok(numero) = calcul::confie(g, &mots) else {
        perd(&mut t, "trop-long");
        return None;
    };
    t.attendu = numero;
    TRAMES.fetch_add(1, Relaxed);
    POINTS.fetch_add(morceaux.iter().map(|r| r.aire()).sum(), Relaxed);
    ENVOI_NS.fetch_add(monotonic_ns() - debut, Relaxed);
    Some((calcul::adresse_borne(), numero))
}

pub fn releve_json(t: &mut impl Write) {
    let n = TRAMES.load(Relaxed);
    let _ = write!(t, ",\"bureau\":{{\"en_service\":{},\"trames\":{},\"points\":{},\"pertes\":{},\"depot_ns\":{},\"envoi_ns\":{}}}",
        en_service(), n, POINTS.load(Relaxed), PERTES.load(Relaxed),
        DEPOT_NS.load(Relaxed) / n.max(1), ENVOI_NS.load(Relaxed) / n.max(1));
}
