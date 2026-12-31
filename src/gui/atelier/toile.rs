//! Pont entre Atelier et vibe-gfx (BOUCHAUD_ATELIER2_VIBE_GFX_V1).
//!
//! vibe-gfx (`third_party/vibeos/gfx`, MIT) est une bibliotheque 2D pure :
//! surfaces, degrades, chemins anticrenels, mise a l'echelle bilineaire. Elle
//! travaille en `0xAARRGGBB` PREMULTIPLIE ; le backbuffer du bureau est en
//! `0x00RRGGBB` opaque et `atelier::assets` rend de l'ARGB NON premultiplie. Ce
//! module est le seul endroit qui traduit entre les trois.
//!
//! # Regle d'usage
//!
//! vibe-gfx sert au rendu HORS ECRAN, une fois : le fond procedural, les
//! icones du dock a une taille agrandie, la marque de la barre. Une trame
//! ordinaire ne fait que recopier ces caches (entier, sous la decoupe) : le
//! noyau est compile en flottant logiciel, et un calcul flottant par pixel et
//! par trame se paierait sous TCG comme sur le Trigkey.
//!
//! Les applications natives qui passeront en ring 3 (terminal, fichiers,
//! parametres) utiliseront la meme bibliotheque directement sur leur surface
//! partagee : c'est la bibliotheque graphique commune, pas une infrastructure
//! par application.

extern crate alloc;

use alloc::vec::Vec;
pub use vibe_gfx as gfx;

/// ARGB non premultiplie -> premultiplie.
#[inline]
pub fn premultiplie(px: u32) -> u32 {
    let a = px >> 24;
    match a {
        0 => 0,
        255 => px,
        _ => {
            let m = |c: u32| (c * a + 127) / 255;
            (a << 24) | (m((px >> 16) & 0xff) << 16) | (m((px >> 8) & 0xff) << 8) | m(px & 0xff)
        }
    }
}

/// ARGB premultiplie -> non premultiplie (ce que pose `blit_argb_span`).
#[inline]
pub fn depremultiplie(px: u32) -> u32 {
    let a = px >> 24;
    match a {
        0 => 0,
        255 => px,
        _ => {
            let d = |c: u32| ((c * 255 + a / 2) / a).min(255);
            (a << 24) | (d((px >> 16) & 0xff) << 16) | (d((px >> 8) & 0xff) << 8) | d(px & 0xff)
        }
    }
}

/// Redimensionne une image carree NON premultipliee de `source` a `cote`
/// pixels (bilineaire, boite au-dela d'un rapport 2). Rend une image non
/// premultipliee, prete pour `blit_argb_span`.
pub fn redimensionne(pixels: &[u32], source: usize, cote: usize) -> Vec<u32> {
    let mut sortie = alloc::vec![0u32; cote * cote];
    if source == 0 || cote == 0 || pixels.len() < source * source {
        return sortie;
    }
    let mut pm: Vec<u32> = pixels[..source * source].iter().map(|&p| premultiplie(p)).collect();
    {
        let Some(vue) = gfx::View::new(&pm, source as i32, source as i32, source) else {
            return sortie;
        };
        let Some(mut toile) = gfx::Canvas::new(&mut sortie, cote as i32, cote as i32, cote) else {
            return sortie;
        };
        toile.blit_scaled(&vue, vue.bounds(), gfx::Rect::new(0, 0, cote as i32, cote as i32),
            gfx::Filter::Bilinear);
    }
    pm.clear();
    for p in sortie.iter_mut() {
        *p = depremultiplie(*p);
    }
    sortie
}

/// Sinus approche (Bhaskara I, erreur < 0,2 %), periode 1 : `sin(2 pi t)`.
/// Le fond l'evalue quelques centaines de fois, jamais par pixel.
pub fn sinus_tour(t: f32) -> f32 {
    let mut t = t - (t as i32) as f32;
    if t < 0.0 {
        t += 1.0;
    }
    // Bhaskara sur [0, pi] en degres : 4x(180-x) / (40500 - x(180-x)).
    let (x, signe) = if t < 0.5 { (t * 360.0, 1.0) } else { ((t - 0.5) * 360.0, -1.0) };
    let p = x * (180.0 - x);
    signe * 4.0 * p / (40500.0 - p)
}

/// Couleur vibe-gfx depuis `0xRRGGBB` et une opacite.
pub fn couleur(rgb: u32, opacite: u8) -> gfx::Color {
    gfx::Color::rgba((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, opacite)
}

/// Flou de boite separable, entier, sur une surface premultipliee : `passes`
/// passes de rayon `rayon` approchent un flou gaussien. Sert au champ de
/// couleur basse resolution du fond.
pub fn floute(px: &mut [u32], l: usize, h: usize, rayon: usize, passes: usize) {
    if l == 0 || h == 0 || px.len() < l * h || rayon == 0 {
        return;
    }
    let mut tampon = alloc::vec![0u32; l.max(h)];
    let canal = |p: u32, s: u32| (p >> s) & 0xff;
    for _ in 0..passes {
        // Horizontal.
        for y in 0..h {
            let ligne = &mut px[y * l..(y + 1) * l];
            boite(ligne, &mut tampon[..l], rayon, canal);
        }
        // Vertical.
        let mut colonne = alloc::vec![0u32; h];
        for x in 0..l {
            for y in 0..h {
                colonne[y] = px[y * l + x];
            }
            boite(&mut colonne, &mut tampon[..h], rayon, canal);
            for y in 0..h {
                px[y * l + x] = colonne[y];
            }
        }
    }
}

fn boite(ligne: &mut [u32], tampon: &mut [u32], rayon: usize, canal: impl Fn(u32, u32) -> u32) {
    let n = ligne.len();
    let r = rayon as isize;
    let largeur = (2 * rayon + 1) as u32;
    for i in 0..n {
        let mut somme = [0u32; 4];
        for k in -r..=r {
            let j = (i as isize + k).clamp(0, n as isize - 1) as usize;
            let p = ligne[j];
            for (c, s) in [24u32, 16, 8, 0].iter().enumerate() {
                somme[c] += canal(p, *s);
            }
        }
        let m = |c: usize| (somme[c] + largeur / 2) / largeur;
        tampon[i] = (m(0) << 24) | (m(1) << 16) | (m(2) << 8) | m(3);
    }
    ligne.copy_from_slice(&tampon[..n]);
}

/// BOUCHAUD_ATELIER2_MARQUE_V1 : la marque d'Atelier 2, `cote` pixels, en ARGB
/// non premultiplie : une tuile arrondie a la couleur `accent`, traversee de
/// deux ondes blanches -- celles du fond « Ondes ».
pub fn marque(cote: usize, accent: u32) -> Vec<u32> {
    let mut px = alloc::vec![0u32; cote * cote];
    let c = cote as f32;
    if let Some(mut t) = gfx::Canvas::new(&mut px, cote as i32, cote as i32, cote) {
        t.fill_rounded_rect(gfx::Rect::new(0, 0, cote as i32, cote as i32), c * 0.30,
            couleur(accent, 255));
    }
    // Un reflet qui s'eteint vers le bas : la matiere des icones. En
    // premultiplie, aller vers le blanc, c'est aller vers l'alpha du point.
    for (y, ligne) in px.chunks_exact_mut(cote).enumerate() {
        let k = 90u32.saturating_sub(150 * y as u32 / cote as u32);
        for p in ligne {
            let a = *p >> 24;
            let vers = |d: u32| { let v = *p >> d & 0xff; (v + (a - v) * k / 255) << d };
            *p = a << 24 | vers(16) | vers(8) | vers(0);
        }
    }
    if let Some(mut t) = gfx::Canvas::new(&mut px, cote as i32, cote as i32, cote) {
        let mut r = gfx::Rasterizer::new();
        for (k, (y, a)) in [(0.42f32, 0xffu8), (0.64, 0xa0)].iter().enumerate() {
            let mut onde = gfx::Path::new();
            const PAS: usize = 32;
            for i in 0..=PAS {
                let u = i as f32 / PAS as f32;
                let x = c * (0.18 + 0.64 * u);
                let yy = c * (y + 0.09 * sinus_tour(0.9 * u + 0.15 * k as f32));
                if i == 0 { onde.move_to(x, yy); } else { onde.line_to(x, yy); }
            }
            r.stroke_path(&mut t, &onde, &gfx::Transform::IDENTITY, c * 0.095, couleur(0xffffff, *a));
        }
    }
    for p in px.iter_mut() {
        *p = depremultiplie(*p);
    }
    px
}
