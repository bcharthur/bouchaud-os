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

/// BOUCHAUD_QUESTION_SCELLEE_V1 : la reponse est venue par un service (souris ou clavier
/// sans fil). La personne recopie un code que l'ecran seul montre : le service ne le voit pas.
pub const CHIFFRES: usize = 4;
/// Fautes avant que la question soit refusee.
pub const FAUTES_MAX: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Suite { Encore, Juste, Faux, Refuse }

#[derive(Clone, Debug)]
pub struct Code { pub chiffres: [u8; CHIFFRES], pub pave: [u8; 10], pub saisis: usize, faute: bool, fautes: u8 }

impl Code {
    /// Quatre chiffres, et un pave dans un ordre tire au sort : cliquer au meme endroit
    /// ne donne jamais la meme chose.
    pub fn tire(hasard: &[u8; 32], fautes: u8) -> Self {
        let mot = |i: usize| u16::from_le_bytes([hasard[2 * i], hasard[2 * i + 1]]) as usize;
        let mut pave = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        for i in (1..10).rev() { pave.swap(i, mot(i) % (i + 1)); }
        Self { chiffres: core::array::from_fn(|i| (mot(10 + i) % 10) as u8), pave, saisis: 0, faute: false, fautes }
    }

    /// Une faute ne se dit qu'au dernier chiffre : chaque essai coute les quatre.
    pub fn donne(&mut self, chiffre: u8) -> Suite {
        if self.saisis >= CHIFFRES { return Suite::Encore; }
        self.faute |= self.chiffres[self.saisis] != chiffre;
        self.saisis += 1;
        if self.saisis < CHIFFRES { return Suite::Encore; }
        if !self.faute { return Suite::Juste; }
        if self.fautes + 1 >= FAUTES_MAX { Suite::Refuse } else { Suite::Faux }
    }
    pub fn fautes(&self) -> u8 { self.fautes }
}

/// Un bureau compromis pourrait reposer sa question jusqu'a ce qu'on lui cede. Trois refus
/// de suite en moins d'une minute : ce qu'il transmet attend une minute.
#[derive(Default)]
pub struct Repit { refus: [u64; REFUS_MAX], jusqu: u64 }
pub const REFUS_MAX: usize = 3;
pub const REPIT_MS: u64 = 60_000;

impl Repit {
    pub const fn neuf() -> Self { Self { refus: [0; REFUS_MAX], jusqu: 0 } }
    /// Rend vrai si le repit commence.
    pub fn refuse(&mut self, maintenant: u64) -> bool {
        self.refus.rotate_left(1);
        self.refus[REFUS_MAX - 1] = maintenant.max(1);
        let premier = self.refus[0];
        if premier == 0 || maintenant.saturating_sub(premier) >= REPIT_MS { return false; }
        self.jusqu = maintenant + REPIT_MS;
        true
    }
    pub fn accorde(&mut self) { *self = Self::neuf(); }
    pub fn libre(&self, maintenant: u64) -> bool { maintenant >= self.jusqu }
}

pub fn touche_du_pave(c: Cadre, i: usize) -> Cadre {
    Cadre { x: c.x + 18 + i as i32 * 43, y: c.y + c.h - 16 - BOUTON.1, w: 37, h: BOUTON.1 }
}

pub fn annuler_code(c: Cadre) -> Cadre { Cadre { x: c.x + c.w - 18 - 96, y: c.y + 84, w: 96, h: BOUTON.1 } }

/// Un chiffre du clavier, rangee du haut ou pave, quelle que soit la disposition.
pub fn chiffre_du_clavier(code: u8, etendue: bool) -> Option<u8> {
    match (etendue, code) {
        (false, 0x02..=0x0b) => Some((code - 1) % 10),
        (false, 0x47..=0x49) => Some(code - 0x47 + 7),
        (false, 0x4b..=0x4d) => Some(code - 0x4b + 4),
        (false, 0x4f..=0x51) => Some(code - 0x4f + 1),
        (false, 0x52) => Some(0),
        _ => None,
    }
}
