//! Un meme refus repete ne s'ecrit plus a chaque fois dans le journal.
//!
//! mGBA rouvre `/dev/input/event*` en boucle : 9 196 lignes `SECURITY-DENY`
//! identiques en une nuit, qui chassaient tout le reste du journal. Le refus,
//! le compteur et l'anneau d'audit ne changent pas ; seule l'ECRITURE se
//! rarefie : les premieres fois, puis a chaque doublement (`repete=N`).
//! Un refus different s'ecrit toujours. Module pur, teste sur l'hote.

const PLACES: usize = 64;
const TOUJOURS: u64 = 4;

#[derive(Clone, Copy)]
struct Place {
    cle: u64,
    fois: u64,
    age: u64,
}

pub struct Repetitions {
    places: [Place; PLACES],
    horloge: u64,
}

impl Repetitions {
    pub const fn new() -> Self {
        Self { places: [Place { cle: 0, fois: 0, age: 0 }; PLACES], horloge: 0 }
    }

    /// Note une occurrence ; rend son rang s'il faut l'ecrire.
    pub fn note(&mut self, cle: u64) -> Option<u64> {
        self.horloge += 1;
        let i = match self.places.iter().position(|p| p.fois > 0 && p.cle == cle) {
            Some(i) => i,
            None => {
                // La place la plus ancienne : au pire un refus oublie se reecrit.
                let mut i = 0;
                for j in 1..PLACES {
                    if self.places[j].age < self.places[i].age {
                        i = j;
                    }
                }
                self.places[i] = Place { cle, fois: 0, age: 0 };
                i
            }
        };
        let p = &mut self.places[i];
        p.fois = p.fois.saturating_add(1);
        p.age = self.horloge;
        (p.fois <= TOUJOURS || p.fois.is_power_of_two()).then_some(p.fois)
    }
}

/// Empreinte FNV-1a de tout ce que la ligne affiche, sauf son numero.
pub fn cle(pid: u32, uid: u32, operation: &str, detail: u64, chemin: &str, raison: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut mange = |octets: &[u8]| {
        for &o in octets {
            h = (h ^ o as u64).wrapping_mul(0x100_0000_01b3);
        }
        h = (h ^ 0xff).wrapping_mul(0x100_0000_01b3);
    };
    mange(&pid.to_le_bytes());
    mange(&uid.to_le_bytes());
    mange(operation.as_bytes());
    mange(&detail.to_le_bytes());
    mange(chemin.as_bytes());
    mange(raison.as_bytes());
    h
}
