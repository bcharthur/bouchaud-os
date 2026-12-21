//! BOUCHAUD_LAB_VUE_DIRECTE_V1 : le bureau en direct.
//!
//! A chaque presentation, le rectangle affiche est compare a une copie
//! d'ombre. Une tuile n'est marquee que si un de ses pixels a change ; le fil
//! BRDP l'encode et l'envoie quand la connexion a de la place. Un client lent
//! recoit donc moins d'images, jamais des images en retard.
//!
//! Logique pure, sans horloge ni reseau : `tools/lab/test_lab_vue.rs`.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering::*};

pub const TUILE: usize = 64;
/// 4096 tuiles : jusqu'a 4096 x 4096 pixels.
const MOTS: usize = 64;

/// Nature d'un bloc envoye : octet, longueur u32 LE, charge.
pub const BLOC_DIMENSIONS: u8 = b'D';
pub const BLOC_TUILE: u8 = b'T';
pub const BLOC_FIN: u8 = b'F';
pub const BLOC_SERIE: u8 = b'S';
pub const BLOC_REPONSE: u8 = b'R';

#[inline(always)]
fn paire(a:u32,b:u32)->u64 {
    ((a as u64) | ((b as u64)<<32)) & 0x00ff_ffff_00ff_ffff
}

// Les deux bords isolés doivent préserver le pixel voisin, y compris si
// une reconnexion initialise le même mot pendant cette présentation.
fn bord(mot:&AtomicU64,x:usize,pixel:u32)->bool{
    let shift = (x&1)*32;
    let masque = 0xffff_ffffu64<<shift;
    let bits = ((pixel & 0x00ff_ffff) as u64)<<shift;
    mot.fetch_update(Relaxed, Relaxed, |v| ((v&masque)!=bits).then_some((v & !masque) | bits)).is_ok()
}

pub struct Vue {
    active: AtomicBool,
    pixels: AtomicPtr<AtomicU64>,
    largeur: AtomicUsize,
    hauteur: AtomicUsize,
    sales: [AtomicU64; MOTS],
}

impl Vue {
    pub const fn neuve() -> Self {
        Self {
            active: AtomicBool::new(false),
            pixels: AtomicPtr::new(core::ptr::null_mut()),
            largeur: AtomicUsize::new(0),
            hauteur: AtomicUsize::new(0),
            sales: [const { AtomicU64::new(0) }; MOTS],
        }
    }

    pub fn active(&self) -> bool { self.active.load(Acquire) }

    pub fn arrete(&self) { self.active.store(false, Release); }

    /// Commence (ou recommence) : toutes les tuiles sont a envoyer. L'ombre
    /// est allouee une fois et jamais rendue : `presente` peut la tenir.
    pub fn commence(&self, l: usize, h: usize, pixel: impl Fn(usize, usize) -> u32) -> bool {
        let Some(n) = l.div_ceil(TUILE).checked_mul(h.div_ceil(TUILE)) else { return false };
        if n == 0 || n > MOTS * 64 {
            return false;
        }
        if self.pixels.load(Acquire).is_null() {
            let mut v: Vec<AtomicU64> = Vec::new();
            let paires = l.div_ceil(2)*h;
            if v.try_reserve_exact(paires).is_err() {
                return false;
            }
            v.resize_with(paires, || AtomicU64::new(0));
            self.largeur.store(l, Relaxed);
            self.hauteur.store(h, Relaxed);
            self.pixels.store(v.leak().as_mut_ptr(), Release);
        } else if (self.largeur.load(Relaxed), self.hauteur.load(Relaxed)) != (l, h) {
            return false;
        }
        self.active.store(true, Release);
        let Some(ombre) = self.ombre() else { return false };
        // Une paire ne chevauche jamais deux lignes, même à largeur impaire.
        for (y,ligne) in ombre.chunks(l.div_ceil(2)).enumerate() {
            for (i,p) in ligne.iter().enumerate() {
                let x = 2*i;
                let b = if x+1<l { pixel(x+1,y) } else { 0 };
                p.store(paire(pixel(x,y),b), Relaxed);
            }
        }
        for i in 0..n {
            self.sales[i / 64].fetch_or(1 << (i % 64), Release);
        }
        true
    }

    pub fn dimensions(&self) -> (usize, usize) {
        (self.largeur.load(Relaxed), self.hauteur.load(Relaxed))
    }

    fn ombre(&self) -> Option<&'static [AtomicU64]> {
        let p = self.pixels.load(Acquire);
        if p.is_null() {
            return None;
        }
        // SAFETY: publie une seule fois apres initialisation, jamais libere.
        Some(unsafe { core::slice::from_raw_parts(p, self.largeur.load(Relaxed).div_ceil(2) * self.hauteur.load(Relaxed)) })
    }

    /// Le rectangle vient d'etre affiche. `tampon` : l'ecran entier, `l` de large.
    pub fn presente(&self, tampon: &[u32], x: usize, y: usize, lr: usize, hr: usize) {
        if !self.active() {
            return;
        }
        let (Some(ombre), (l, h)) = (self.ombre(), self.dimensions()) else { return };
        if tampon.len() < l * h {
            return;
        }
        let (x1, y1) = (x.saturating_add(lr).min(l), y.saturating_add(hr).min(h));
        let colonnes = l.div_ceil(TUILE);
        // Publier une seule fois après la dernière ligne modifiée d’une
        // tuile. Le lecteur ne prend plus 64 notifications pour la même zone.
        if x >= x1 || y >= y1 { return; }
        for ty in y/TUILE..=(y1-1)/TUILE {
            for tx in x/TUILE..=(x1-1)/TUILE {
                let debut = x.max(tx*TUILE);
                let fin = x1.min((tx+1)*TUILE);
                let mut change = false;
                for ligne in y.max(ty*TUILE)..y1.min((ty+1)*TUILE) {
                    let base=ligne*l.div_ceil(2);
                    let src=&tampon[ligne*l..(ligne+1)*l];
                    let mut x=debut;
                    if x&1!=0 {
                        change |= bord(&ombre[base+x/2],x,src[x]);
                        x+=1;
                    }
                    let fin_paire=fin.max(x)&!1;
                    let dest=&ombre[base+x/2..base+fin_paire/2];
                    for (o,t) in dest.iter().zip(src[x..fin_paire].chunks_exact(2)) {
                        let p = paire(t[0],t[1]);
                        if o.load(Relaxed)!=p {
                            o.store(p,Relaxed);
                            change=true;
                        }
                    }
                    if fin_paire<fin {
                        change |= bord(&ombre[base+fin_paire/2],fin_paire,src[fin_paire]);
                    }
                }
                if change {
                    let i = ty*colonnes+tx;
                    self.sales[i/64].fetch_or(1 << (i%64), Release);
                }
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

    /// Ajoute la tuile `i` a `sortie`. La marque tombe AVANT la lecture : un
    /// pixel ecrit pendant l'encodage la repose, la tuile repartira.
    pub fn encode(&self, i: usize, sortie: &mut Vec<u8>) -> bool {
        let (l, h) = self.dimensions();
        if i >= l.div_ceil(TUILE) * h.div_ceil(TUILE) { return false; }
        let Some(ombre) = self.ombre() else { return false };
        self.sales[i / 64].fetch_and(!(1 << (i % 64)), AcqRel);
        let colonnes = l.div_ceil(TUILE);
        let (c, r) = (i % colonnes, i / colonnes);
        let (x0, y0) = (c * TUILE, r * TUILE);
        let image = super::qoi::encode(TUILE.min(l - x0), TUILE.min(h - y0), |x, y| {
            let mot = ombre[(y0+y)*l.div_ceil(2)+(x0+x)/2].load(Relaxed);
            (mot >> (32*((x0+x)&1))) as u32
        });
        let envoye = image.is_some_and(|q| bloc(sortie, BLOC_TUILE, &[&[c as u8, r as u8], &q]));
        // Une allocation peut aussi echouer apres l'encodage, dans bloc().
        if !envoye {
            self.sales[i / 64].fetch_or(1 << (i % 64), Release);
        }
        envoye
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
