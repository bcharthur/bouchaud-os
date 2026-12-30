//! Le vocabulaire de dessin de Smooth : boîtes arrondies, textes, signes, anneaux, courbes.
//! Toutes les cotes sont en unités de l'interface ; `scale` les change en pixels.
//!
//! La cible est rangée en BGRA : les couleurs sont échangées en entrant, jamais les pixels.
use crate::police::{Casse, Police};
use crate::reading::{reads_rtl, shown};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use tiny_skia::{
    FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint, PixmapRef, Point, Shader, SpreadMode, Stroke, Transform,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    pub align: Align,
    pub color: Color,
    /// Aller à la ligne au lieu de finir par des points de suspension.
    pub wrap: bool,
}

/// Le signe tourné de l'autre côté, pour « retour » et « suite ».
fn turned(glyph: char) -> char {
    match glyph {
        '\u{e76b}' => '\u{e76c}',
        '\u{e76c}' => '\u{e76b}',
        '\u{e72b}' => '\u{e72a}',
        g => g,
    }
}

const FAMILLE: &str = "Selawik";
const ICONES: u8 = 2;

/// La taille d'une ligne, par son texte, son corps, sa graisse et ses chiffres.
type Largeurs = HashMap<(String, u32, u16, char), (f32, f32)>;

/// Les polices ; les mêmes pour toutes les images.
pub struct Shared {
    /// Texte, gras, signes.
    polices: [Police; 3],
    casse: Casse,
    locale: RefCell<String>,
    zero: Cell<char>,
    widths: RefCell<Largeurs>,
    /// Les textes qui ne tenaient pas, une fois que quelqu'un les a demandés.
    cut: RefCell<Option<BTreeSet<String>>>,
}

impl Shared {
    pub(crate) fn new(texte: &'static [u8], gras: &'static [u8], icones: &'static [u8]) -> Option<Shared> {
        Some(Shared {
            polices: [Police::lit(texte)?, Police::lit(gras)?, Police::lit(icones)?],
            casse: Default::default(),
            locale: Default::default(),
            zero: Cell::new('0'),
            widths: Default::default(),
            cut: Default::default(),
        })
    }
    /// Une seule famille est livrée.
    pub fn set_family(&self, _name: &str) {}
    pub fn families(&self) -> Vec<String> {
        vec![FAMILLE.into()]
    }
    pub fn has_family(&self, name: &str) -> bool {
        name == FAMILLE
    }
    pub fn cut(&self) -> Vec<String> {
        self.cut.replace(Some(Default::default())).into_iter().flatten().collect()
    }
    pub fn set_locale(&self, tag: &str, zero: char) -> bool {
        let news = self.zero.replace(zero) != zero || *self.locale.borrow() != tag;
        if news {
            *self.locale.borrow_mut() = tag.into();
            self.widths.borrow_mut().clear();
        }
        news
    }
    fn graisse(weight: u16) -> u8 {
        (weight >= 550) as u8
    }
    fn avance(&self, c: char, size: f32, weight: u16) -> f32 {
        self.polices[Self::graisse(weight) as usize].signe(c).1 * size
    }
    fn longueur(&self, s: &str, size: f32, weight: u16) -> f32 {
        s.chars().map(|c| self.avance(c, size, weight)).sum()
    }
    fn hauteur(&self, size: f32, weight: u16) -> f32 {
        let p = &self.polices[Self::graisse(weight) as usize];
        (p.monte + p.descend) * size
    }
    /// Coupe un texte en lignes de `max` au plus, entre les mots si possible.
    fn lignes(&self, s: &str, size: f32, weight: u16, max: f32) -> Vec<String> {
        let mut out = vec![];
        for para in s.split('\n') {
            // Début de ligne, dernière coupure permise, largeur courante.
            let (mut debut, mut coupe, mut large) = (0, None, 0.0);
            for (i, c) in para.char_indices() {
                let w = self.avance(c, size, weight);
                if large + w > max + 0.05 && !c.is_whitespace() && i > debut {
                    let fin = coupe.unwrap_or(i);
                    out.push(para[debut..fin].trim_end().to_string());
                    debut = fin;
                    coupe = None;
                    large = self.longueur(&para[debut..i], size, weight);
                }
                large += w;
                if c.is_whitespace() || matches!(c, '-' | '–' | '/') {
                    coupe = Some(i + c.len_utf8());
                }
            }
            out.push(para[debut..].trim_end().to_string());
        }
        out
    }
    /// Largeur et hauteur d'une ligne, ou d'un paragraphe.
    pub fn measure(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>) -> (f32, f32) {
        self.measured(text, size, weight, wrap, self.zero.get())
    }
    fn measured(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>, zero: char) -> (f32, f32) {
        if let Some(max) = wrap {
            let lignes = self.lignes(&shown(text, zero, false), size, weight, max);
            let w = lignes.iter().map(|l| self.longueur(l, size, weight)).fold(0.0, f32::max);
            return (w, lignes.len() as f32 * self.hauteur(size, weight));
        }
        let key = (text.to_string(), (size * 100.0) as u32, weight, zero);
        if let Some(m) = self.widths.borrow().get(&key) {
            return *m;
        }
        let out = (self.longueur(&shown(text, zero, false), size, weight), self.hauteur(size, weight));
        let mut w = self.widths.borrow_mut();
        if w.len() > 2000 {
            w.clear();
        }
        w.insert(key, out);
        out
    }
    /// De combien le pied des lettres est sous le milieu de la ligne.
    pub fn baseline(&self, _text: &str, size: f32, weight: u16) -> f32 {
        let p = &self.polices[Self::graisse(weight) as usize];
        (p.monte - p.descend) / 2.0 * size
    }
    pub fn typed(&self, text: &str, size: f32, weight: u16, _rtl: bool) -> f32 {
        self.longueur(text, size, weight)
    }
    pub fn caret_at(&self, text: &str, size: f32, weight: u16, at: usize, _rtl: bool) -> f32 {
        text.chars().take(at).map(|c| self.avance(c, size, weight)).sum()
    }
    pub fn pieces(&self, text: &str, size: f32, weight: u16, (from, to): (usize, usize), rtl: bool) -> Vec<(f32, f32)> {
        if from >= to {
            return vec![];
        }
        vec![(self.caret_at(text, size, weight, from, rtl), self.caret_at(text, size, weight, to, rtl))]
    }
    pub fn char_at(&self, text: &str, size: f32, weight: u16, x: f32, _rtl: bool) -> usize {
        let mut fin = 0.0;
        text.chars()
            .take_while(|c| {
                let w = self.avance(*c, size, weight);
                fin += w;
                fin - w / 2.0 <= x
            })
            .count()
    }
}

/// Une image en mémoire.
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    /// BGRA prémultiplié.
    pub bgra: Vec<u8>,
    /// La même, réduite à la dernière taille demandée.
    reduite: RefCell<Option<Rc<Pixmap>>>,
}

impl Bitmap {
    pub fn new(w: u32, h: u32, bgra: Vec<u8>) -> Rc<Bitmap> {
        assert_eq!(bgra.len(), (w * h * 4) as usize);
        Rc::new(Bitmap { w, h, bgra, reduite: RefCell::new(None) })
    }
    /// L'image ramenée à `w`×`h` par moyenne : un filtre à quatre points laisserait des trous sous la moitié.
    fn reduit(&self, w: u32, h: u32) -> Option<Rc<Pixmap>> {
        if let Some(r) = self.reduite.borrow().as_ref().filter(|r| (r.width(), r.height()) == (w, h)) {
            return Some(r.clone());
        }
        let mut out = Pixmap::new(w, h)?;
        let (kx, ky) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        let parts = |a: f32, b: f32, max: u32| {
            let (de, a2) = (a.floor() as u32, (b.ceil() as u32).min(max));
            (de..a2).map(move |i| (i, (b.min(i as f32 + 1.0) - a.max(i as f32)).max(0.0)))
        };
        let d = out.data_mut();
        for y in 0..h {
            for x in 0..w {
                let (mut s, mut n) = ([0f32; 4], 0f32);
                for (yy, py) in parts(y as f32 * ky, (y + 1) as f32 * ky, self.h) {
                    for (xx, px) in parts(x as f32 * kx, (x + 1) as f32 * kx, self.w) {
                        let i = ((yy * self.w + xx) * 4) as usize;
                        n += px * py;
                        for k in 0..4 {
                            s[k] += self.bgra[i + k] as f32 * px * py;
                        }
                    }
                }
                let i = ((y * w + x) * 4) as usize;
                for k in 0..4 {
                    d[i + k] = (s[k] / n.max(1e-6) + 0.5) as u8;
                }
            }
        }
        let out = Rc::new(out);
        *self.reduite.borrow_mut() = Some(out.clone());
        Some(out)
    }
}

/// Un rectangle de pixels : gauche, haut, droite, bas.
type Pixels = (i32, i32, i32, i32);

fn commun(a: Pixels, b: Pixels) -> Pixels {
    (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))
}

pub struct Painter<'a> {
    cible: &'a RefCell<Pixmap>,
    sh: &'a Shared,
    /// Où tombe le coin de cette zone, en pixels.
    base: (f32, f32),
    pub scale: f32,
    pub size: (f32, f32),
    /// Ce qui se voit vraiment ; le reste n'est pas dessiné.
    seen: Rect,
    /// La même limite en pixels, partagée avec les zones intérieures.
    coupe: Pixels,
    clips: Vec<(Rect, Pixels)>,
    masque: RefCell<Option<(Pixels, Mask)>>,
    mirrored: bool,
    verbatim: Cell<bool>,
}

fn paint<'s>(shader: Shader<'s>) -> Paint<'s> {
    Paint { shader, anti_alias: true, ..Default::default() }
}
/// Rouge et bleu échangés : la cible est en BGRA.
fn teinte(c: Color) -> tiny_skia::Color {
    let u = |v: f32| v.clamp(0.0, 1.0);
    tiny_skia::Color::from_rgba(u(c.b), u(c.g), u(c.r), u(c.a)).unwrap_or(tiny_skia::Color::TRANSPARENT)
}
fn uni(c: Color) -> Paint<'static> {
    paint(Shader::SolidColor(teinte(c)))
}

impl<'a> Painter<'a> {
    pub(crate) fn sur(cible: &'a RefCell<Pixmap>, sh: &'a Shared, scale: f32) -> Self {
        let (w, h) = (cible.borrow().width(), cible.borrow().height());
        let size = (w as f32 / scale, h as f32 / scale);
        Self {
            cible,
            sh,
            base: (0.0, 0.0),
            scale,
            size,
            seen: rect(0.0, 0.0, size.0, size.1),
            coupe: (0, 0, w as i32, h as i32),
            clips: vec![],
            masque: Default::default(),
            mirrored: false,
            verbatim: Cell::new(false),
        }
    }
    /// Tout poser de droite à gauche. Qui dessine compte toujours depuis la gauche.
    pub fn mirror(&mut self, on: bool) {
        self.mirrored = on;
    }
    pub fn mirrored(&self) -> bool {
        self.mirrored
    }
    /// Dessine ce que quelqu'un a copié, avec ses propres chiffres.
    pub fn verbatim(&self, draw: impl FnOnce()) {
        let before = self.verbatim.replace(true);
        draw();
        self.verbatim.set(before);
    }
    fn zero(&self) -> char {
        if self.verbatim.get() {
            '0'
        } else {
            self.sh.zero.get()
        }
    }
    fn at(&self, a: Rect) -> Rect {
        if self.mirrored {
            a.mirror(self.size.0)
        } else {
            a
        }
    }
    fn at_x(&self, x: f32) -> f32 {
        if self.mirrored {
            self.size.0 - x
        } else {
            x
        }
    }
    pub fn shared(&self) -> &'a Shared {
        self.sh
    }
    pub fn area(&self) -> Rect {
        rect(0.0, 0.0, self.size.0, self.size.1)
    }
    pub fn sees(&self, a: Rect) -> bool {
        let a = self.at(a);
        a.x < self.seen.right() && a.right() > self.seen.x && a.y < self.seen.bottom() && a.bottom() > self.seen.y
    }

    // --- Vers les pixels -------------------------------------------------

    fn vers(&self) -> Transform {
        Transform::from_row(self.scale, 0.0, 0.0, self.scale, self.base.0, self.base.1)
    }
    fn en_pixels(&self, a: Rect) -> Pixels {
        let (x, y) = (|v: f32| v * self.scale + self.base.0, |v: f32| v * self.scale + self.base.1);
        (x(a.x).floor() as i32, y(a.y).floor() as i32, x(a.right()).ceil() as i32, y(a.bottom()).ceil() as i32)
    }
    /// Donne le masque à employer pour ce qui occupe `boite` : aucun si tout tient dans la coupe.
    fn masque_pour(&self, boite: Pixels, dessine: impl FnOnce(&mut Pixmap, Option<&Mask>)) {
        let c = self.coupe;
        let vu = commun(boite, c);
        if vu.0 >= vu.2 || vu.1 >= vu.3 {
            return;
        }
        let mut cible = self.cible.borrow_mut();
        let toile = (0, 0, cible.width() as i32, cible.height() as i32);
        if commun(boite, toile) == vu {
            return dessine(&mut cible, None);
        }
        let mut m = self.masque.borrow_mut();
        if m.as_ref().is_none_or(|m| m.0 != c) {
            let Some(mut neuf) = Mask::new(cible.width(), cible.height()) else { return };
            let large = cible.width() as usize;
            for y in c.1.max(0)..c.3.min(toile.3) {
                neuf.data_mut()[y as usize * large + c.0.max(0) as usize..y as usize * large + c.2.min(toile.2) as usize].fill(255);
            }
            *m = Some((c, neuf));
        }
        dessine(&mut cible, m.as_ref().map(|m| &m.1));
    }
    fn boite(&self, p: &Path, marge: f32) -> Pixels {
        let b = p.bounds();
        self.en_pixels(rect(b.x() - marge, b.y() - marge, b.width() + 2.0 * marge, b.height() + 2.0 * marge))
    }
    fn remplit(&self, p: &Path, paint: &Paint, regle: FillRule) {
        let t = self.vers();
        self.masque_pour(self.boite(p, 0.0), |c, m| c.fill_path(p, paint, regle, t, m));
    }
    fn trace(&self, p: &Path, paint: &Paint, width: f32) {
        let s = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        let t = self.vers();
        self.masque_pour(self.boite(p, width), |c, m| c.stroke_path(p, paint, &s, t, m));
    }
    fn arrondi(a: Rect, q: f32) -> Option<Path> {
        let r = tiny_skia::Rect::from_xywh(a.x, a.y, a.w, a.h)?;
        if q <= 0.0 {
            return Some(PathBuilder::from_rect(r));
        }
        // La part du rayon qui donne un quart de cercle avec une courbe cubique.
        let k = q * 0.447_715_24;
        let (l, t, d, b) = (a.x, a.y, a.right(), a.bottom());
        let mut p = PathBuilder::new();
        p.move_to(l + q, t);
        p.line_to(d - q, t);
        p.cubic_to(d - k, t, d, t + k, d, t + q);
        p.line_to(d, b - q);
        p.cubic_to(d, b - k, d - k, b, d - q, b);
        p.line_to(l + q, b);
        p.cubic_to(l + k, b, l, b - k, l, b - q);
        p.line_to(l, t + q);
        p.cubic_to(l, t + k, l + k, t, l + q, t);
        p.close();
        p.finish()
    }
    fn degrade(stops: &[(f32, Color)], a: (f32, f32), b: (f32, f32)) -> Option<Paint<'static>> {
        let s = stops.iter().map(|s| GradientStop::new(s.0, teinte(s.1))).collect();
        Some(paint(LinearGradient::new(Point::from_xy(a.0, a.1), Point::from_xy(b.0, b.1), s, SpreadMode::Pad, Transform::identity())?))
    }

    // --- Formes ----------------------------------------------------------

    pub fn fill(&self, a: Rect, radius: f32, col: Color) {
        if col.a <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        let a = self.at(a);
        if let Some(p) = Self::arrondi(a, radius.min(a.w / 2.0).min(a.h / 2.0)) {
            self.remplit(&p, &uni(col), FillRule::Winding);
        }
    }
    pub fn fill_gradient(&self, a: Rect, radius: f32, stops: &[(f32, Color)], horizontal: bool) {
        let start = (self.at_x(a.x), a.y);
        let end = if horizontal { (self.at_x(a.right()), a.y) } else { (start.0, a.bottom()) };
        let a = self.at(a);
        if let (Some(p), Some(b)) = (Self::arrondi(a, radius.min(a.w / 2.0).min(a.h / 2.0)), Self::degrade(stops, start, end)) {
            self.remplit(&p, &b, FillRule::Winding);
        }
    }
    pub fn stroke(&self, a: Rect, radius: f32, width: f32, col: Color) {
        let a = self.at(a).inset(width / 2.0, width / 2.0);
        if let Some(p) = Self::arrondi(a, (radius - width / 2.0).max(0.0).min(a.w / 2.0).min(a.h / 2.0)) {
            self.trace(&p, &uni(col), width);
        }
    }
    pub fn circle(&self, x: f32, y: f32, radius: f32, col: Color) {
        if let Some(p) = PathBuilder::from_circle(self.at_x(x), y, radius) {
            self.remplit(&p, &uni(col), FillRule::Winding);
        }
    }
    /// Un arc depuis midi, dans le sens de l'horloge ; `from` et `to` de 0 à 1.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&self, x: f32, y: f32, radius: f32, width: f32, from: f32, to: f32, col: Color) {
        let len = (to - from).clamp(0.0, 1.0);
        if len <= 0.002 {
            return;
        }
        let x = self.at_x(x);
        let p = if len >= 0.999 {
            PathBuilder::from_circle(x, y, radius)
        } else {
            let tau = std::f32::consts::TAU;
            // Une courbe par huitième de tour au plus : l'écart au cercle est invisible.
            let n = (len * 8.0).ceil().max(1.0) as usize;
            let pas = len * tau / n as f32;
            let k = 4.0 / 3.0 * (pas / 4.0).tan() * radius;
            let mut b = PathBuilder::new();
            for i in 0..=n {
                let t = from * tau + pas * i as f32;
                let (s, c) = t.sin_cos();
                let ici = (x + radius * s, y - radius * c);
                if i == 0 {
                    b.move_to(ici.0, ici.1);
                    continue;
                }
                let (s0, c0) = (t - pas).sin_cos();
                let avant = (x + radius * s0, y - radius * c0);
                b.cubic_to(avant.0 + k * c0, avant.1 + k * s0, ici.0 - k * c, ici.1 - k * s, ici.0, ici.1);
            }
            b.finish()
        };
        if let Some(p) = p {
            self.trace(&p, &uni(col), width);
        }
    }
    /// Des contours fermés remplis, comptés depuis le coin de `a`. Un contour dans un autre est un trou.
    pub fn contours(&self, all: &[Vec<(f32, f32)>], a: Rect, col: Color) {
        let a = self.at(a);
        let mut b = PathBuilder::new();
        for o in all {
            let Some((first, rest)) = o.split_first() else { continue };
            b.move_to(a.x + first.0, a.y + first.1);
            rest.iter().for_each(|p| b.line_to(a.x + p.0, a.y + p.1));
            b.close();
        }
        if let Some(p) = b.finish() {
            self.remplit(&p, &uni(col), FillRule::EvenOdd);
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn ring(&self, x: f32, y: f32, radius: f32, width: f32, value: f32, col: Color, track: Color) {
        self.arc(x, y, radius, width, 0.0, 1.0, track);
        self.arc(x, y, radius, width, 0.0, value.clamp(0.0, 1.0), col);
    }
    /// Une courbe lissée par `values` (0 à 1, dans l'ordre de lecture), avec ou sans voile dessous.
    pub fn chart(&self, a: Rect, values: &[f32], width: f32, col: Color, fill: bool) {
        if values.len() < 2 {
            return;
        }
        let step = a.w / (values.len() - 1) as f32;
        let p = |i: usize| (self.at_x(a.x + i as f32 * step), a.bottom() - values[i].clamp(0.0, 1.0) * a.h);
        let courbe = |b: &mut PathBuilder| {
            for i in 1..values.len() {
                let (p0, p1) = (p(i - 1), p(i));
                let mx = (p0.0 + p1.0) / 2.0;
                b.cubic_to(mx, p0.1, mx, p1.1, p1.0, p1.1);
            }
        };
        if fill {
            let mut b = PathBuilder::new();
            b.move_to(p(0).0, a.bottom());
            b.line_to(p(0).0, p(0).1);
            courbe(&mut b);
            b.line_to(p(values.len() - 1).0, a.bottom());
            b.close();
            let voile = Self::degrade(&[(0.0, col.alpha(col.a * 0.35)), (1.0, col.alpha(0.0))], (a.x, a.y), (a.x, a.bottom()));
            if let (Some(p), Some(v)) = (b.finish(), voile) {
                self.remplit(&p, &v, FillRule::Winding);
            }
        }
        let mut b = PathBuilder::new();
        b.move_to(p(0).0, p(0).1);
        courbe(&mut b);
        if let Some(p) = b.finish() {
            self.trace(&p, &uni(col), width);
        }
    }

    // --- Textes ----------------------------------------------------------

    /// Pose une ligne : `x` en unités, `pied` déjà en pixels entiers.
    fn pose(&self, n: u8, s: &str, x: f32, pied: i32, size: f32, col: Color, limite: Pixels) {
        let police = &self.sh.polices[n as usize];
        let c = commun(self.coupe, limite);
        if c.0 >= c.2 || c.1 >= c.3 || col.a <= 0.0 {
            return;
        }
        let k = size * self.scale;
        let mut plume = x * self.scale + self.base.0;
        let mut cible = self.cible.borrow_mut();
        let large = cible.width() as usize;
        let pixels = cible.data_mut();
        // Prémultipliée une fois, en BGRA.
        let encre = [col.b * col.a, col.g * col.a, col.r * col.a, col.a].map(|v| v.clamp(0.0, 1.0) * 255.0);
        for signe in s.chars() {
            let (id, avance) = police.signe(signe);
            if avance > 0.0 && !signe.is_whitespace() {
                if let Some((colonne, g)) = self.sh.casse.prend(n, police, id, k, plume) {
                    let (gx, gy) = (colonne + g.x, pied + g.y);
                    for y in gy.max(c.1)..(gy + g.h as i32).min(c.3) {
                        for x in gx.max(c.0)..(gx + g.w as i32).min(c.2) {
                            let part = g.a[(y - gy) as usize * g.w + (x - gx) as usize];
                            if part == 0 {
                                continue;
                            }
                            let part = part as f32 / 255.0;
                            let i = (y as usize * large + x as usize) * 4;
                            let reste = 1.0 - col.a.clamp(0.0, 1.0) * part;
                            for (p, e) in pixels[i..i + 4].iter_mut().zip(encre) {
                                *p = (*p as f32 * reste + e * part + 0.5) as u8;
                            }
                        }
                    }
                }
            }
            plume += avance * k;
        }
    }
    /// Le pied d'une ligne de hauteur `h` posée en `y`, calé sur un pixel entier comme DirectWrite le fait.
    fn pied(&self, n: u8, y: f32, size: f32) -> i32 {
        ((y + self.sh.polices[n as usize].monte * size) * self.scale + self.base.1).round() as i32
    }
    /// `s` raccourci pour tenir dans `max`, points de suspension compris.
    fn abrege(&self, s: &str, size: f32, weight: u16, max: f32) -> String {
        let points = self.sh.avance('…', size, weight);
        let (mut w, mut out) = (0.0, String::new());
        for c in s.chars() {
            w += self.sh.avance(c, size, weight);
            if w + points > max {
                break;
            }
            out.push(c);
        }
        format!("{}…", out.trim_end())
    }
    /// Une ligne centrée en hauteur dans `a`, finie par des points de suspension si elle ne tient pas.
    pub fn text(&self, s: &str, a: Rect, t: TextStyle) {
        if let Some(cut) = self.sh.cut.borrow_mut().as_mut() {
            let (w, h) = self.sh.measured(s, t.size, t.weight, t.wrap.then_some(a.w), self.zero());
            if a.w > 0.0 && if t.wrap { h > a.h + 0.5 } else { w > a.w + 0.05 } {
                cut.insert(s.to_string());
            }
        }
        if s.is_empty() || a.w <= 0.0 || !self.sees(a) {
            return;
        }
        let rtl = self.mirrored && reads_rtl(s);
        let shown = shown(s, self.zero(), rtl);
        // Ici les côtés sont ceux de l'écran : seul le miroir les échange.
        let align = match t.align {
            Align::Left if self.mirrored => Align::Right,
            Align::Right if self.mirrored => Align::Left,
            a => a,
        };
        let a = self.at(a);
        let (n, haut) = (Shared::graisse(t.weight), self.sh.hauteur(t.size, t.weight));
        let tient = |l: &str| self.sh.longueur(l, t.size, t.weight) <= a.w + 0.05;
        let (lignes, y) = if t.wrap {
            let mut l = self.sh.lignes(&shown, t.size, t.weight, a.w);
            let max = ((a.h + 0.5) / haut).floor().max(1.0) as usize;
            if l.len() > max {
                l.truncate(max);
                let fin = &mut l[max - 1];
                *fin = if tient(&format!("{fin}…")) { format!("{fin}…") } else { self.abrege(fin, t.size, t.weight, a.w) };
            }
            (l, a.y)
        } else {
            let l = if tient(&shown) { shown.into_owned() } else { self.abrege(&shown, t.size, t.weight, a.w) };
            (vec![l], a.y + (a.h - haut) / 2.0)
        };
        let limite = self.en_pixels(a);
        for (i, l) in lignes.iter().enumerate() {
            let vide = a.w - self.sh.longueur(l, t.size, t.weight);
            let x = a.x + vide * [0.0, 0.5, 1.0][align as usize];
            self.pose(n, l, x, self.pied(n, y + i as f32 * haut, t.size), t.size, t.color, limite);
        }
    }
    /// Ce que quelqu'un a tapé : entier, avec ses chiffres.
    pub fn typed(&self, s: &str, a: Rect, size: f32, weight: u16, col: Color, _rtl: bool) {
        let n = Shared::graisse(weight);
        let at = self.at(rect(a.x, a.y, self.sh.longueur(s, size, weight), a.h));
        let y = at.y + (at.h - self.sh.hauteur(size, weight)) / 2.0;
        self.pose(n, s, at.x, self.pied(n, y, size), size, col, self.coupe);
    }
    pub fn measure(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.sh.measured(s, size, weight, None, self.zero()).0
    }
    pub fn height(&self, s: &str, size: f32, weight: u16, w: f32) -> f32 {
        self.sh.measured(s, size, weight, Some(w), self.zero()).1
    }
    /// Un signe de la police d'icônes, centré dans `a`.
    pub fn icon(&self, glyph: char, a: Rect, size: f32, col: Color) {
        if !self.sees(a) {
            return;
        }
        let glyph = if self.mirrored { turned(glyph) } else { glyph };
        let a = self.at(a);
        let p = &self.sh.polices[ICONES as usize];
        let y = a.cy() - (p.monte + p.descend) * size / 2.0;
        let x = a.cx() - p.signe(glyph).1 * size / 2.0;
        self.pose(ICONES, glyph.encode_utf8(&mut [0; 4]), x, self.pied(ICONES, y, size), size, col, self.coupe);
    }
    /// Cette police a-t-elle ce signe ? Pour les essais.
    pub fn knows_icon(&self, glyph: char) -> bool {
        self.sh.polices[ICONES as usize].connait(glyph)
    }

    // --- Images ----------------------------------------------------------

    /// L'image couvre `a` (rognée, jamais étirée), coins arrondis.
    pub fn image(&self, b: &Bitmap, a: Rect, radius: f32, opacity: f32) {
        if !self.sees(a) || b.w == 0 || b.h == 0 {
            return;
        }
        let a = self.at(a);
        let k = (a.w / b.w as f32).max(a.h / b.h as f32);
        let (w, h) = (b.w as f32 * k, b.h as f32 * k);
        let coin = (a.cx() - w / 2.0, a.cy() - h / 2.0);
        self.avec(b, w, h, |img, kx, ky| {
            let t = Transform::from_row(kx, 0.0, 0.0, ky, coin.0, coin.1);
            let motif = Pattern::new(img, SpreadMode::Pad, FilterQuality::Bilinear, opacity.clamp(0.0, 1.0), t);
            if let Some(p) = Self::arrondi(a, radius.min(a.w / 2.0).min(a.h / 2.0)) {
                self.remplit(&p, &paint(motif), FillRule::Winding);
            }
        });
    }
    /// L'image entière dans `a`, proportions gardées.
    pub fn image_fit(&self, b: &Bitmap, a: Rect, opacity: f32) {
        if !self.sees(a) || b.w == 0 || b.h == 0 {
            return;
        }
        let k = (a.w / b.w as f32).min(a.h / b.h as f32);
        let to = self.at(a).center(b.w as f32 * k, b.h as f32 * k);
        self.avec(b, to.w, to.h, |img, kx, ky| {
            let p = PixmapPaint { opacity: opacity.clamp(0.0, 1.0), quality: FilterQuality::Bilinear, ..Default::default() };
            let t = self.vers().pre_translate(to.x, to.y).pre_scale(kx, ky);
            self.masque_pour(self.en_pixels(to), |c, m| c.draw_pixmap(0, 0, img, &p, t, m));
        });
    }
    /// L'image à la taille voulue, et ce qu'il reste à l'agrandir pour couvrir `w`×`h` unités.
    fn avec(&self, b: &Bitmap, w: f32, h: f32, dessine: impl FnOnce(PixmapRef, f32, f32)) {
        let (pw, ph) = ((w * self.scale).round().max(1.0), (h * self.scale).round().max(1.0));
        if pw < b.w as f32 && ph < b.h as f32 {
            if let Some(r) = b.reduit(pw as u32, ph as u32) {
                dessine(r.as_ref().as_ref(), w / pw, h / ph);
            }
        } else if let Some(r) = PixmapRef::from_bytes(&b.bgra, b.w, b.h) {
            dessine(r, w / b.w as f32, h / b.h as f32);
        }
    }

    // --- Zones -----------------------------------------------------------

    /// Dessine dans `r` comme dans une image à part.
    pub fn inner(&mut self, r: Rect, draw: impl FnOnce(&mut Painter)) {
        let r = self.at(r);
        let mut p = Painter {
            cible: self.cible,
            sh: self.sh,
            base: (self.base.0 + r.x * self.scale, self.base.1 + r.y * self.scale),
            scale: self.scale,
            size: (r.w, r.h),
            seen: self.seen.offset(-r.x, -r.y),
            coupe: self.coupe,
            clips: vec![],
            masque: Default::default(),
            mirrored: self.mirrored,
            verbatim: Cell::new(false),
        };
        draw(&mut p);
    }
    pub fn clip(&mut self, a: Rect) {
        let a = self.at(a);
        self.clips.push((self.seen, self.coupe));
        let s = self.seen;
        let (x, y) = (s.x.max(a.x), s.y.max(a.y));
        self.seen = rect(x, y, (s.right().min(a.right()) - x).max(0.0), (s.bottom().min(a.bottom()) - y).max(0.0));
        self.coupe = commun(self.coupe, self.en_pixels(a));
    }
    pub fn unclip(&mut self) {
        if let Some((s, c)) = self.clips.pop() {
            (self.seen, self.coupe) = (s, c);
        }
    }
}
