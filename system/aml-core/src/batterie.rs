//! Ce que disent `_BIF`/`_BIX` et `_BST` (ACPI 6.5, 10.2.2).

use crate::Valeur;

/// Une batterie, ou toutes celles de la machine reunies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Batterie {
    pub pourcent: u8,
    pub charge: bool,
    /// Le chargeur est branche.
    pub secteur: bool,
    /// Jusqu'a vide, ou jusqu'a pleine.
    pub minutes: Option<u32>,
}

/// Une batterie telle que la machine la mesure ; l'unite, mAh ou mWh, est la sienne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mesure { pub reste: u64, pub pleine: u64, debit: Option<u64>, charge: bool, vide: bool }

/// « Je ne sais pas », dans ces tables.
fn connu(v: Option<&Valeur>) -> Option<u64> { v?.entier().map(|n| n & 0xFFFF_FFFF).filter(|&n| n != 0xFFFF_FFFF) }

impl Mesure {
    /// `fiche` : `_BIX` (qui commence par une revision) ou `_BIF`.
    pub fn lis(fiche: &Valeur, etendue: bool, etat: &Valeur) -> Option<Mesure> {
        let (fiche, etat) = (fiche.liste()?, etat.liste()?);
        let d = etendue as usize;
        let prevue = connu(fiche.get(1 + d));
        let pleine = connu(fiche.get(2 + d)).filter(|&n| n > 0).or(prevue).filter(|&n| n > 0)?;
        let bits = connu(etat.first())?;
        Some(Mesure {
            // Une batterie usee garde parfois plus que sa derniere pleine charge.
            reste: connu(etat.get(2))?.min(pleine),
            pleine,
            // Certaines rendent un courant negatif sur seize bits.
            debit: connu(etat.get(1)).map(|n| if n > 0x7FFF && n <= 0xFFFF { 0x1_0000 - n } else { n }).filter(|&n| n > 0),
            charge: bits & 2 != 0,
            vide: bits & 1 != 0,
        })
    }
}

/// `secteur` : ce que dit le chargeur, s'il parle.
pub fn reunit(mesures: &[Mesure], secteur: Option<bool>) -> Option<Batterie> {
    let somme = |f: fn(&Mesure) -> u64| mesures.iter().map(f).sum::<u64>();
    let (reste, pleine) = (somme(|m| m.reste), somme(|m| m.pleine));
    if pleine == 0 { return None; }
    let charge = mesures.iter().any(|m| m.charge);
    let secteur = secteur.unwrap_or(!mesures.iter().any(|m| m.vide));
    let debit = mesures.iter().try_fold(0, |s, m| if m.charge || m.vide { Some(s + m.debit?) } else { Some(s) }).filter(|&d| d > 0);
    let minutes = |n: u64| debit.map(|d| n * 60 / d).filter(|&m| m < 100 * 60).map(|m| m as u32);
    Some(Batterie {
        pourcent: ((reste * 100 + pleine / 2) / pleine) as u8,
        charge,
        secteur,
        minutes: if charge { minutes(pleine - reste) } else if secteur { None } else { minutes(reste) },
    })
}

/// Quand prevenir. Une alerte par seuil et par decharge : brancher le chargeur
/// les rearme.
#[derive(Default)]
pub struct Alertes { dit: u8 }

impl Alertes {
    pub const SEUILS: [u8; 2] = [15, 5];
    /// Le seuil qui vient d'etre franchi.
    pub fn avance(&mut self, b: &Batterie) -> Option<u8> {
        if b.secteur { self.dit = 0; return None; }
        let rang = Self::SEUILS.iter().filter(|&&s| b.pourcent <= s).count() as u8;
        if rang <= self.dit { return None; }
        self.dit = rang;
        Some(Self::SEUILS[rang as usize - 1])
    }
}
