//! Matieres Atelier : verre, ombre douce, fenetre (BOUCHAUD_ATELIER_MATIERE_V1).
//!
//! # Pourquoi des peintres a part
//!
//! `graphics::paint_window_shape_spans` peint ses huit anneaux d'ombre en gris
//! OPAQUES, calibres pour le fond nocturne d'avant : sur un fond clair ils
//! dessinent un cadre sale. Ici l'ombre est une teinte melangee a opacite
//! decroissante -- elle assombrit ce qui est dessous au lieu de le remplacer.
//!
//! Les bornes sont les MEMES : `etendue` <= `SHADOW_EXTENT` (8), donc tout ce
//! qui est peint reste dans `painted_bounds`, que le plan de scene et les
//! degats annoncent deja. Rien de nouveau a invalider.
//!
//! # Cout
//!
//! Par segments, comme le reste du rendu : un anneau est O(hauteur) segments,
//! le melange est fait par segment (`blend_rect_rgb`). L'interieur d'une
//! fenetre opaque passe par `fill_rect_rgb`.

use alloc::vec::Vec;
use crate::gui::framebuffer as fb;
use crate::gui::windowing::Rect;

fn decoupe() -> Rect {
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    Rect::new(cx0 as i32, cy0 as i32, cx1.saturating_sub(cx0) as u32,
        cy1.saturating_sub(cy0) as u32)
}

/// Ombre douce autour de `cadre` : `etendue` anneaux, du plus dense (au
/// contact) au plus leger. Decroissance quadratique : l'oeil lit une ombre
/// lineaire comme un trait.
pub fn ombre_douce(cadre: Rect, rayon: u32, etendue: u32, opacite_max: u8) {
    let teinte = super::reglages::palette().ombre;
    let clip = decoupe();
    let opacite = |e: u32| -> u8 {
        let reste = etendue + 1 - e;
        ((opacite_max as u32 * reste * reste) / ((etendue + 1) * (etendue + 1))) as u8
    };
    // BOUCHAUD_GFX_OMBRE_PAR_LIGNE_V1
    //
    // Entre les arcs du haut et du bas, chaque anneau ne pose qu'un pixel a
    // gauche (`cadre.x - e`) et un a droite (`cadre.right() + e - 1`) : les
    // huit anneaux y forment deux rampes de huit pixels contigus. On les pose
    // d'un appel par cote et par ligne au lieu de seize segments d'un pixel :
    // l'ombre d'une fenetre deplacee passe de ~2 ms a ~1 ms par trame sous QEMU
    // TCG. Les anneaux sont disjoints, donc l'ordre des melanges ne change
    // rien : memes pixels, memes opacites.
    //
    // La bande vaut pour TOUS les anneaux a la fois tant que le rayon n'est pas
    // borne par la taille de la forme (`2 * rayon <= min(l, h)`) ; sinon, et
    // pour les lignes des arcs, les anneaux gardent leur chemin.
    const RAMPE_MAX: usize = 32;
    let bande = (etendue as usize <= RAMPE_MAX
        && 2 * rayon <= cadre.width.min(cadre.height))
        .then(|| (cadre.y + rayon as i32, cadre.bottom() - rayon as i32))
        .filter(|(debut, fin)| fin > debut);
    let Some((bande_debut, bande_fin)) = bande else {
        anneaux(cadre, rayon, etendue, &opacite, clip, teinte);
        return;
    };
    let lignes = |y0: i32, y1: i32| {
        let y0 = y0.max(clip.y);
        let y1 = y1.min(clip.bottom());
        (y1 > y0).then(|| Rect::new(clip.x, y0, clip.width, (y1 - y0) as u32))
    };
    if let Some(haut) = lignes(i32::MIN / 2, bande_debut) {
        anneaux(cadre, rayon, etendue, &opacite, haut, teinte);
    }
    if let Some(bas) = lignes(bande_fin, i32::MAX / 2) {
        anneaux(cadre, rayon, etendue, &opacite, bas, teinte);
    }
    let n = etendue as usize;
    let mut gauche = [0u8; RAMPE_MAX];
    let mut droite = [0u8; RAMPE_MAX];
    for e in 1..=etendue {
        gauche[n - e as usize] = opacite(e); // x = cadre.x - e
        droite[e as usize - 1] = opacite(e); // x = cadre.right() + e - 1
    }
    // Une rampe qui commence hors de l'ecran a gauche perd ses premiers pixels.
    let x_gauche = cadre.x - etendue as i32;
    let saut = (-x_gauche).max(0) as usize;
    let x_droite = cadre.right();
    for y in bande_debut.max(clip.y)..bande_fin.min(clip.bottom()) {
        if saut < n {
            fb::melange_rampe((x_gauche + saut as i32) as usize, y as usize, teinte,
                &gauche[saut..n]);
        }
        if x_droite >= 0 {
            fb::melange_rampe(x_droite as usize, y as usize, teinte, &droite[..n]);
        }
    }
}

/// Les anneaux de l'ombre, un par un, bornes a `clip`.
fn anneaux(cadre: Rect, rayon: u32, etendue: u32, opacite: &impl Fn(u32) -> u8, clip: Rect,
    teinte: u32) {
    for e in 1..=etendue {
        let a = opacite(e);
        if a == 0 {
            continue;
        }
        let anneau = cadre.outset(e);
        crate::gui::graphics::spans_stroke_rounded_rect(anneau, rayon + e, 1, clip,
            |x, y, largeur| {
                fb::blend_rect_rgb(x.max(0) as usize, y.max(0) as usize, largeur as usize,
                    teinte, a)
            });
    }
}

/// Remplissage arrondi anticrenele d'une couleur a opacite donnee.
pub fn pave(cadre: Rect, rayon: u32, couleur: u32, opacite: u8) {
    let clip = decoupe();
    crate::gui::graphics::spans_rounded_rect_aa(cadre, rayon, clip,
        |x, y, largeur, couverture| {
            let a = (couverture as u32 * opacite as u32 + 127) / 255;
            fb::blend_rect_rgb(x.max(0) as usize, y.max(0) as usize, largeur as usize,
                couleur, a as u8)
        });
}

/// Contour arrondi anticrenele de 1 px a opacite donnee.
pub fn filet(cadre: Rect, rayon: u32, couleur: u32, opacite: u8) {
    let clip = decoupe();
    crate::gui::graphics::spans_stroke_rounded_rect_aa(cadre, rayon, 1, clip,
        |x, y, largeur, couverture| {
            let a = (couverture as u32 * opacite as u32 + 127) / 255;
            fb::blend_rect_rgb(x.max(0) as usize, y.max(0) as usize, largeur as usize,
                couleur, a as u8)
        });
}

// BOUCHAUD_ATELIER2_FLOU_V1
//
// FLOU D'ARRIERE-PLAN. Le verre ne se contente plus de teinter ce qui est
// dessous : il le FLOUTE. Le compositeur repeint les calques inferieurs dans
// la decoupe courante, puis le verre lit ces pixels dans le tampon arriere.
// Pour que le resultat ne depende pas du decoupage, le gestionnaire de
// fenetres etend tout degat qui touche une plaque de verre a la plaque entiere
// (`Degats::etend_aux`) : la lecture reste ainsi dans la decoupe, et le flou ne
// se melange jamais a la trame precedente.
//
// Deux passes de flou de boite par axe (somme glissante, O(1) par pixel et
// par passe), sur trois canaux empaquetes. Tampon de travail reutilise.

static TAMPON_FLOU: crate::kernel::sync::SpinLock<Vec<u32>> = crate::kernel::sync::SpinLock::new(Vec::new());
/// Cache du flou (BOUCHAUD_ATELIER2_FLOU_CACHE_V1) : arriere-plan inchange => pas de recalcul.
static CACHE_FLOU: crate::kernel::sync::SpinLock<super::flou::CacheFlou> = crate::kernel::sync::SpinLock::new(super::flou::CacheFlou::neuf());

/// (succes, echecs) du cache du flou, pour la mesure.
pub fn stats_cache_flou() -> (u64, u64) {
    let c = CACHE_FLOU.lock();
    (c.succes, c.echecs)
}

/// Floute l'arriere-plan de `cadre` (forme arrondie de rayon `rayon`), dans la
/// decoupe courante, avec un flou de `flou` pixels.
pub fn flou_arriere(cadre: Rect, rayon: u32, flou: usize) {
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let x0 = (cadre.x.max(0) as usize).max(cx0);
    let y0 = (cadre.y.max(0) as usize).max(cy0);
    let x1 = ((cadre.x as i64 + cadre.width as i64).max(0) as usize).min(cx1);
    let y1 = ((cadre.y as i64 + cadre.height as i64).max(0) as usize).min(cy1);
    if x1 <= x0 || y1 <= y0 { return; }
    let (l, h) = (x1 - x0, y1 - y0);
    let mut tampon = TAMPON_FLOU.lock();
    // Chaque ligne est écrasée ci-dessous. Ne pas remettre le tampon à zéro.
    tampon.resize(l * h, 0);
    for y in 0..h {
        let ligne = fb::ligne_mut(x0, y0 + y, l);
        if ligne.len() < l { return; }
        tampon[y * l..(y + 1) * l].copy_from_slice(&ligne[..l]);
    }
    {
        let mut cache = CACHE_FLOU.lock();
        cache.vivacite = if sombre() { 141 } else { 90 };
        cache.floute((x0, y0, l, h), &mut tampon, 4, (flou / 3).max(1));
    }
    let (bx0, by0) = (cadre.x as i64, cadre.y as i64);
    let (bw, bh) = (cadre.width as i32, cadre.height as i32);
    let r = (rayon as i32).min(bw / 2).min(bh / 2);
    for y in 0..h {
        let dy = (y0 + y) as i64 - by0;
        let ligne_haut = dy as i32;
        let ligne_bas = bh - 1 - dy as i32;
        let retrait = super::flou::retrait_coin(r, ligne_haut.min(ligne_bas)) as i64;
        let gauche = (bx0 + retrait).max(x0 as i64) as usize;
        let droite = ((bx0 + bw as i64 - retrait).min(x1 as i64)).max(0) as usize;
        if droite <= gauche { continue; }
        let ligne = fb::ligne_mut(gauche, y0 + y, droite - gauche);
        let n = ligne.len();
        ligne.copy_from_slice(&tampon[y * l + (gauche - x0)..y * l + (gauche - x0) + n]);
    }
    fb::note_pixels_dessines((l * h) as u64);
}

/// Un disque aux bords lisses : centre et rayon en seiziemes de pixel, 256
/// echantillons par pixel. Un pave arrondi de cette taille parait carre.
pub fn rond(cx: i32, cy: i32, r: i32, couleur: u32, opacite: u32) {
    for y in (cy - r) >> 4..=(cy + r) >> 4 {
        for x in (cx - r) >> 4..=(cx + r) >> 4 {
            let dedans = (0..256).filter(|i| {
                let (dx, dy) = (2 * (x * 16 + i % 16 - cx) + 1, 2 * (y * 16 + i / 16 - cy) + 1);
                dx * dx + dy * dy <= 4 * r * r
            }).count() as u32;
            if dedans != 0 && x >= 0 && y >= 0 {
                fb::blend_rect_rgb(x as usize, y as usize, 1, couleur, (opacite * dedans / 256) as u8);
            }
        }
    }
}

/// Rayon d'un ilot ou d'un panneau, a la rondeur choisie.
pub fn rayon_verre(rayon: u32) -> u32 { super::reglages::choix().rayon(rayon) }

/// Panneau de verre flottant : ombre, verre, lisere, aux couleurs de
/// l'apparence courante.
pub fn plaque_verre(cadre: Rect, rayon: u32, opacite: u8) {
    ombre_verre(cadre, rayon, i32::MIN);
    verre(cadre, rayon, opacite, 7);
}

/// Un ilot, sans son ombre : la rangee peint les siennes d'abord, sinon chacune
/// salirait l'ilot voisin.
pub fn plaque_dock(cadre: Rect, rayon: u32) {
    verre(cadre, rayon, super::reglages::palette().verre_dock, 12);
}

fn sombre() -> bool { super::reglages::apparence() == super::theme::Apparence::Sombre }

fn verre(cadre: Rect, rayon: u32, opacite: u8, flou: usize) {
    let p = super::reglages::palette();
    let c = super::reglages::choix();
    let rayon = c.rayon(rayon);
    flou_arriere(cadre, rayon, match c.flou { 0 => flou / 2, 2 => flou * 2, _ => flou });
    // Un peu plus de corps en bas : la lumiere vient du haut.
    let bas = if sombre() { 20 } else { 15 };
    let h = cadre.height.max(1) as i32;
    crate::gui::graphics::spans_rounded_rect_aa(cadre, rayon, decoupe(), |x, y, largeur, couverture| {
        let t = (y - cadre.y).clamp(0, h);
        let corps = (opacite as i32 + bas * t / h).min(247) as u32;
        fb::blend_rect_rgb(x.max(0) as usize, y.max(0) as usize, largeur as usize,
            super::echelle::mix(p.verre, p.verre_bas, (t * 256 / h) as u32),
            ((couverture as u32 * corps + 127) / 255) as u8)
    });
    lisere(cadre, rayon, c.contour);
}

// BOUCHAUD_ILOTS_V1 : l'ombre et le lisere du verre viennent de Smooth
// (`crates/compose/src/glass.rs`, `crates/shapes/src/color.rs`).

type Coins = Vec<((u32, u32), super::ombre::Coin)>;
static COINS: crate::kernel::sync::SpinLock<Coins> = crate::kernel::sync::SpinLock::new(Vec::new());

/// L'ombre de la plaque `cadre`, autour d'elle seulement et a droite de
/// `depuis` : elle ne tombe pas sur l'ilot d'a cote.
pub fn ombre_verre(cadre: Rect, rayon: u32, depuis: i32) {
    use super::ombre::{Coin, DEBORD, DEBORD_HAUT, PEINTE, RAYON_MAX};
    let c = super::reglages::choix();
    // Sur un fond clair, la meme ombre parait deux fois plus lourde.
    let force = c.ombres as u32 * if sombre() { 100 } else { 55 } / 100;
    if force == 0 || cadre.width < 2 || cadre.height < 2 { return; }
    let rayon = c.rayon(rayon).min(cadre.width / 2).min(cadre.height / 2).clamp(1, RAYON_MAX as u32);
    let mut coins = COINS.lock();
    if !coins.iter().any(|(k, _)| *k == (rayon, force)) {
        if coins.len() >= 12 { coins.remove(0); }
        coins.push(((rayon, force), Coin::neuf(rayon as i32, force)));
    }
    let Some((_, coin)) = coins.iter().find(|(k, _)| *k == (rayon, force)) else { return };
    let teinte = super::reglages::palette().ombre;
    let clip = decoupe();
    let (milieu, droite) = (cadre.x + rayon as i32, cadre.right() - rayon as i32);
    let depuis = depuis.max(clip.x).max(0);
    let pose = |x: i32, y: i32, rampe: &[u8]| {
        let saut = (depuis - x).max(0);
        if (saut as usize) < rampe.len() {
            fb::melange_rampe((x + saut) as usize, y as usize, teinte, &rampe[saut as usize..]);
        }
    };
    let mut miroir = [0u8; (PEINTE + RAYON_MAX) as usize];
    for y in (cadre.y - DEBORD_HAUT).max(clip.y).max(0)..(cadre.bottom() + DEBORD).min(clip.bottom()) {
        let ligne = coin.ligne(y - cadre.y, cadre.height as i32);
        let Some(&plein) = ligne.last() else { continue };
        for (m, a) in miroir.iter_mut().zip(ligne.iter().rev()) { *m = *a; }
        pose(cadre.x - PEINTE, y, ligne);
        let x = milieu.max(depuis);
        if plein != 0 && droite > x {
            fb::blend_rect_rgb(x as usize, y as usize, (droite - x) as usize, teinte, plein);
        }
        pose(droite, y, &miroir[..ligne.len()]);
    }
}

/// Un segment du lisere : place dans le cadre, longueur, opacite.
type Segment = (u16, u16, u16, u8);
/// Largeur, hauteur, rayon, force.
type Trace = ((u32, u32, u32, u8), Vec<Segment>);
static LISERES: crate::kernel::sync::SpinLock<Vec<Trace>> = crate::kernel::sync::SpinLock::new(Vec::new());

/// Le bord de lumiere du verre : un pixel de blanc, vif en haut, presque
/// eteint en bas.
fn lisere(cadre: Rect, rayon: u32, contour: u8) {
    if contour == 0 || cadre.width < 4 || cadre.height < 4 { return; }
    // 0,16 puis 0,048 en sombre ; 0,70 puis 0,21 en clair.
    let haut = (if sombre() { 41 } else { 179 } * contour as u32).min(255) as u8;
    let cle = (cadre.width, cadre.height, rayon, haut);
    let mut gardes = LISERES.lock();
    if !gardes.iter().any(|g| g.0 == cle) {
        if gardes.len() >= 8 { gardes.remove(0); }
        gardes.push((cle, trace_lisere(cadre, rayon, haut)));
    }
    let Some((_, points)) = gardes.iter().find(|g| g.0 == cle) else { return };
    let (_, y0, _, y1) = fb::clip_rect();
    for &(dx, dy, n, a) in points {
        let (x, y) = (cadre.x + dx as i32, (cadre.y + dy as i32).max(0) as usize);
        if y < y0 || y >= y1 { continue; }
        // Ce qui sort a gauche de l'ecran n'est pas peint.
        let coupe = (-x).max(0) as usize;
        if coupe < n as usize {
            fb::blend_rect_rgb((x + coupe as i32) as usize, y, n as usize - coupe, 0xffffff, a);
        }
    }
}

fn trace_lisere(cadre: Rect, rayon: u32, haut: u8) -> Vec<Segment> {
    let cadre = Rect::new(0, 0, cadre.width, cadre.height);
    let h = cadre.height as i32;
    let mut points: Vec<Segment> = Vec::new();
    crate::gui::graphics::spans_stroke_rounded_rect_aa(cadre, rayon, 1, cadre, |x, y, largeur, couverture| {
        let force = haut as i32 * (10 * h - 7 * y) / (10 * h);
        let a = (force as u32 * couverture as u32 / 255) as u8;
        if a != 0 { points.push((x as u16, y as u16, largeur as u16, a)); }
    });
    points
}

/// BOUCHAUD_VISUELS_BARRE_V1 : la barre du haut Tahoe de BouchaudVisuels
/// (`shell/src/menubar.rs`) -- un voile presque transparent sur le fond
/// floute (0,06 0,06 0,07 a 18 % x 0,35) et un seul fil clair en bas (8 %).
/// Le meme dans les deux apparences.
pub fn barre_visuels(largeur: usize, hauteur: usize) {
    let (voile, a, fil) = (0x0f0f12, 16, 20);
    flou_arriere(Rect::new(0, 0, largeur as u32, hauteur as u32), 0, 6);
    for ligne in 0..hauteur {
        fb::blend_rect_rgb(0, ligne, largeur, voile, a);
    }
    fb::blend_rect_rgb(0, hauteur.saturating_sub(1), largeur, 0xffffff, fil);
}

/// L'element ouvert de la barre : la capsule de verre de BouchaudVisuels, en retrait de
/// 2 px en haut et en bas (blanc 24 % et contour 18 %).
pub fn capsule_visuels(x: i32, largeur: i32, hauteur_barre: usize) {
    let (fond, contour) = (61, 46);
    let h = (hauteur_barre as u32).saturating_sub(4);
    let cadre = Rect::new(x + 1, 2, (largeur - 2).max(0) as u32, h);
    pave(cadre, h / 2, 0xffffff, fond);
    filet(cadre, h / 2, 0xffffff, contour);
}

/// Bande de verre pleine largeur (barre du haut) : verre + filet bas.
pub fn bande_verre(x: usize, y: usize, largeur: usize, hauteur: usize, opacite: u8) {
    let p = super::reglages::palette();
    flou_arriere(Rect::new(x as i32, y as i32, largeur as u32, hauteur as u32), 0, 6);
    for ligne in 0..hauteur {
        fb::blend_rect_rgb(x, y + ligne, largeur, p.verre, opacite);
    }
    fb::blend_rect_rgb(x, y + hauteur.saturating_sub(1), largeur, p.filet, p.filet_opacite);
}

/// BOUCHAUD_ATELIER2_OMBRE_PORTEE_V1 : decalage vertical de l'ombre « cle » des
/// fenetres -- la lumiere vient du haut. Avec son etendue, elle reste dans le
/// debord de `SHADOW_EXTENT` : bas = decalage + etendue = 8.
const DECALAGE_OMBRE: i32 = 3;
const ETENDUE_OMBRE_CLE: u32 = 5;

/// Le corps d'une fenetre Atelier : ombre douce, surface, bordure.
///
/// L'ombre a deux couches : une ombre AMBIANTE legere sur `etendue` pixels
/// tout autour, et une ombre CLE plus dense, decalee vers le bas. Les deux
/// restent dans le debord annonce (`painted_bounds`) : rien de nouveau a
/// invalider.
///
/// `surface` est la couleur du CORPS, celle du contenu de l'application ; la
/// barre de titre, peinte par-dessus, porte la matiere de l'apparence.
///
/// `opaque` : zone que l'appelant repeindra opaque plus tard dans la trame
/// (client ring 3) ; la surface ne l'ecrit pas, comme dans
/// `paint_window_shape_spans` (BOUCHAUD_C13_PAS_DEUX_FOIS_LE_MEME_PIXEL_V1).
pub fn fenetre(cadre: Rect, rayon: u32, etendue: u32, active: bool, surface: u32,
    opaque: Option<Rect>) {
    let p = super::reglages::palette();
    let clip = decoupe();
    let dense = if active { p.ombre_active } else { p.ombre_inactive };
    ombre_douce(cadre, rayon, etendue, dense / 3);
    let cle = Rect::new(cadre.x, cadre.y + DECALAGE_OMBRE, cadre.width, cadre.height);
    ombre_douce(cle, rayon, ETENDUE_OMBRE_CLE.min(etendue), dense);
    crate::gui::graphics::spans_rounded_rect_aa_sauf(cadre, rayon, clip,
        opaque.unwrap_or(Rect::new(0, 0, 0, 0)),
        |x, y, largeur, couverture| {
            fb::blend_rect_rgb(x.max(0) as usize, y.max(0) as usize, largeur as usize,
                surface, couverture)
        });
    crate::gui::graphics::spans_stroke_rounded_rect_aa(cadre, rayon, 1, clip,
        |x, y, largeur, couverture| {
            fb::blend_rect_rgb(x.max(0) as usize, y.max(0) as usize, largeur as usize,
                p.bordure_fenetre, couverture)
        });
}
