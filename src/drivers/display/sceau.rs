// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_QUESTION_SCELLEE_V1 -- ce que le noyau demande a la personne ne passe pas par
//! l'image du bureau.
//!
//! `/bin/bureau` ecrit dans l'image de l'ecran. Il pouvait donc recouvrir une question :
//! autre texte, memes boutons. Le panneau se dessine maintenant dans une memoire que lui
//! seul (le noyau) possede, et chaque chemin vers l'ecran prend la ses points
//! (`Image::ligne`). Ce que le bureau dessine a cet endroit n'est jamais montre.
//!
//! Une reponse compte si le panneau a ete a l'ecran assez longtemps (`montre`), si le
//! pointeur etait montre la ou il etait (`fidele`), et si aucun service n'a parle pendant
//! ce temps (`sans_doute`) ; sinon la personne recopie un code (`gui/question.rs`).

use super::{height, sceau_image::{Curseur, Image}, tampon, width};
use crate::drivers::mouse;
use crate::kernel::sync::SpinLock;
use crate::kernel::{task, timer};
use alloc::{sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering::*};

static COURANT: SpinLock<Option<Arc<Image>>> = SpinLock::new(None);
static ACTIF: AtomicBool = AtomicBool::new(false);
/// La question montree, et depuis quand (0 : pas encore).
static IDENTITE: AtomicU64 = AtomicU64::new(0);
static MONTRE_MS: AtomicU64 = AtomicU64::new(0);
/// `mouse::douteuses()` quand elle est apparue.
static DOUTEUSES: AtomicU64 = AtomicU64::new(0);
/// Ou le pointeur est montre, et si le noyau doit le dessiner lui-meme.
static CURSEUR: AtomicU64 = AtomicU64::new(0);
static CURSEUR_DESSINE: AtomicBool = AtomicBool::new(true);

// --- Dessiner a part -------------------------------------------------------------------

static CIBLE: AtomicPtr<u32> = AtomicPtr::new(core::ptr::null_mut());
static CIBLE_POINTS: AtomicUsize = AtomicUsize::new(0);
static CIBLE_FIL: AtomicUsize = AtomicUsize::new(0);

fn moi() -> usize { task::try_current().map_or(0, |t| t as *const _ as usize) }

/// La ou dessine ce fil, s'il dessine un panneau.
#[inline]
pub(super) fn cible() -> Option<&'static mut [u32]> {
    let fil = CIBLE_FIL.load(Acquire);
    if fil == 0 || fil != moi() { return None; }
    // SAFETY : `a_part` tient cette memoire et ne la rend qu'apres avoir efface CIBLE_FIL ;
    // un seul fil y dessine.
    Some(unsafe { core::slice::from_raw_parts_mut(CIBLE.load(Acquire), CIBLE_POINTS.load(Acquire)) })
}

/// Ce dessin va-t-il au panneau scelle, que le bureau ne lit pas ?
pub fn en_secret() -> bool { cible().is_some() }

fn a_part(dessine: impl FnOnce()) -> Option<Vec<u32>> {
    let (n, fil) = (width() * height(), moi());
    let mut v = Vec::new();
    if fil == 0 || n == 0 || v.try_reserve_exact(n).is_err() { return None; }
    v.resize(n, 0u32);
    CIBLE.store(v.as_mut_ptr(), Release);
    CIBLE_POINTS.store(n, Release);
    CIBLE_FIL.store(fil, Release);
    super::reset_clip();
    dessine();
    CIBLE_FIL.store(0, Release);
    Some(v)
}

// --- Poser, lever ----------------------------------------------------------------------

pub fn actif() -> bool { ACTIF.load(Acquire) }

/// Dessine le panneau et le montre. Sur le fil « desktop », pendant que le bureau attend.
pub fn pose(identite: u64, cadre: (usize, usize, usize, usize), rayon: usize, dessine: impl FnOnce()) {
    let image = a_part(dessine).and_then(|v| Image::prise(&v, width(), cadre, rayon));
    let Some(image) = image.filter(|_| super::memoire_a_part(true)) else {
        crate::serial_println!("BOUCHAUD_QUESTION_SCELLEE impossible");
        return leve();
    };
    if IDENTITE.swap(identite, AcqRel) != identite {
        MONTRE_MS.store(0, Release);
        DOUTEUSES.store(mouse::douteuses(), Release);
        crate::serial_println!("BOUCHAUD_QUESTION_SCELLEE pose={},{},{},{}", cadre.0, cadre.1, cadre.2, cadre.3);
    }
    let ancienne = COURANT.lock().replace(Arc::new(image));
    drop(ancienne);
    // Le premier panneau change le chemin vers l'ecran : tout repart d'une image entiere.
    if ACTIF.swap(true, AcqRel) { super::present_rect(cadre.0, cadre.1, cadre.2, cadre.3) } else { super::present() }
}

pub fn leve() {
    if !ACTIF.swap(false, AcqRel) { return; }
    IDENTITE.store(0, Release);
    let ancienne = COURANT.lock().take();
    drop(ancienne);
    super::memoire_a_part(false);
    super::present();
}

/// Panique : plus rien par-dessus son ecran. Aucun verrou.
pub fn urgence() {
    ACTIF.store(false, Release);
    CIBLE_FIL.store(0, Release);
}

// --- Montrer ---------------------------------------------------------------------------

/// Ce qui part a l'ecran, ligne par ligne. Tout chemin de copie passe par ici.
pub struct Sortie { image: Option<Arc<Image>>, curseur: (usize, usize), fleche: Option<Vec<u32>> }

impl Sortie {
    pub fn prise() -> Self {
        let image = if actif() { COURANT.lock().clone() } else { None };
        let fleche = (image.is_some() && CURSEUR_DESSINE.load(Acquire)).then(|| crate::drivers::virtio_gpu_curseur::image().to_vec());
        Self { image, curseur: mouse::pos(), fleche }
    }

    pub fn scellee(&self) -> bool { self.image.is_some() }

    /// `dessous` : l'image du bureau, entiere.
    #[inline]
    pub fn ligne(&self, y: usize, x0: usize, x1: usize, dessous: &[u32], mut ecrit: impl FnMut(usize, &[u32])) {
        let l = width();
        let rangee = &dessous[y * l..(y + 1) * l];
        let Some(image) = &self.image else { return ecrit(x0, &rangee[x0..x1]) };
        let c = self.fleche.as_deref().map(|image| Curseur { x: self.curseur.0, y: self.curseur.1, image });
        image.ligne(y, x0, x1, rangee, c.as_ref(), ecrit);
    }

    /// Ces points sont partis.
    pub fn partie(&self, x0: usize, y0: usize, x1: usize, y1: usize) {
        let Some(image) = &self.image else { return };
        if image.couverte((x0, y0, x1, y1)) { let _ = MONTRE_MS.compare_exchange(0, timer::monotonic_ms().max(1), AcqRel, Relaxed); }
        let (x, y) = self.curseur;
        if self.fleche.is_some() && (x0..x1).contains(&x) && (y0..y1).contains(&y) { note_curseur(x, y); }
    }

    /// L'image entiere, panneau compris : la loupe agrandit celle-la.
    pub fn entiere(&self) -> Option<Vec<u32>> {
        self.image.as_ref()?;
        let (l, h, dessous) = (width(), height(), tampon());
        let mut v = Vec::new();
        v.try_reserve_exact(l * h).ok()?;
        for y in 0..h { self.ligne(y, 0, l, dessous, |_, p| v.extend_from_slice(p)); }
        Some(v)
    }
}

fn note_curseur(x: usize, y: usize) { CURSEUR.store((x as u64) << 32 | y as u64, Release); }

/// Le bureau place le pointeur. Pendant une question, il est montre la ou il est.
pub fn place_le_curseur(x: usize, y: usize, montre: impl Fn(usize, usize) -> bool) -> bool {
    let (x, y) = if actif() { mouse::pos() } else { (x, y) };
    let materiel = montre(x, y);
    CURSEUR_DESSINE.store(!materiel, Release);
    if materiel { note_curseur(x, y); }
    materiel
}

pub fn curseur_montre() -> u64 { CURSEUR.load(Acquire) }

// --- Juger -----------------------------------------------------------------------------

/// Depuis quand cette question est a l'ecran.
pub fn montre(identite: u64) -> Option<u64> {
    let t = MONTRE_MS.load(Acquire);
    (actif() && identite != 0 && IDENTITE.load(Acquire) == identite && t != 0).then_some(t)
}

/// Points d'ecart entre le pointeur montre et le pointeur : le temps d'une image.
const ECART_MAX: i64 = 32;

/// Le pointeur que voyait la personne en appuyant etait-il la ou elle a appuye ?
pub fn fidele(a: &mouse::Appui) -> bool {
    let (x, y) = ((a.montre >> 32) as i64, a.montre as u32 as i64);
    (x - a.x as i64).abs() <= ECART_MAX && (y - a.y as i64).abs() <= ECART_MAX
}

/// Depuis que la question est la, aucune touche ni aucun geste n'est venu d'un service.
pub fn sans_doute() -> bool { mouse::douteuses() == DOUTEUSES.load(Acquire) }
