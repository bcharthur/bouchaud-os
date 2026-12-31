//! Les cases a l'ecran : la police a chasse fixe, et les traits tires a la case
//! pres (la police laisserait un jour entre deux rangs).

use crate::console::{Bout, Ton};
use crate::terminal::{Terminal, CASE_H, CASE_L, MARGE};
use bo::{Boite, Toile};

/// Sombre dans les deux apparences.
const FOND: u32 = 0x171b21;

pub fn dessine(t: &mut Toile, terminal: &Terminal) {
    let (l, h) = (t.l, t.h);
    t.bande(Boite { x: 0, y: 0, w: l, h }, FOND);
    let image = terminal.compose(l, h);
    let cols = (l - 2 * MARGE).max(0) / CASE_L;
    for (r, rang) in image.rangs.iter().enumerate() {
        for b in rang {
            ecrit(t, MARGE + b.col as i32 * CASE_L, MARGE + r as i32 * CASE_H, b, cols as usize);
        }
    }
    if let Some((x, y)) = image.curseur {
        t.bande(Boite { x: MARGE + x as i32 * CASE_L, y: MARGE + y as i32 * CASE_H + 2, w: 2, h: CASE_H - 4 }, couleur(Ton::Fort));
    }
}

fn couleur(t: Ton) -> u32 {
    match t {
        Ton::Texte => 0xc9d1dd,
        Ton::Discret => 0x7f8a9c,
        Ton::Fort => 0xf4f7fb,
        Ton::Accent => 0x7db2ff,
        Ton::Vert => 0x5bda8b,
        Ton::Rouge => 0xff7a7a,
        Ton::Ambre => 0xf5c063,
        Ton::Banniere => 0x5a9bff,
        Ton::Cadre => 0x46536a,
    }
}

/// Le nom va du bleu au rouge en passant par le blanc.
fn degrade(i: usize, n: usize) -> u32 {
    const ETAPES: [u32; 3] = [0x3d8bff, 0xf4f7fb, 0xff5566];
    let p = i.min(n) * 512 / n.max(1);
    let (a, b, f) = if p < 256 { (ETAPES[0], ETAPES[1], p) } else { (ETAPES[1], ETAPES[2], p - 256) };
    [16, 8, 0].iter().fold(0, |c, d| {
        let (x, y) = ((a >> d & 0xff) as usize, (b >> d & 0xff) as usize);
        c | (((x * (256 - f) + y * f) / 256) as u32) << d
    })
}

fn ecrit(t: &mut Toile, x: i32, y: i32, b: &Bout, cols: usize) {
    let gras = b.ton == Ton::Fort;
    let n = 76.min(cols);
    for (i, c) in b.texte.chars().enumerate() {
        if c == ' ' { continue }
        let teinte = if b.ton == Ton::Banniere { degrade(i, n) } else { couleur(b.ton) };
        let cx = x + i as i32 * CASE_L;
        if !trait_de_cadre(t, c, cx, y, teinte) { t.case(cx, y + 1, c, teinte, gras) }
    }
}

fn trait_de_cadre(t: &mut Toile, c: char, x: i32, y: i32, rgb: u32) -> bool {
    let (l, h) = (CASE_L, CASE_H);
    let mut pave = |a: i32, b: i32, l: i32, h: i32| t.bande(Boite { x: x + a, y: y + b, w: l, h }, rgb);
    let (mx, my) = (l / 2 - 1, h / 2 - 1);
    // Doubles traits : colonnes a et b, rangs d et e.
    let (a, b, d, e) = (2, 5, 6, 11);
    match c {
        '█' => pave(0, 0, l, h),
        '⎿' => { pave(mx, 0, 1, my); pave(mx, my, l - mx, 1) }
        '─' => pave(0, my, l, 1),
        '│' => pave(mx, 0, 1, h),
        '╭' => { pave(mx + 2, my, l - mx - 2, 1); pave(mx + 1, my + 1, 1, 1); pave(mx, my + 2, 1, h - my - 2) }
        '╮' => { pave(0, my, mx - 1, 1); pave(mx - 1, my + 1, 1, 1); pave(mx, my + 2, 1, h - my - 2) }
        '╰' => { pave(mx + 2, my, l - mx - 2, 1); pave(mx + 1, my - 1, 1, 1); pave(mx, 0, 1, my - 1) }
        '╯' => { pave(0, my, mx - 1, 1); pave(mx - 1, my - 1, 1, 1); pave(mx, 0, 1, my - 1) }
        '═' => { pave(0, d, l, 1); pave(0, e, l, 1) }
        '║' => { pave(a, 0, 1, h); pave(b, 0, 1, h) }
        '╔' => { pave(a, d, l - a, 1); pave(a, d, 1, h - d); pave(b, e, l - b, 1); pave(b, e, 1, h - e) }
        '╗' => { pave(0, d, b + 1, 1); pave(b, d, 1, h - d); pave(0, e, a + 1, 1); pave(a, e, 1, h - e) }
        '╚' => { pave(a, 0, 1, e + 1); pave(a, e, l - a, 1); pave(b, 0, 1, d + 1); pave(b, d, l - b, 1) }
        '╝' => { pave(b, 0, 1, e + 1); pave(0, e, b + 1, 1); pave(a, 0, 1, d + 1); pave(0, d, a + 1, 1) }
        _ => return false,
    }
    true
}
