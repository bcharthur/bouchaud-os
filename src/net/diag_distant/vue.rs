//! BOUCHAUD_LAB_VUE_DIRECTE_V1 : le bureau en direct.
//!
//! A chaque presentation, le bureau marque les tuiles du rectangle affiche. Le
//! fil BRDP les copie ENTRE deux trames, les compare a ce que le client a deja
//! et n'encode que celles qui ont change, quand la connexion a de la place. Un
//! client lent recoit donc moins d'images, jamais des images en retard, et ne
//! coute rien a la boucle de rendu.
//!
//! Logique pure, sans horloge ni reseau : `tools/lab/test_lab_vue.rs`.

use alloc::vec::Vec;
use core::sync::atomic::{fence, AtomicBool, AtomicU64, AtomicUsize, Ordering::*};

pub const TUILE: usize = 64;
/// 4096 tuiles : jusqu'a 4096 x 4096 pixels.
const MOTS: usize = 64;

/// Nature d'un bloc envoye : octet, longueur u32 LE, charge.
pub const BLOC_DIMENSIONS: u8 = b'D';
pub const BLOC_TUILE: u8 = b'T';
pub const BLOC_FIN: u8 = b'F';
pub const BLOC_SERIE: u8 = b'S';
pub const BLOC_REPONSE: u8 = b'R';

/// Ce qu'il est advenu d'une tuile demandee.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Envoyee,
    /// Repeinte a l'identique : rien a envoyer.
    Identique,
    /// Le bureau dessinait : la tuile reste due.
    Occupee,
    /// Indice ou memoire : la tuile, si elle existe, reste due.
    Refusee,
}

/// Le bureau ne fait que lever des marques (`presente`) et compter ses trames
/// (`debut_trame`, `fin_trame`) : aucun pixel lu, aucune attente. Copie,
/// comparaison et encodage appartiennent au fil reseau.
pub struct Vue {
    active: AtomicBool,
    largeur: AtomicUsize,
    hauteur: AtomicUsize,
    /// Tuiles presentees depuis leur derniere lecture.
    sales: [AtomicU64; MOTS],
    /// Impair : une trame se dessine dans le tampon.
    trame: AtomicU64,
}

/// Cote fil reseau : ce que le client a deja recu.
pub struct Ombre {
    pixels: Vec<u32>,
    /// La tuile en cours, copiee du bureau : 16 Kio, trop pour la pile.
    copie: Vec<u32>,
    /// Lectures refusees de suite parce que le bureau dessinait.
    refus: u32,
}

impl Ombre {
    pub const fn neuve() -> Self { Self { pixels: Vec::new(), copie: Vec::new(), refus: 0 } }
}

/// Au-dela, un bureau qui dessine sans pause est lu quand meme : une tuile
/// peut-etre dechiree, corrigee a la presentation suivante, vaut mieux que rien.
const REFUS_MAX: u32 = 25;
/// Marque « jamais envoye » : un pixel n'a que 24 bits.
const INCONNU: u32 = u32::MAX;

impl Vue {
    pub const fn neuve() -> Self {
        Self {
            active: AtomicBool::new(false),
            largeur: AtomicUsize::new(0),
            hauteur: AtomicUsize::new(0),
            sales: [const { AtomicU64::new(0) }; MOTS],
            trame: AtomicU64::new(0),
        }
    }

    pub fn active(&self) -> bool { self.active.load(Acquire) }

    pub fn arrete(&self) { self.active.store(false, Release); }

    /// Commence (ou recommence) : toutes les tuiles sont a envoyer.
    pub fn commence(&self, ombre: &mut Ombre, l: usize, h: usize) -> bool {
        let Some(n) = l.div_ceil(TUILE).checked_mul(h.div_ceil(TUILE)) else { return false };
        if n == 0 || n > MOTS * 64 {
            return false;
        }
        ombre.pixels.clear();
        if ombre.pixels.try_reserve_exact(l * h).is_err()
            || ombre.copie.try_reserve_exact(TUILE * TUILE).is_err() {
            return false;
        }
        ombre.pixels.resize(l * h, INCONNU);
        ombre.copie.resize(TUILE * TUILE, 0);
        ombre.refus = 0;
        self.active.store(false, Release);
        self.largeur.store(l, Relaxed);
        self.hauteur.store(h, Relaxed);
        for (m, mot) in self.sales.iter().enumerate() {
            let reste = n.saturating_sub(m * 64).min(64);
            mot.store(if reste == 64 { u64::MAX } else { (1 << reste) - 1 }, Release);
        }
        self.active.store(true, Release);
        true
    }

    pub fn dimensions(&self) -> (usize, usize) {
        (self.largeur.load(Relaxed), self.hauteur.load(Relaxed))
    }

    /// Le bureau commence a dessiner dans le tampon.
    pub fn debut_trame(&self) {
        self.trame.fetch_or(1, Relaxed);
        // Le compteur impair se voit avant le premier pixel.
        fence(Release);
    }

    /// Le tampon redevient stable.
    pub fn fin_trame(&self) {
        let t = self.trame.load(Relaxed);
        self.trame.store((t | 1).wrapping_add(1), Release);
    }

    /// Le rectangle vient d'etre affiche.
    pub fn presente(&self, x: usize, y: usize, lr: usize, hr: usize) {
        if !self.active() {
            return;
        }
        let (l, h) = self.dimensions();
        let (x1, y1) = (x.saturating_add(lr).min(l), y.saturating_add(hr).min(h));
        if x >= x1 || y >= y1 {
            return;
        }
        let colonnes = l.div_ceil(TUILE);
        for ty in y / TUILE..=(y1 - 1) / TUILE {
            let (mut i, fin) = (ty * colonnes + x / TUILE, ty * colonnes + (x1 - 1) / TUILE);
            while i <= fin {
                let n = (64 - i % 64).min(fin + 1 - i);
                self.sales[i / 64].fetch_or((u64::MAX >> (64 - n)) << (i % 64), Release);
                i += n;
            }
        }
    }

    /// La prochaine tuile a envoyer a partir de `depuis` (tourniquet : une
    /// video en haut de l'ecran n'affame pas le bas).
    pub fn prochaine(&self, depuis: usize) -> Option<usize> {
        let (l, h) = self.dimensions();
        let n = l.div_ceil(TUILE) * h.div_ceil(TUILE);
        // Un chargement par mot, meme lorsque le bureau entier est immobile.
        for (mut i, fin) in [(depuis, n), (0, depuis.min(n))] {
            while i < fin {
                let base = i & !63;
                let bits = self.sales[i / 64].load(Acquire) & (u64::MAX << (i - base));
                if bits != 0 {
                    let tuile = base + bits.trailing_zeros() as usize;
                    if tuile < fin { return Some(tuile); }
                    break;
                }
                i = base + 64;
            }
        }
        None
    }

    /// Ajoute la tuile `i` a `sortie` si elle a change. `tampon` : l'ecran
    /// entier. La marque tombe AVANT la lecture : une presentation pendant la
    /// copie la repose, la tuile repartira.
    pub fn encode(&self, i: usize, tampon: &[u32], ombre: &mut Ombre, sortie: &mut Vec<u8>) -> Sort {
        let (l, h) = self.dimensions();
        let colonnes = l.div_ceil(TUILE);
        if i >= colonnes * h.div_ceil(TUILE) || tampon.len() < l * h || ombre.pixels.len() < l * h {
            return Sort::Refusee;
        }
        let trame = self.trame.load(Acquire);
        let force = ombre.refus >= REFUS_MAX;
        if trame & 1 != 0 && !force {
            ombre.refus += 1;
            return Sort::Occupee;
        }
        let (c, r) = (i % colonnes, i / colonnes);
        let (x0, y0) = (c * TUILE, r * TUILE);
        let (lt, ht) = (TUILE.min(l - x0), TUILE.min(h - y0));
        let bit = 1u64 << (i % 64);
        self.sales[i / 64].fetch_and(!bit, AcqRel);
        let copie = &mut ombre.copie;
        for y in 0..ht {
            let source = &tampon[(y0 + y) * l + x0..][..lt];
            for (d, s) in copie[y * TUILE..].iter_mut().zip(source) {
                // SAFETY : reference valide ; le bureau peut ecrire en meme
                // temps, d'ou la lecture volatile et le controle qui suit.
                *d = unsafe { core::ptr::read_volatile(s) } & 0x00ff_ffff;
            }
        }
        fence(Acquire);
        if self.trame.load(Relaxed) != trame && !force {
            self.sales[i / 64].fetch_or(bit, Release);
            ombre.refus += 1;
            return Sort::Occupee;
        }
        ombre.refus = 0;
        let mut change = false;
        for y in 0..ht {
            let ancienne = &mut ombre.pixels[(y0 + y) * l + x0..][..lt];
            let neuve = &copie[y * TUILE..][..lt];
            if ancienne != neuve {
                ancienne.copy_from_slice(neuve);
                change = true;
            }
        }
        if !change {
            return Sort::Identique;
        }
        let image = super::qoi::encode(lt, ht, |x, y| copie[y * TUILE + x]);
        // Une allocation peut aussi echouer apres l'encodage, dans bloc().
        if image.is_some_and(|q| bloc(sortie, BLOC_TUILE, &[&[c as u8, r as u8], &q])) {
            return Sort::Envoyee;
        }
        ombre.pixels[y0 * l + x0] = INCONNU;
        self.sales[i / 64].fetch_or(bit, Release);
        Sort::Refusee
    }
}

/// Ajoute un bloc entier, ou rien si la memoire manque.
pub fn bloc(sortie: &mut Vec<u8>, nature: u8, morceaux: &[&[u8]]) -> bool {
    let n: usize = morceaux.iter().map(|m| m.len()).sum();
    if sortie.try_reserve(n + 5).is_err() {
        return false;
    }
    sortie.push(nature);
    sortie.extend_from_slice(&(n as u32).to_le_bytes());
    morceaux.iter().for_each(|m| sortie.extend_from_slice(m));
    true
}
