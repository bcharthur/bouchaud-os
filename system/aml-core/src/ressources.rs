//! Ce que rend `_CRS` : les ports, la memoire et le bus d'un appareil (ACPI 6.5, 6.4).

use alloc::{string::String, vec::Vec};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ressource {
    Port(u16),
    Memoire { base: u32, octets: u32 },
    /// `maitre` : le chemin du controleur.
    I2c { adresse: u16, vitesse: u32, maitre: String },
}

/// S'arrete a la premiere description abimee ; ce qui precede reste bon.
pub fn lis(mut r: &[u8]) -> Vec<Ressource> {
    let mut v = Vec::new();
    while let Some(suite) = une(r, &mut v) { r = suite; }
    v
}

fn une<'a>(r: &'a [u8], v: &mut Vec<Ressource>) -> Option<&'a [u8]> {
    let tete = *r.first()?;
    let mot = |o: &[u8], i: usize| Some(u16::from_le_bytes([*o.get(i)?, *o.get(i + 1)?]));
    let double = |o: &[u8], i: usize| Some(mot(o, i)? as u32 | (mot(o, i + 2)? as u32) << 16);
    let taille = if tete & 0x80 != 0 { 3 + mot(r, 1)? as usize } else { 1 + (tete & 7) as usize };
    let o = r.get(..taille)?;
    match tete {
        // Fin.
        0x78..=0x7F => return None,
        0x47 => v.push(Ressource::Port(mot(o, 2)?)),
        0x4B => v.push(Ressource::Port(mot(o, 1)?)),
        0x86 => v.push(Ressource::Memoire { base: double(o, 4)?, octets: double(o, 8)? }),
        // Bus serie, genre I2C.
        0x8E if o.get(5) == Some(&1) => {
            let nom = o.get(12 + mot(o, 10)? as usize..)?;
            let fin = nom.iter().position(|&b| b == 0).unwrap_or(nom.len());
            v.push(Ressource::I2c { vitesse: double(o, 12)?, adresse: mot(o, 16)?, maitre: nom[..fin].iter().map(|&b| b as char).collect() });
        }
        _ => {}
    }
    r.get(taille..)
}
