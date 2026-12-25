//! Geometrie de la question d'une permission (BOUCHAUD_PERMISSIONS_V1). PUR,
//! teste par `tools/gui/test_question.rs`.

pub const LARGEUR: i32 = 460;
pub const HAUTEUR: i32 = 178;
/// Debord de l'ombre.
pub const OMBRE: i32 = 12;
/// La question vient d'arriver : un clic deja lance ne la visait pas.
pub const GARDE_MS: u64 = 700;
const BOUTON: (i32, i32) = (128, 32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cadre { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }

impl Cadre {
    pub fn contient(&self, x: i32, y: i32) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clic { Dehors, Rien, Permettre, Refuser }

/// Au milieu, sous la barre du haut : au-dessus de toute fenetre.
pub fn cadre(largeur: i32, haut: i32) -> Cadre {
    Cadre { x: (largeur - LARGEUR) / 2, y: haut + 18, w: LARGEUR, h: HAUTEUR }
}

pub fn zone(largeur: i32, haut: i32) -> Cadre {
    let c = cadre(largeur, haut);
    Cadre { x: c.x - OMBRE, y: c.y - OMBRE, w: c.w + 2 * OMBRE, h: c.h + 2 * OMBRE }
}

pub fn bouton_permettre(c: Cadre) -> Cadre {
    Cadre { x: c.x + c.w - 18 - BOUTON.0, y: c.y + c.h - 16 - BOUTON.1, w: BOUTON.0, h: BOUTON.1 }
}

pub fn bouton_refuser(c: Cadre) -> Cadre {
    let p = bouton_permettre(c);
    Cadre { x: p.x - 12 - BOUTON.0, ..p }
}

/// Ce qu'atteint un clic, `age_ms` apres l'apparition de la question.
pub fn clic(largeur: i32, haut: i32, x: i32, y: i32, age_ms: u64) -> Clic {
    let c = cadre(largeur, haut);
    if !c.contient(x, y) { return Clic::Dehors; }
    if age_ms < GARDE_MS { return Clic::Rien; }
    if bouton_permettre(c).contient(x, y) { return Clic::Permettre; }
    if bouton_refuser(c).contient(x, y) { return Clic::Refuser; }
    Clic::Rien
}
