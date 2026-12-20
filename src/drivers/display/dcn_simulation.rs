//! Simulateur hors materiel pour les commandes ATOM d'affichage.
//! Encodage AMD ATOM, amdgpu/atom.h (MIT). Aucune primitive MMIO.
//! Un registre non ecrit vaut zero. Ne jamais appliquer le journal comme
//! sequence de programmation : les reponses de la puce ne sont pas simulees.
use super::alloc;
use super::{entier, mot, table};
use alloc::vec::Vec;

#[derive(Default)]
struct Machine {
    param: [u32; 32],
    fenetre: u32,
    attributs: u32,
    tampon: Vec<u32>,
    quotient: u32,
    reste: u32,
    decalage: u32,
    base: u32,
    donnees: usize,
    egal: bool,
    superieur: bool,
    ecritures: Vec<(u32, u32)>,
    lectures: Vec<u32>,
    etapes: u32,
    dernier: (usize, usize, u8),
}
struct Flux<'a> {
    b: &'a [u8],
    i: usize,
}
impl Flux<'_> {
    fn octet(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }
    fn court(&mut self) -> Option<usize> {
        let v = mot(self.b, self.i)?;
        self.i += 2;
        Some(v)
    }
    fn immediat(&mut self, a: u8) -> Option<u32> {
        match a {
            0 => {
                let v = entier(self.b, self.i)?;
                self.i += 4;
                Some(v as u32)
            }
            1..=3 => Some(self.court()? as u32),
            _ => Some(self.octet()? as u32),
        }
    }
    fn index(&mut self, genre: u8) -> Option<usize> {
        match genre {
            0 | 4 => self.court(),
            1..=3 => Some(self.octet()? as usize),
            _ => None,
        }
    }
}
const DEC: [u32; 8] = [0, 0, 8, 16, 0, 8, 16, 24];
const MASQUE: [u32; 8] = [u32::MAX, 65535, 65535, 65535, 255, 255, 255, 255];
fn extrait(v: u32, a: u8) -> u32 {
    (v >> DEC[a as usize]) & MASQUE[a as usize]
}
impl Machine {
    fn position(&self, i: usize) -> Option<usize> {
        (self.fenetre % 4 == 0).then_some(self.fenetre as usize / 4 + i)
    }
    fn lit(&mut self, b: &[u8], ps: usize, ws: &[u32], g: u8, i: usize) -> Option<u32> {
        Some(match g {
            0 => {
                let r = self.base.checked_add(i as u32)?;
                if !self.lectures.contains(&r) && self.lectures.len() < 64 {
                    self.lectures.push(r);
                }
                self.ecritures
                    .iter()
                    .rev()
                    .find(|e| e.0 == r)
                    .map_or(0, |e| e.1)
            }
            1 => *self.param.get(ps + i)?,
            2 => match i {
                64 => self.quotient,
                65 => self.reste,
                66 => self.donnees as u32,
                67 => self.decalage,
                68 => 1u32.checked_shl(self.decalage)?,
                69 => !1u32.checked_shl(self.decalage)?,
                70 => self.fenetre,
                71 => self.attributs,
                72 => self.base,
                _ => *ws.get(i)?,
            },
            3 => *self.tampon.get(self.position(i)?)?,
            4 => entier(b, self.donnees + i)? as u32,
            _ => return None,
        })
    }
    fn source(&mut self, b: &[u8], ps: usize, ws: &[u32], f: &mut Flux, attr: u8) -> Option<u32> {
        let g = attr & 7;
        let a = (attr >> 3) & 7;
        if g == 5 {
            return f.immediat(a);
        }
        Some(extrait(self.lit(b, ps, ws, g, f.index(g)?)?, a))
    }
    fn commande(&mut self, b: &[u8], id: usize, ps: usize, niveau: u8) -> Option<()> {
        if niveau >= 8 || ps >= 32 {
            return None;
        }
        if niveau == 0 {
            self.tampon.resize(5120, 0);
        }
        let c = table(b, 30, id).filter(|c| c.len() >= 6)?;
        let mut f = Flux { b: c, i: 6 };
        let mut ws = alloc::vec![0u32;*c.get(4)? as usize];
        let avance = (c[5] & 127) as usize / 4;
        loop {
            if self.etapes >= 4096 || f.i < 6 {
                return None;
            }
            self.etapes += 1;
            let debut = f.i;
            let op = f.octet()?;
            self.dernier = (id, debut, op);
            let groupe = match op {
                55 => {
                    if f.court()? != 0 {
                        return None;
                    }
                    continue;
                }
                58 => {
                    self.base = f.court()? as u32;
                    continue;
                }
                59 => {
                    let a = f.octet()?;
                    self.fenetre = self.source(b, ps, &ws, &mut f, a)?;
                    continue;
                }
                66 => {
                    let a = f.octet()?;
                    let x = self.source(b, ps, &ws, &mut f, a)?;
                    loop {
                        if mot(c, f.i)? == 0x5a5a {
                            f.i += 2;
                            break;
                        }
                        if f.octet()? != 0x63 {
                            return None;
                        }
                        let v = f.immediat((a >> 3) & 7)?;
                        let dest = f.court()?;
                        if x == v {
                            f.i = dest;
                            break;
                        }
                    }
                    continue;
                }
                67..=73 => {
                    let cible = f.court()?;
                    let saut = match op {
                        67 => true,
                        68 => self.egal,
                        69 => !self.egal && !self.superieur,
                        70 => self.superieur,
                        71 => !self.superieur,
                        72 => self.egal || self.superieur,
                        _ => !self.egal,
                    };
                    if saut {
                        f.i = cible;
                    }
                    continue;
                }
                80 | 81 | 98 => {
                    f.octet()?;
                    continue;
                }
                82 => {
                    let appel = f.octet()? as usize;
                    self.commande(b, appel, ps + avance, niveau + 1)?;
                    continue;
                }
                90 => continue,
                91 => return Some(()),
                102 => {
                    self.donnees = match f.octet()? {
                        0 => 0,
                        255 => c.as_ptr() as usize - b.as_ptr() as usize,
                        n => table(b, 32, n as usize)?.as_ptr() as usize - b.as_ptr() as usize,
                    };
                    continue;
                }
                1..=54 => op - (op - 1) % 6,
                60..=65 => 60,
                74..=79 => 74,
                84..=89 => 84,
                92..=97 => 92,
                103..=120 => op - (op - 103) % 6,
                _ => return None,
            };
            let genre = op - groupe;
            let a = f.octet()?;
            let src = (a >> 3) & 7;
            let dst = if matches!(groupe, 19 | 25 | 84) {
                src
            } else {
                match src {
                    0 => 0,
                    1..=3 => (1 + (a >> 6)) % 4,
                    _ => 4 + (a >> 6),
                }
            };
            let i = f.index(genre)?;
            let ancien = if groupe == 1 && dst == 0 {
                0
            } else {
                self.lit(b, ps, &ws, genre, i)?
            };
            let x = extrait(ancien, dst);
            let masque = if groupe == 92 { f.immediat(src)? } else { 0 };
            let y = match groupe {
                19 | 25 => f.octet()? as u32,
                84 => 0,
                _ => self.source(b, ps, &ws, &mut f, a)?,
            };
            let val = match groupe {
                1 => y,
                7 => x & y,
                13 => x | y,
                19 => x.checked_shl(y)?,
                25 => x.checked_shr(y)?,
                31 => {
                    self.quotient = x.wrapping_mul(y);
                    continue;
                }
                37 => {
                    self.quotient = x.checked_div(y)?;
                    self.reste = x % y;
                    continue;
                }
                43 => x.wrapping_add(y),
                49 => x.wrapping_sub(y),
                60 => {
                    self.egal = x == y;
                    self.superieur = x > y;
                    continue;
                }
                74 => {
                    self.egal = x & y == 0;
                    continue;
                }
                84 => 0,
                92 => (x & masque) | y,
                103 => x ^ y,
                109 => extrait(ancien.checked_shl(y)?, dst),
                115 => extrait(ancien.checked_shr(y)?, dst),
                _ => return None,
            };
            let s = DEC[dst as usize];
            let m = MASQUE[dst as usize];
            let v = (ancien & !(m << s)) | ((val & m) << s);
            match genre {
                0 => {
                    if self.ecritures.len() >= 128 {
                        return None;
                    }
                    self.ecritures.push((self.base.checked_add(i as u32)?, v));
                }
                3 => {
                    let pos = self.position(i)?;
                    *self.tampon.get_mut(pos)? = v;
                }
                1 => *self.param.get_mut(ps + i)? = v,
                2 => match i {
                    64 => self.quotient = v,
                    65 => self.reste = v,
                    66 => self.donnees = v as usize,
                    67 => self.decalage = v,
                    68 | 69 => (),
                    70 => self.fenetre = v,
                    71 => self.attributs = v,
                    72 => self.base = v,
                    _ => *ws.get_mut(i)? = v,
                },
                _ => return None,
            }
        }
    }
}
#[cfg(not(test))]
pub fn diagnostic(b: &[u8], khz: u32) {
    for (id, p) in [
        (12, [khz * 10, 0x02031e14, 0]),
        (76, [0x04030100, khz / 10, 0x0c0101]),
    ] {
        let mut m = Machine::default();
        m.param[..3].copy_from_slice(&p);
        let fin = m.commande(b, id, 0, 0).is_some();
        crate::serial_println!("BOUCHAUD_ATOM_SIM id={} fin={} etapes={} dernier={:?} lectures={:x?} ecritures={} debut={:x?}",id,fin,m.etapes,m.dernier,m.lectures,m.ecritures.len(),&m.ecritures[..m.ecritures.len().min(12)]);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn essai(code: &[u8]) -> (Machine, bool) {
        let mut b = [0u8; 256];
        b[0x48] = 80;
        b[84..88].copy_from_slice(b"ATOM");
        b[110] = 128;
        b[128] = 30;
        b[156] = 160;
        b[160] = 6 + code.len() as u8;
        b[164] = 4;
        b[166..166 + code.len()].copy_from_slice(code);
        let mut m = Machine::default();
        let ok = m.commande(&b, 12, 0, 0).is_some();
        (m, ok)
    }
    #[test]
    fn memoire_simulee() {
        let (m, ok) = essai(&[2, 5, 0, 1, 2, 3, 4, 2, 0x65, 0, 99, 1, 1, 12, 0, 0, 91]);
        assert!(ok);
        assert_eq!(m.ecritures, [(12, 0x04036301)]);
    }
    #[test]
    fn fenetre_privee() {
        let (m, ok) = essai(&[
            86, 0, 71, 59, 5, 4, 0, 0, 0, 4, 5, 1, 7, 0, 0, 0, 3, 3, 71, 1, 91,
        ]);
        assert!(ok);
        assert_eq!((m.attributs, m.tampon[2]), (7, 7));
        assert!(!essai(&[59, 5, 0, 80, 0, 0, 4, 5, 0, 1, 0, 0, 0, 91]).1);
    }
    #[test]
    fn refus() {
        for code in [
            &[67, 6, 0][..],
            &[82, 12],
            &[2, 5],
            &[255],
            &[3, 5, 63, 0, 0, 0, 0, 91],
        ] {
            assert!(!essai(code).1);
        }
    }
}
