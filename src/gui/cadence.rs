//! Cadence de composition a phase fixe.
//!
//! BOUCHAUD_ATELIER_CADENCE_PHASE_V1
//!
//! # Le defaut corrige
//!
//! Le bureau composait au plus une trame toutes les `PERIODE_TRAME_MS`
//! millisecondes ENTIERES, mesurees depuis le DEBUT de la trame precedente
//! (`derniere_trame = maintenant`). Trois consequences, chacune visible :
//!
//! * 16 ms n'est pas 60 Hz : la periode reelle est 16 ms plus le retard de
//!   reveil, arrondie a la milliseconde -- 58 a 62 trames par seconde selon
//!   la charge, jamais 60 stables ;
//! * chaque retard de reveil se REPORTE sur toutes les trames suivantes : la
//!   cadence derive au lieu de se rattraper ;
//! * l'echeance arrondie a la milliseconde reveille le bureau trop tot (il
//!   reboucle sans dormir) ou trop tard (la trame glisse d'un creneau).
//!
//! # Ce que fait ce module
//!
//! Il tient une grille de creneaux en NANOSECONDES : `prochain`, puis
//! `prochain + periode`, etc. Une trame composee dans son creneau fait avancer
//! la grille d'UNE periode, quel que soit le retard de reveil a l'interieur du
//! creneau : la cadence moyenne est exactement `1 / periode`, sans derive. Une
//! trame qui arrive apres un repos (rien a dessiner) recale la grille sur
//! l'instant present : la premiere trame apres une entree part tout de suite,
//! sans attendre un creneau herite d'il y a dix secondes.
//!
//! Il distingue enfin ce que l'ancien code confondait : une trame produite,
//! une trame EN RETARD (composee plus d'une demi-periode apres son creneau
//! alors qu'elle l'attendait) et les creneaux MANQUES (sautes entierement).
//! La frequence physique de l'ecran n'est pas connue sur le GOP : la periode
//! est donc une cadence de COMPOSITION, jamais annoncee comme un rafraichissement.
//!
//! Module pur : aucune I/O, aucun etat global. Teste sur l'hote par
//! `tools/gui/test-cadence.sh`.

/// Frequences de composition admises. Au-dela, le compositeur n'a aucun moyen
/// de presenter ; en deca, l'interaction n'est plus fluide.
pub const HZ_MIN: u32 = 30;
pub const HZ_MAX: u32 = 240;

/// Periode en nanosecondes d'une frequence en millihertz (60 Hz = 60_000).
/// Arrondie au plus proche : 60 Hz donne 16 666 667 ns, 120 Hz 8 333 333 ns.
pub const fn periode_ns_mhz(mhz: u64) -> u64 {
    if mhz == 0 {
        return 0;
    }
    (1_000_000_000_000 + mhz / 2) / mhz
}

/// Lit `BO_ATELIER_HZ=<n>` : une frequence entiere bornee, sinon `None`.
pub fn hz_depuis_texte(entree: &str) -> Option<u32> {
    let valeur = entree.strip_prefix("BO_ATELIER_HZ=")?;
    let hz: u32 = valeur.trim().parse().ok()?;
    (HZ_MIN..=HZ_MAX).contains(&hz).then_some(hz)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bilan {
    pub trames: u64,
    pub en_retard: u64,
    pub creneaux_manques: u64,
    pub retard_max_ns: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Cadence {
    periode_ns: u64,
    /// Debut du prochain creneau ; 0 : aucune trame encore, ou grille libre.
    prochain_ns: u64,
    bilan: Bilan,
}

impl Cadence {
    pub const fn neuve(periode_ns: u64) -> Self {
        Self { periode_ns, prochain_ns: 0, bilan: Bilan {
            trames: 0, en_retard: 0, creneaux_manques: 0, retard_max_ns: 0 } }
    }

    pub const fn periode_ns(&self) -> u64 { self.periode_ns }

    /// Change la periode (frequence d'ecran mesuree). La grille garde son
    /// prochain creneau ; les suivants suivent la nouvelle periode.
    pub fn regle_periode(&mut self, periode_ns: u64) {
        if periode_ns != 0 {
            self.periode_ns = periode_ns;
        }
    }

    /// Premier créneau après le front effectivement observé par le DCN.
    pub fn synchronise(&mut self, front_ns:u64, maintenant_ns:u64) {
        if front_ns==0 || maintenant_ns<front_ns || self.periode_ns==0 { return }
        let phase=(maintenant_ns-front_ns)%self.periode_ns;
        self.prochain_ns=maintenant_ns.saturating_add(self.periode_ns-phase);
    }

    /// Rattraper progressivement la derive de l'horloge sans sauter de
    /// creneau. Le front le plus proche de la grille peut etre celui d'avant.
    pub fn recale(&mut self, front: u64) {
        let p = self.periode_ns;
        if front == 0 || p < 16 || self.prochain_ns == 0 { return; }
        let ecart = front as i128 - self.prochain_ns as i128;
        let erreur = (ecart + (p / 2) as i128).rem_euclid(p as i128) - (p / 2) as i128;
        let limite = (p / 64) as i128;
        let pas = (erreur / 4).clamp(-limite, limite);
        self.prochain_ns = self.prochain_ns.saturating_add_signed(pas as i64);
    }

    pub const fn bilan(&self) -> Bilan { self.bilan }

    /// Une trame peut-elle partir a `t` ?
    pub fn due(&self, t_ns: u64) -> bool {
        self.prochain_ns == 0 || t_ns >= self.prochain_ns
    }

    /// Echeance a laquelle se reveiller pour la prochaine trame. `None` : une
    /// trame peut partir maintenant.
    pub fn echeance_ns(&self, t_ns: u64) -> Option<u64> {
        (!self.due(t_ns)).then_some(self.prochain_ns)
    }

    /// Une trame part a `t`. `attendait` : du travail attendait deja ce creneau
    /// (trame differee), et un retard est donc un vrai retard, pas un repos.
    pub fn note_trame(&mut self, t_ns: u64, attendait: bool) {
        self.bilan.trames += 1;
        let p = self.periode_ns.max(1);
        if self.prochain_ns == 0 || t_ns < self.prochain_ns {
            // Premiere trame, ou trame anticipee (ne devrait pas arriver :
            // `due` la refuse) : la grille part d'ici.
            self.prochain_ns = t_ns.saturating_add(p);
            return;
        }
        let retard = t_ns - self.prochain_ns;
        if attendait {
            self.bilan.retard_max_ns = self.bilan.retard_max_ns.max(retard);
            if retard > p / 2 {
                self.bilan.en_retard += 1;
            }
            self.bilan.creneaux_manques += retard / p;
        }
        if retard < p {
            // Dans son creneau : la grille avance d'une periode, sans derive.
            self.prochain_ns += p;
        } else {
            // Repos ou blocage : recaler sur maintenant plutot que de rafaler
            // les creneaux perdus.
            self.prochain_ns = t_ns.saturating_add(p);
        }
    }
}
