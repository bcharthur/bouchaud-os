//! Le controleur embarque (ACPI 6.5, chapitre 12) : la puce qui surveille la
//! batterie, le capot et les touches d'un portable.

/// Ses deux ports, et le temps qui passe.
pub trait Bus {
    fn etat(&mut self) -> u8;
    fn lit(&mut self) -> u8;
    fn ecrit(&mut self, v: u8);
    fn commande(&mut self, v: u8);
    /// Patiente avant le `n`-ieme essai ; faux quand il faut renoncer.
    fn patiente(&mut self, n: u32) -> bool;
}

/// Une reponse attend d'etre lue.
const SORTIE: u8 = 1;
/// Le dernier octet ecrit n'est pas encore pris.
const ENTREE: u8 = 2;
/// Il a quelque chose a dire.
const EVENEMENT: u8 = 0x20;

fn jusqu_a(b: &mut dyn Bus, bit: u8, leve: bool) -> Option<()> {
    let mut n = 0;
    while (b.etat() & bit != 0) != leve {
        if !b.patiente(n) { return None; }
        n += 1;
    }
    Some(())
}

fn ordonne(b: &mut dyn Bus, commande: u8, suite: &[u8]) -> Option<()> {
    jusqu_a(b, ENTREE, false)?;
    // Une vieille reponse ferait passer un octet pour un autre.
    if b.etat() & SORTIE != 0 { b.lit(); }
    b.commande(commande);
    for &o in suite { jusqu_a(b, ENTREE, false)?; b.ecrit(o); }
    jusqu_a(b, ENTREE, false)
}

pub fn lit(b: &mut dyn Bus, adresse: u8) -> Option<u8> {
    ordonne(b, 0x80, &[adresse])?;
    jusqu_a(b, SORTIE, true)?;
    Some(b.lit())
}

pub fn ecrit(b: &mut dyn Bus, adresse: u8, v: u8) -> Option<()> { ordonne(b, 0x81, &[adresse, v]) }

/// Ce qui vient d'arriver : le numero de la methode `_Qxx` a jouer.
pub fn evenement(b: &mut dyn Bus) -> Option<u8> {
    // Aucune puce au bout : tous les bits sont leves.
    let etat = b.etat();
    if etat == 0xFF || etat & EVENEMENT == 0 { return None; }
    ordonne(b, 0x84, &[])?;
    jusqu_a(b, SORTIE, true)?;
    Some(b.lit()).filter(|&n| n != 0)
}
