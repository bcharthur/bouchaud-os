//! Les lettres : lecture des polices, pose sur une ligne, couverture exacte des pixels.
use ab_glyph_rasterizer::{point, Point, Rasterizer};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// Une police et ses mesures, en parties de cadratin.
pub struct Police {
    face: Face<'static>,
    unite: f32,
    pub monte: f32,
    pub descend: f32,
    avances: RefCell<HashMap<char, (GlyphId, f32)>>,
}

impl Police {
    pub fn lit(octets: &'static [u8]) -> Option<Police> {
        let face = Face::parse(octets, 0).ok()?;
        let unite = face.units_per_em() as f32;
        let gap = face.line_gap() as f32 / unite;
        Some(Police { monte: face.ascender() as f32 / unite + gap / 2.0, descend: -face.descender() as f32 / unite + gap / 2.0, unite, face, avances: Default::default() })
    }
    /// Le dessin d'un signe et sa largeur, en parties de cadratin.
    pub fn signe(&self, c: char) -> (GlyphId, f32) {
        *self.avances.borrow_mut().entry(c).or_insert_with(|| {
            // Les marques de sens de lecture n'ont ni dessin ni largeur.
            if matches!(c, '\u{200b}'..='\u{200f}' | '\u{61c}' | '\u{2060}' | '\u{fe0f}') {
                return (GlyphId(0), 0.0);
            }
            // Espaces insécables que la police n'a pas : une espace, ou sa moitié pour la fine.
            if matches!(c, '\u{a0}' | '\u{202f}' | '\u{2009}') && self.face.glyph_index(c).is_none() {
                let (id, w) = self.face.glyph_index(' ').map_or((GlyphId(0), 0.25), |i| (i, self.face.glyph_hor_advance(i).unwrap_or(0) as f32 / self.unite));
                return (id, if c == '\u{a0}' { w } else { w * 0.6 });
            }
            let id = self.face.glyph_index(c).unwrap_or(GlyphId(0));
            (id, self.face.glyph_hor_advance(id).unwrap_or(0) as f32 / self.unite)
        })
    }
    pub fn connait(&self, c: char) -> bool {
        self.signe(c).0 .0 != 0
    }
    fn dessine(&self, id: GlyphId, taille: f32, reste: f32) -> Option<Glyphe> {
        let b = self.face.glyph_bounding_box(id)?;
        let k = taille / self.unite;
        let (x0, x1) = ((b.x_min as f32 * k + reste).floor(), (b.x_max as f32 * k + reste).ceil());
        let (y0, y1) = ((-b.y_max as f32 * k).floor(), (-b.y_min as f32 * k).ceil());
        let (w, h) = ((x1 - x0) as usize + 1, (y1 - y0) as usize + 1);
        if w > 4096 || h > 4096 {
            return None;
        }
        let mut t = Trace { r: Rasterizer::new(w, h), k, dx: reste - x0, dy: -y0, debut: point(0.0, 0.0), ici: point(0.0, 0.0) };
        self.face.outline_glyph(id, &mut t)?;
        let mut a = vec![0u8; w * h];
        t.r.for_each_pixel(|i, v| a[i] = (v.min(1.0) * 255.0 + 0.5) as u8);
        Some(Glyphe { x: x0 as i32, y: y0 as i32, w, h, a })
    }
}

struct Trace {
    r: Rasterizer,
    k: f32,
    dx: f32,
    dy: f32,
    debut: Point,
    ici: Point,
}
impl Trace {
    fn p(&self, x: f32, y: f32) -> Point {
        point(x * self.k + self.dx, self.dy - y * self.k)
    }
}
impl OutlineBuilder for Trace {
    fn move_to(&mut self, x: f32, y: f32) {
        self.debut = self.p(x, y);
        self.ici = self.debut;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.r.draw_line(self.ici, p);
        self.ici = p;
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, p) = (self.p(x1, y1), self.p(x, y));
        self.r.draw_quad(self.ici, a, p);
        self.ici = p;
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, p) = (self.p(x1, y1), self.p(x2, y2), self.p(x, y));
        self.r.draw_cubic(self.ici, a, b, p);
        self.ici = p;
    }
    fn close(&mut self) {
        self.r.draw_line(self.ici, self.debut);
        self.ici = self.debut;
    }
}

/// La couverture d'un signe, 0 à 255 par pixel, comptée depuis son point de pose.
pub struct Glyphe {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
    pub a: Vec<u8>,
}

/// Police, signe, taille et reste horizontal au quart de pixel.
type Cle = (u8, u16, u32, u8);

#[derive(Default)]
pub struct Casse(RefCell<HashMap<Cle, Option<Rc<Glyphe>>>>);

impl Casse {
    /// Le signe posé en `x`, et la colonne entière d'où compter.
    pub fn prend(&self, n: u8, police: &Police, id: GlyphId, taille: f32, x: f32) -> Option<(i32, Rc<Glyphe>)> {
        let quarts = (x * 4.0).round() as i32;
        let (entier, quart) = (quarts.div_euclid(4), quarts.rem_euclid(4) as u8);
        let mut tout = self.0.borrow_mut();
        if tout.len() > 4000 {
            tout.clear();
        }
        let cle = (n, id.0, (taille * 64.0) as u32, quart);
        let g = tout.entry(cle).or_insert_with(|| police.dessine(id, taille, quart as f32 / 4.0).map(Rc::new));
        g.clone().map(|g| (entier, g))
    }
}
