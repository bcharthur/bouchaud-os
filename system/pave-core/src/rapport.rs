//! La description des rapports (HID 1.11, 6.2.2), et ce qu'on y cherche : les
//! doigts d'un pave de precision.

use alloc::vec::Vec;

const DOIGTS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quoi { Pose, Sur, Numero, X, Y, Nombre, Temps, Bouton }

#[derive(Clone, Copy, Debug)]
struct Champ { id: u8, bit: usize, bits: usize, quoi: Quoi, doigt: usize }

/// Un doigt, en unites du pave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contact { pub numero: u32, pub x: i32, pub y: i32 }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trame { pub contacts: Vec<Contact>, pub bouton: bool, pub temps: u32 }

pub struct Pave {
    champs: Vec<Champ>,
    numerote: bool,
    /// Rapport et place de l'octet « mode » : 3 fait du pave un pave de precision.
    pub mode: Option<(u8, usize, usize)>,
    /// Unites par centimetre.
    pub par_cm: (i32, i32),
    encours: Trame,
    attendus: usize,
}

#[derive(Clone, Copy, Default)]
struct Global { page: u32, min: i32, max: i32, phys_min: i32, phys_max: i32, exposant: i32, unite: u32, bits: usize, id: u8, fois: usize }

fn signe(o: &[u8]) -> i32 {
    match *o { [] => 0, [a] => a as i8 as i32, [a, b] => i16::from_le_bytes([a, b]) as i32, [a, b, c, d] => i32::from_le_bytes([a, b, c, d]), _ => 0 }
}

fn par_cm(g: &Global) -> i32 {
    let (l, p) = (g.max as i64 - g.min as i64, g.phys_max as i64 - g.phys_min as i64);
    // Longueurs en centimetres (0x11) ou en pouces (0x13), a une puissance de dix pres.
    let cent = match g.unite & 0xFF { 0x11 => 100, 0x13 => 254, _ => 0 };
    let dix = |n: i32| 10i64.pow(n.clamp(0, 5) as u32);
    let taille = p * cent * dix(g.exposant) / dix(-g.exposant);
    // Sans mesure croyable : un pave de dix centimetres.
    if (200..=3000).contains(&taille) { (l * 100 / taille).max(1) as i32 } else { (l / 10).max(1) as i32 }
}

impl Pave {
    /// `None` : cet appareil n'est pas un pave de precision.
    pub fn lis(description: &[u8]) -> Option<Pave> {
        let mut p = Pave { champs: Vec::new(), numerote: false, mode: None, par_cm: (1, 1), encours: Trame::default(), attendus: 0 };
        let mut g = Global::default();
        let mut piles: Vec<Global> = Vec::new();
        let mut usages: Vec<u32> = Vec::new();
        let mut plage = (0u32, 0u32);
        // Ouvertes : (usage, nombre de doigts deja vus en y entrant).
        let mut ouvertes: Vec<u32> = Vec::new();
        let mut doigts = 0usize;
        // Place suivante, par rapport d'entree et de fonction.
        let mut places = [[0usize; 256]; 2];
        let mut o = description;
        while let Some((&tete, suite)) = o.split_first() {
            if tete == 0xFE { o = suite.get(*suite.first()? as usize + 2..)?; continue; }
            let n = [0, 1, 2, 4][tete as usize & 3];
            let v = suite.get(..n)?;
            o = &suite[n..];
            let nu = v.iter().rev().fold(0u32, |s, &b| s << 8 | b as u32);
            match tete & 0xFC {
                0x04 => g.page = nu,
                0x14 => g.min = signe(v),
                0x24 => g.max = if g.min < 0 { signe(v) } else { nu as i32 },
                0x34 => g.phys_min = signe(v),
                0x44 => g.phys_max = if g.phys_min < 0 { signe(v) } else { nu as i32 },
                0x54 => g.exposant = { let e = (nu & 15) as i32; if e > 7 { e - 16 } else { e } },
                0x64 => g.unite = nu,
                0x74 => g.bits = nu as usize,
                0x84 => { g.id = nu as u8; p.numerote = true; }
                0x94 => g.fois = nu as usize,
                0xA4 => { if piles.len() > 16 { return None; } piles.push(g); }
                0xB4 => g = piles.pop()?,
                0x08 => if usages.len() < 256 { usages.push(if n == 4 { nu } else { g.page << 16 | nu }) },
                0x18 => plage.0 = if n == 4 { nu } else { g.page << 16 | nu },
                0x28 => {
                    plage.1 = if n == 4 { nu } else { g.page << 16 | nu };
                    for u in plage.0..=plage.1.min(plage.0.saturating_add(255)) { if usages.len() < 256 { usages.push(u); } }
                }
                0xA0 => {
                    if ouvertes.len() > 32 { return None; }
                    ouvertes.push(usages.first().copied().unwrap_or(0));
                    usages.clear();
                }
                0xC0 => { if ouvertes.pop()? == 0x0D_0022 { doigts += 1; } usages.clear(); }
                genre @ (0x80 | 0xB0) => {
                    let place = &mut places[(genre == 0xB0) as usize][g.id as usize];
                    let pave = ouvertes.first() == Some(&0x0D_0005);
                    let doigt = ouvertes.contains(&0x0D_0022);
                    if g.bits > 32 && g.fois > 0 && pave && nu & 1 == 0 && genre == 0x80 { return None; }
                    for i in 0..g.fois.min(4096) {
                        let u = usages.get(i).or(usages.last()).copied().unwrap_or(0);
                        if genre == 0xB0 {
                            if u == 0x0D_0052 { p.mode = Some((g.id, *place, g.bits)); }
                        } else if pave && nu & 1 == 0 && g.bits > 0 {
                            let quoi = match u {
                                0x0D_0042 if doigt => Some(Quoi::Pose),
                                0x0D_0047 if doigt => Some(Quoi::Sur),
                                0x0D_0051 if doigt => Some(Quoi::Numero),
                                0x01_0030 if doigt => { p.par_cm.0 = par_cm(&g); Some(Quoi::X) }
                                0x01_0031 if doigt => { p.par_cm.1 = par_cm(&g); Some(Quoi::Y) }
                                0x0D_0054 => Some(Quoi::Nombre),
                                0x0D_0056 => Some(Quoi::Temps),
                                0x09_0001 => Some(Quoi::Bouton),
                                _ => None,
                            };
                            if let Some(quoi) = quoi { if doigts < DOIGTS && p.champs.len() < 128 { p.champs.push(Champ { id: g.id, bit: *place, bits: g.bits, quoi, doigt: doigts }); } }
                        }
                        *place = place.checked_add(g.bits).filter(|&n| n <= 1 << 16)?;
                    }
                    usages.clear();
                }
                // Sortie, et le reste du local.
                0x90 => usages.clear(),
                _ => {}
            }
        }
        let a = |q| p.champs.iter().any(|c| c.quoi == q);
        (a(Quoi::X) && a(Quoi::Y) && a(Quoi::Pose)).then_some(p)
    }

    /// Le contenu du rapport de fonction qui met le pave en mode precision.
    pub fn ordre_precision(&self) -> Option<(u8, Vec<u8>)> {
        let (id, bit, bits) = self.mode?;
        if bit % 8 != 0 || bits != 8 || bit > 512 { return None; }
        let mut o = alloc::vec![0; bit / 8 + 1];
        o[bit / 8] = 3;
        Some((id, o))
    }

    /// Une trame, quand tous les doigts annonces sont arrives : un pave peut les
    /// dire en plusieurs rapports.
    pub fn decode(&mut self, rapport: &[u8]) -> Option<Trame> {
        let (id, o) = if self.numerote { let (&i, r) = rapport.split_first()?; (i, r) } else { (0, rapport) };
        let lit = |c: &Champ| (0..c.bits.min(32)).try_fold(0u32, |v, i| {
            let b = c.bit + i;
            Some(v | (*o.get(b / 8)? as u32 >> (b % 8) & 1) << i)
        });
        let mut vus = [(false, true, Contact::default()); DOIGTS];
        let (mut nombre, mut a_nombre, mut connu) = (0, false, false);
        for c in self.champs.iter().filter(|c| c.id == id) {
            let v = lit(c)?;
            connu = true;
            let d = &mut vus[c.doigt.min(DOIGTS - 1)];
            match c.quoi {
                Quoi::Pose => d.0 = v & 1 != 0,
                Quoi::Sur => d.1 = v & 1 != 0,
                Quoi::Numero => d.2.numero = v,
                Quoi::X => d.2.x = v as i32,
                Quoi::Y => d.2.y = v as i32,
                Quoi::Nombre => (nombre, a_nombre) = (v as usize, true),
                Quoi::Temps => self.encours.temps = v,
                Quoi::Bouton => self.encours.bouton = v != 0,
            }
        }
        if !connu { return None; }
        let doigts: Vec<usize> = self.champs.iter().filter(|c| c.id == id && c.quoi == Quoi::Pose).map(|c| c.doigt).collect();
        let par_rapport = doigts.len();
        if nombre > 0 || !a_nombre || self.attendus == 0 {
            self.encours.contacts.clear();
            self.attendus = if a_nombre { nombre.min(DOIGTS) } else { par_rapport };
        }
        self.encours.contacts.extend(doigts.iter().take(self.attendus).map(|&d| vus[d]).filter(|d| d.0 && d.1).map(|d| d.2));
        self.attendus = self.attendus.saturating_sub(par_rapport);
        (self.attendus == 0).then(|| self.encours.clone())
    }
}
