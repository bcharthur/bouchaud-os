//! Le compte a rebours. PUR : l'heure (ms Unix) lui est donnee, rien n'est lu.

/// Vingt-quatre heures moins une minute.
const MAX: u32 = 86_340;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etat {
    Pret,
    /// Finira a cette heure : fermer l'application ne l'arrete pas.
    Court(u64),
    /// Ce qui reste, en ms.
    Pause(u64),
    /// A fini a cette heure.
    Fini(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compte {
    /// En secondes.
    pub duree: u32,
    pub etat: Etat,
    /// Ce que durera ce decompte-ci, reglages en route compris, en secondes.
    pub prevue: u32,
}

impl Compte {
    pub const fn neuf(duree: u32) -> Compte { Compte { duree, etat: Etat::Pret, prevue: duree } }

    /// Le bouton principal : lancer, suspendre, reprendre, recommencer.
    pub fn bascule(&mut self, maintenant: u64) {
        if matches!(self.etat, Etat::Pret | Etat::Fini(_)) { self.prevue = self.duree; }
        self.etat = match self.etat {
            Etat::Pret | Etat::Fini(_) => Etat::Court(maintenant + self.duree as u64 * 1000),
            Etat::Court(fin) => Etat::Pause(fin.saturating_sub(maintenant)),
            Etat::Pause(reste) => Etat::Court(maintenant + reste),
        };
    }
    pub fn remet(&mut self) { *self = Compte::neuf(self.duree); }

    /// Ajoute ou retire des minutes, y compris pendant qu'il court.
    pub fn regle(&mut self, minutes: i32, maintenant: u64) {
        let prevue = &mut self.prevue;
        let mut ms = |r: u64| {
            let n = (r as i64 + minutes as i64 * 60_000).clamp(1000, MAX as i64 * 1000);
            *prevue = (*prevue as i64 + (n - r as i64) / 1000).clamp(1, 2 * MAX as i64) as u32;
            n as u64
        };
        match &mut self.etat {
            Etat::Court(fin) => *fin = maintenant + ms(fin.saturating_sub(maintenant)),
            Etat::Pause(reste) => *reste = ms(*reste),
            Etat::Pret | Etat::Fini(_) => *self = Compte::neuf((self.duree as i64 + minutes as i64 * 60).clamp(60, MAX as i64) as u32),
        }
    }

    pub fn reste(&self, maintenant: u64) -> u64 {
        match self.etat {
            Etat::Pret => self.duree as u64 * 1000,
            Etat::Court(fin) => fin.saturating_sub(maintenant),
            Etat::Pause(reste) => reste,
            Etat::Fini(_) => 0,
        }
    }

    /// Vrai une seule fois : quand le temps vient de s'ecouler.
    pub fn sonne(&mut self, maintenant: u64) -> bool {
        match self.etat {
            Etat::Court(fin) if maintenant >= fin => { self.etat = Etat::Fini(fin); true }
            _ => false,
        }
    }

    pub fn range(&self) -> String {
        let (mot, n) = match self.etat { Etat::Pret => ("pret", 0), Etat::Court(n) => ("court", n), Etat::Pause(n) => ("pause", n), Etat::Fini(n) => ("fini", n) };
        if self.prevue == self.duree { format!("{} {mot} {n}", self.duree) } else { format!("{} {mot} {n} {}", self.duree, self.prevue) }
    }

    /// Ce que `range` a ecrit ; `None` si le fichier est abime ou absurde.
    pub fn relit(contenu: &[u8]) -> Option<Compte> {
        let mut m = std::str::from_utf8(contenu).ok()?.split_whitespace();
        let duree: u32 = m.next()?.parse().ok().filter(|d| (1..=MAX).contains(d))?;
        let (mot, n): (_, u64) = (m.next()?, m.next()?.parse().ok()?);
        let etat = match mot {
            "pret" => Etat::Pret,
            "court" => Etat::Court(n),
            "pause" if n <= MAX as u64 * 1000 => Etat::Pause(n),
            "fini" => Etat::Fini(n),
            _ => return None,
        };
        let prevue = m.next().map_or(Some(duree), |p| p.parse().ok().filter(|p| (1..=2 * MAX).contains(p)))?;
        Some(Compte { duree, etat, prevue })
    }
}

/// « 05:00 », « 1:02:03 ». Une seconde entamee se compte : on ne lit 00:00 qu'a la fin.
pub fn horloge(ms: u64) -> String {
    let s = ms.div_ceil(1000);
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

/// Ce que dit la sonnerie d'un compte de `duree` secondes.
pub fn annonce(duree: u32) -> String {
    if duree % 60 != 0 { return "Le temps est écoulé.".into(); }
    match duree / 60 { 1 => "La minute est écoulée.".into(), m => format!("Les {m} minutes sont écoulées.") }
}

/// « à l'instant », « il y a 3 min », « il y a 2 h ».
pub fn depuis(ms: u64) -> String {
    match ms / 60_000 { 0 => "à l'instant".into(), m @ 1..=59 => format!("il y a {m} min"), m => format!("il y a {} h", m / 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn il_court_se_suspend_reprend_et_sonne_une_fois() {
        let mut c = Compte::neuf(300);
        c.bascule(1000);
        assert_eq!((c.etat, c.reste(61_000)), (Etat::Court(301_000), 240_000));
        c.bascule(61_000);
        assert_eq!(c.reste(999_000), 240_000);
        c.bascule(1_000_000);
        assert!(!c.sonne(1_239_999));
        assert!(c.sonne(1_240_000) && !c.sonne(1_240_001));
        assert_eq!(c.reste(2_000_000), 0);
        c.bascule(2_000_000);
        assert_eq!(c.reste(2_000_000), 300_000);
    }

    #[test]
    fn le_reglage_reste_dans_ses_bornes() {
        let mut c = Compte::neuf(60);
        c.regle(-5, 0);
        assert_eq!(c.duree, 60);
        c.regle(100_000, 0);
        assert_eq!(c.duree, MAX);
        let mut c = Compte::neuf(60);
        c.bascule(0);
        c.regle(5, 30_000);
        assert_eq!((c.reste(30_000), c.duree), (330_000, 60));
        c.regle(-60, 30_000);
        assert_eq!(c.reste(30_000), 1000);
    }

    #[test]
    fn regle_en_route_il_annonce_ce_qui_s_est_ecoule() {
        let mut c = Compte::neuf(300);
        c.bascule(0);
        c.regle(5, 1500);
        assert_eq!((c.prevue, c.duree), (600, 300));
        c.bascule(10_000);
        c.regle(-1, 50_000);
        assert_eq!(annonce(c.prevue), "Les 9 minutes sont écoulées.");
        // Presque tout retire : il reste une seconde, apres dix.
        c.regle(-60, 60_000);
        assert_eq!(annonce(c.prevue), "Le temps est écoulé.");
        c.remet();
        c.bascule(70_000);
        assert_eq!(annonce(c.prevue), "Les 5 minutes sont écoulées.");
    }

    #[test]
    fn ferme_puis_rouvert_il_sait_ou_il_en_est() {
        for etat in [Etat::Pret, Etat::Court(1_767_000_000_000), Etat::Pause(1500), Etat::Fini(7)] {
            for prevue in [90, 390] {
                let c = Compte { duree: 90, etat, prevue };
                assert_eq!(Compte::relit(c.range().as_bytes()), Some(c));
            }
        }
        for abime in ["", "90", "90 court", "0 pret 0", "90 vole 1", "90 pret 0 x", "90 pret 0 0", "99999999 pret 0", "90 pause 999999999999", "\u{fffd}"] {
            assert_eq!(Compte::relit(abime.as_bytes()), None, "{abime}");
        }
    }

    #[test]
    fn ce_qui_se_lit() {
        assert_eq!([0, 1, 1000, 59_001, 300_000, 3_723_000].map(horloge), ["00:00", "00:01", "00:01", "01:00", "05:00", "1:02:03"]);
        assert_eq!([60, 300, 31].map(annonce), ["La minute est écoulée.", "Les 5 minutes sont écoulées.", "Le temps est écoulé."]);
        assert_eq!([0, 59_999, 60_000, 7_300_000].map(depuis), ["à l'instant", "à l'instant", "il y a 1 min", "il y a 2 h"]);
    }
}
