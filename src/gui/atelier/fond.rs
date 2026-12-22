//! Fond d'ecran (BOUCHAUD_VISUELS_FOND_V1).
//!
//! « Soie » : une image 1920x1080 originale (`tools/assets/fond-soie.py`),
//! decodee une fois puis recadree « cover » a l'ecran. Si le decodage echoue,
//! le fond calcule (`ondes`) prend le relais.
//!
//! Une trame ne fait que recopier les lignes de sa decoupe.

extern crate alloc;

use alloc::vec::Vec;
use crate::gui::framebuffer as fb;
use super::fond_anime::{self, Champ, Canaux, Pixel};
use super::theme::Apparence;
use crate::gui::windowing::Rect;

const SOIE: &[u8] = include_bytes!("../../assets/atelier/fond/soie-1920x1080.png");

/// (largeur, hauteur, apparence, pixels) du fond pret a l'ecran.
enum Pixels { Compact(Vec<u32>), Separe(Vec<Canaux>) }
static mut CACHE: Option<(usize, usize, Apparence, Pixels)> = None;

/// BOUCHAUD_FOND_VERRE_V1 : le meme fond, floute une fois pour toutes, sous le
/// verre des widgets. Le deformer avec le champ du moment rend l'image que
/// donnait le flou du fond deforme (`tools/gui/test_fond_anime.rs`), sans
/// relire, reduire, flouter et agrandir a chaque trame.
static mut VERRE: Option<Vec<u32>> = None;

/// Le champ de vagues ; absent, le fond est l'image telle quelle.
static mut CHAMP: Option<Champ> = None;

/// Le fond vit-il sur cette machine ? `BO_ATELIER_FOND_ANIME=0|1` tranche.
/// Sinon : oui sur du materiel reel, non sous hyperviseur, ou chaque trame
/// pleine est copiee par un processeur emule.
pub fn anime_voulu() -> bool {
    match crate::shell::exported().iter().find_map(|e| e.strip_prefix("BO_ATELIER_FOND_ANIME=")) {
        Some(v) => v == "1",
        // CPUID.1:ECX[31] : un hyperviseur est present.
        None => core::arch::x86_64::__cpuid(1).ecx >> 31 == 0,
    }
}

/// AVX2 annonce par le processeur ET registres YMM sauves par le noyau a
/// chaque changement de fil, fils noyau compris (`etat_vectoriel`).
/// `BO_ATELIER_FOND_AVX2=0` force le chemin scalaire, pour comparer.
fn avx2() -> bool {
    crate::arch::x86_64::usermode::avx_actif()
        && core::arch::x86_64::__cpuid_count(7, 0).ebx >> 5 & 1 == 1
        && !crate::shell::exported().iter().any(|e| e == "BO_ATELIER_FOND_AVX2=0")
}

/// Avance le champ si sa trame est due ; vrai s'il faut repeindre le fond.
pub fn anime(maintenant_ns: u64, souris: (usize, usize), cout_ns: u64, grille: Option<u64>) -> bool {
    let (l, h) = (fb::width(), fb::height());
    // SAFETY : fil unique du gestionnaire de fenetres, comme `CACHE`.
    let champ = unsafe { &mut *core::ptr::addr_of_mut!(CHAMP) };
    if !matches!(champ, Some(c) if c.est_pour(l, h)) {
        let mut c = Champ::neuf(l, h);
        c.avx2 = avx2();
        crate::serial_println!("BOUCHAUD_FOND_CHEMIN avx2={}", c.avx2 as u8);
        *champ = Some(c);
    }
    champ.as_mut().is_some_and(|c| c.avance_sur_grille(maintenant_ns, souris, cout_ns, grille))
}

pub fn prochaine_anime_ns() -> u64 {
    // SAFETY : voir `anime`.
    unsafe { (*core::ptr::addr_of!(CHAMP)).as_ref().map_or(0, |c| c.prochaine_ns()) }
}

/// Le fond pret a peindre, prepare au besoin.
fn pret() -> Option<&'static Pixels> {
    let (largeur, hauteur) = (fb::width(), fb::height());
    if largeur == 0 || hauteur == 0 {
        return None;
    }
    let apparence = super::reglages::apparence();
    // SAFETY : fil unique du gestionnaire de fenetres, comme `icones::CACHE`.
    unsafe {
        let cache = &mut *core::ptr::addr_of_mut!(CACHE);
        let perime = !matches!(cache, Some((l, h, a, _))
            if *l == largeur && *h == hauteur && *a == apparence);
        if perime {
            // L'ancien d'abord : deux fonds 2560x1600 pesent 32 Mio.
            *cache = None;
            *core::ptr::addr_of_mut!(VERRE) = None;
            let mut pixels = prepare(largeur, hauteur, apparence);
            fond_anime::prepare(&mut pixels);
            let mut verre = Vec::new();
            if verre.try_reserve_exact(pixels.len()).is_ok() {
                verre.extend_from_slice(&pixels);
                super::flou::floute_reduit(&mut verre, largeur, hauteur, 4, 4);
                *core::ptr::addr_of_mut!(VERRE) = Some(verre);
            }
            // 8 octets par pixel pour le fond anime sans AVX2, jusqu'au Full HD.
            // Le cache compact reste utilisable si la reservation echoue.
            let mut canaux = Vec::new();
            let pixels = if pixels.len() <= 1920 * 1080 && anime_voulu() && !avx2()
                && canaux.try_reserve_exact(pixels.len()).is_ok() {
                canaux.extend(pixels.into_iter().map(Canaux::de));
                Pixels::Separe(canaux)
            } else {
                Pixels::Compact(pixels)
            };
            *cache = Some((largeur, hauteur, apparence, pixels));
        }
        cache.as_ref().map(|(_, _, _, p)| p)
    }
}

/// Lignes peintes d'un tenant par un coeur.
const LOT: usize = 32;

/// `peint(y)` pour chaque ligne, reparti entre les coeurs quand la surface le
/// merite : en dessous, reveiller les aides coute plus que le travail.
fn par_lignes(de: usize, a: usize, largeur: usize, peint: impl Fn(usize) + Sync) {
    if a <= de {
        return;
    }
    let lot = |k: usize| (de + k * LOT..(de + (k + 1) * LOT).min(a)).for_each(&peint);
    let lots = (a - de).div_ceil(LOT);
    if (a - de) * largeur < 100_000 {
        (0..lots).for_each(lot);
    } else {
        crate::gui::equipe::par_lots(lots, lot);
    }
}

/// Le champ de vagues de la trame, s'il est a la taille de l'ecran.
fn champ() -> Option<&'static Champ> {
    // SAFETY : voir `anime` ; les aides de `par_lignes` ne font que lire.
    unsafe { (*core::ptr::addr_of!(CHAMP)).as_ref().filter(|c| c.est_pour(fb::width(), fb::height())) }
}

/// Peint le fond sous la decoupe courante.
pub fn dessine() {
    let Some(pixels) = pret() else { return };
    let largeur = fb::width();
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let (cx1, cy1) = (cx1.min(largeur), cy1.min(fb::height()));
    if cx1 <= cx0 || cy1 <= cy0 {
        return;
    }
    let champ = champ();
    par_lignes(cy0, cy1, cx1 - cx0, |y| {
        let destination = fb::ligne_mut(cx0, y, cx1 - cx0);
        let debut = y * largeur + cx0;
        let fin = debut + destination.len();
        match (champ, pixels) {
            (Some(c), Pixels::Compact(p)) => c.ligne(p, cx0, y, destination),
            (Some(c), Pixels::Separe(p)) => c.ligne(p, cx0, y, destination),
            (None, Pixels::Compact(p)) => destination.copy_from_slice(&p[debut..fin]),
            (None, Pixels::Separe(p)) => Canaux::copie(&p[debut..fin], destination),
        }
    });
    fb::note_pixels_dessines(((cx1 - cx0) * (cy1 - cy0)) as u64);
}

/// Le verre des widgets : le fond floute sous chaque carte arrondie, puis
/// `dessus(y)`. Rend `false` si le fond floute manque : a l'appelant de flouter.
///
/// Seulement pour ce qui repose directement sur le fond d'ecran.
pub fn dessine_verre(cartes: &[Rect], rayon: i32, dessus: impl Fn(usize) + Sync) -> bool {
    if pret().is_none() {
        return false;
    }
    // SAFETY : comme `CACHE`, que `pret` vient de remplir avec lui.
    let Some(verre) = (unsafe { (*core::ptr::addr_of!(VERRE)).as_ref() }) else { return false };
    let largeur = fb::width();
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let haut = cartes.iter().map(|c| c.y).min().unwrap_or(0).max(cy0 as i32) as usize;
    let bas = cartes.iter().map(|c| c.bottom()).max().unwrap_or(0).clamp(0, cy1.min(fb::height()) as i32) as usize;
    let champ = champ();
    par_lignes(haut, bas, largeur.min(cx1).saturating_sub(cx0), |y| {
        for c in cartes {
            let dans = y as i32 - c.y;
            if dans < 0 || dans >= c.height as i32 {
                continue;
            }
            let retrait = super::flou::retrait_coin(rayon, dans.min(c.height as i32 - 1 - dans));
            let gauche = (c.x + retrait).max(cx0 as i32) as usize;
            let droite = (c.right() - retrait).clamp(0, cx1.min(largeur) as i32) as usize;
            if droite <= gauche {
                continue;
            }
            let destination = fb::ligne_mut(gauche, y, droite - gauche);
            match champ {
                Some(c) => c.ligne(verre, gauche, y, destination),
                None => destination.copy_from_slice(&verre[y * largeur + gauche..y * largeur + droite]),
            }
        }
        dessus(y);
    });
    true
}

/// Le fond floute et assombri, calcule a la premiere ouverture du lanceur.
static mut FLOUTE: Option<(usize, usize, Vec<u32>)> = None;

/// Peint le fond floute sur les lignes `de..a` (sous la decoupe courante).
pub fn dessine_floute(de: usize, a: usize) {
    let (largeur, hauteur) = (fb::width(), fb::height());
    // SAFETY : fil unique du gestionnaire de fenetres, comme `CACHE`.
    let pixels = unsafe {
        let cache = &mut *core::ptr::addr_of_mut!(FLOUTE);
        if !matches!(cache, Some((l, h, _)) if *l == largeur && *h == hauteur) {
            let net = prepare(largeur, hauteur, super::reglages::apparence());
            *cache = Some((largeur, hauteur, floute(&net, largeur, hauteur)));
        }
        match cache {
            Some((_, _, p)) => &*p,
            None => return,
        }
    };
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let cx1 = cx1.min(largeur);
    if cx1 <= cx0 {
        return;
    }
    for y in cy0.max(de)..cy1.min(hauteur).min(a) {
        let destination = fb::ligne_mut(cx0, y, cx1 - cx0);
        let n = destination.len();
        let debut = y * largeur + cx0;
        destination.copy_from_slice(&pixels[debut..debut + n]);
        fb::note_pixels_dessines(n as u64);
    }
}

/// Reduction au 1/16, trois passes de moyenne 3x3, agrandissement bilineaire,
/// puis 55 % de la luminosite.
fn floute(net: &[u32], largeur: usize, hauteur: usize) -> Vec<u32> {
    let (l, h) = ((largeur / 16).max(1), (hauteur / 16).max(1));
    let mut petit: Vec<u32> = (0..l * h)
        .map(|i| net[(i / l) * hauteur / h * largeur + (i % l) * largeur / l])
        .collect();
    for _ in 0..3 {
        let source = petit.clone();
        for y in 0..h {
            for x in 0..l {
                let mut somme = [0u32; 3];
                for dy in 0..3 {
                    for dx in 0..3 {
                        let p = source[(y + dy).saturating_sub(1).min(h - 1) * l
                            + (x + dx).saturating_sub(1).min(l - 1)];
                        somme[0] += (p >> 16) & 0xff;
                        somme[1] += (p >> 8) & 0xff;
                        somme[2] += p & 0xff;
                    }
                }
                petit[y * l + x] = (somme[0] / 9) << 16 | (somme[1] / 9) << 8 | somme[2] / 9;
            }
        }
    }
    let mut grand = super::echelle::couvre(&petit, l, h, largeur, hauteur);
    for p in grand.iter_mut() {
        *p = super::echelle::mix(0, *p, 141);
    }
    grand
}

fn prepare(largeur: usize, hauteur: usize, apparence: Apparence) -> Vec<u32> {
    let debut = crate::kernel::timer::monotonic_ms();
    let (pixels, source, nom) = match crate::gui::png::decode(SOIE) {
        Some(image) => {
            let pixels = if image.largeur == largeur && image.hauteur == hauteur {
                image.pixels.iter().map(|p| p & 0x00ff_ffff).collect()
            } else {
                super::echelle::couvre(&image.pixels, image.largeur, image.hauteur, largeur, hauteur)
            };
            (pixels, "image", "soie")
        }
        None => {
            let (pixels, nom) = super::ondes::genere(largeur, hauteur, apparence);
            (pixels, "procedural", nom)
        }
    };
    crate::serial_println!(
        "BOUCHAUD_ATELIER_FOND source={} variante={} ecran={}x{} ms={} ram_kio={}",
        source, nom, largeur, hauteur,
        crate::kernel::timer::monotonic_ms().saturating_sub(debut),
        pixels.len() * 4 / 1024);
    pixels
}
