//! La police d'Atelier : les atlas que le noyau publie dans
//! `/usr/share/atelier` (BOUCHAUD_ATLAS_POLICE_V1). Memes glyphes, memes
//! avances et meme gras (chaque pixel double vers la droite) que le bureau.

use std::collections::HashMap;

/// Les corps publies par le bureau.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Corps { C12, C13, C14, C16 }

const TAILLES: [u32; 4] = [12, 13, 14, 16];

pub(crate) struct Glyphe {
    pub avance: i32,
    pub gauche: i32,
    pub haut: i32,
    pub largeur: usize,
    pub hauteur: usize,
    pub debut: usize,
}

#[derive(Default)]
pub(crate) struct Police {
    octets: Vec<u8>,
    pub ascendante: i32,
    glyphes: HashMap<char, Glyphe>,
}

impl Police {
    /// Lit un atlas ; `None` s'il est abime. Chaque borne est verifiee.
    fn lit(octets: Vec<u8>) -> Option<Police> {
        let u16a = |i: usize| octets.get(i..i + 2).map(|o| u16::from_le_bytes([o[0], o[1]]));
        let u32a = |i: usize| octets.get(i..i + 4).map(|o| u32::from_le_bytes([o[0], o[1], o[2], o[3]]));
        if octets.get(..4)? != b"BOGA" || u16a(4)? != 1 { return None; }
        let ascendante = u16a(8)? as i16 as i32;
        let mut glyphes = HashMap::new();
        for i in 0..u16a(10)? as usize {
            let e = 16 + i * 20;
            let g = Glyphe {
                avance: u16a(e + 4)? as i16 as i32,
                gauche: u16a(e + 6)? as i16 as i32,
                haut: u16a(e + 8)? as i16 as i32,
                largeur: u16a(e + 10)? as usize,
                hauteur: u16a(e + 12)? as usize,
                debut: u32a(e + 16)? as usize,
            };
            if g.debut.checked_add(g.largeur * g.hauteur)? > octets.len() { return None; }
            glyphes.insert(char::from_u32(u32a(e)?)?, g);
        }
        Some(Police { octets, ascendante, glyphes })
    }

    /// Le glyphe de `c`, ou « ? » s'il n'est pas publie.
    pub fn glyphe(&self, c: char) -> Option<&Glyphe> {
        self.glyphes.get(&c).or_else(|| self.glyphes.get(&'?'))
    }
    pub fn couverture(&self, g: &Glyphe) -> &[u8] {
        &self.octets[g.debut..g.debut + g.largeur * g.hauteur]
    }
}

/// Les corps charges. Un atlas absent ne dessine rien et ne casse rien.
pub struct Polices([Police; 4], Police);

impl Polices {
    pub fn charge() -> Polices {
        // `BO_ATLAS` : le banc hote n'a pas `/usr/share/atelier`.
        let dossier = std::env::var("BO_ATLAS").unwrap_or_else(|_| "/usr/share/atelier".into());
        let lit = |nom: String| std::fs::read(format!("{dossier}/{nom}.bin")).ok().and_then(Police::lit)
            .unwrap_or_else(|| { crate::journal(&format!("BO_POLICE_ABSENTE nom={nom}")); Police::default() });
        Polices(TAILLES.map(|px| lit(format!("glyphes-{px}"))), lit("mono-13".into()))
    }

    pub(crate) fn police(&self, c: Corps) -> &Police { &self.0[c as usize] }
    /// La chasse fixe, et ce qui remplace un caractere qu'elle n'a pas.
    pub(crate) fn mono(&self, c: char) -> (&Police, Option<&Glyphe>) {
        (&self.1, self.1.glyphes.get(&c).or_else(|| self.1.glyphes.get(&'\u{b7}')))
    }

    /// Largeur de `s`, en pixels.
    pub fn largeur(&self, s: &str, corps: Corps, gras: bool) -> i32 {
        let p = self.police(corps);
        s.chars().filter_map(|c| p.glyphe(c)).map(|g| g.avance).sum::<i32>() + gras as i32
    }

    /// `s` coupe pour tenir en `place` pixels, avec une ellipse.
    pub fn tient(&self, s: &str, place: i32, corps: Corps, gras: bool) -> String {
        if self.largeur(s, corps, gras) <= place { return s.into(); }
        let p = self.police(corps);
        let mut reste = place - self.largeur("\u{2026}", corps, gras);
        let mut court: String = s.chars().take_while(|&c| {
            reste -= p.glyphe(c).map_or(0, |g| g.avance);
            reste >= 0
        }).collect();
        court.push('\u{2026}');
        court
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Un atlas ou chaque glyphe avance de 7 et couvre 1 x 1.
    fn atlas() -> Vec<u8> {
        let codes: Vec<char> = (' '..='~').chain(['\u{2026}', '\u{e9}']).collect();
        let mut o = b"BOGA".to_vec();
        for n in [1u16, 12, 10, codes.len() as u16] { o.extend(n.to_le_bytes()); }
        o.extend([0; 4]);
        let base = 16 + codes.len() * 20;
        for (i, c) in codes.iter().enumerate() {
            o.extend((*c as u32).to_le_bytes());
            for n in [7u16, 0, 1, 1, 1, 0] { o.extend(n.to_le_bytes()); }
            o.extend(((base + i) as u32).to_le_bytes());
        }
        o.extend(vec![255u8; codes.len()]);
        o
    }
    pub fn polices() -> Polices { Polices([0; 4].map(|_| Police::lit(atlas()).unwrap()), Police::lit(atlas()).unwrap()) }

    #[test]
    fn un_texte_trop_long_est_coupe_dans_sa_place() {
        let p = polices();
        assert_eq!(p.largeur("abcd", Corps::C13, false), 28);
        assert_eq!(p.tient("abcd", 28, Corps::C13, false), "abcd");
        assert_eq!(p.tient("abcde", 28, Corps::C13, false), "abc\u{2026}");
        assert!(p.largeur(&p.tient("abcdefghij", 40, Corps::C13, false), Corps::C13, false) <= 40);
    }

    #[test]
    fn un_atlas_tronque_est_refuse() {
        let bon = atlas();
        for n in [0, 3, 15, 40, bon.len() - 1] {
            assert!(Police::lit(bon[..n].to_vec()).is_none(), "{n} octets");
        }
    }
}
