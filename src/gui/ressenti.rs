//! Indice de fluidite RESSENTIE (BOUCHAUD_RESSENTI_V1).
//!
//! Compter les trames ne dit pas ce que l'oeil voit : le bureau en rendait cent
//! par seconde pendant que son fond restait fige sous la souris. Ce module suit
//! ce qui DOIT bouger, et le temps que met la main a se voir a l'ecran.
//!
//! ENTREE : chaque rapport de souris, chaque trame, et si le fond anime y a
//! avance. SORTIE : par demi-seconde, un indice de 0 a 100 et sa cause.
//!
//! - IMAGE : un trou est l'ecart entre deux avances de ce qui bouge. Sous une
//!   periode et demie il est invisible. Au-dela, le temps perdu compte, et
//!   compte davantage quand il dure : un gel de 150 ms choque plus que quinze
//!   retards de 10 ms. Trente images par seconde sur un ecran a cent valent
//!   environ 30 ; un gel de 100 ms en coute une trentaine.
//! - MAIN : l'age du plus vieux mouvement qu'une trame montre enfin. Gratuit
//!   jusqu'a 20 ms, deux points par milliseconde ensuite.
//!
//! L'indice est le PIRE des deux : une moyenne cacherait le defaut.
//!
//! Module pur ; `tools/gui/test_ressenti.rs`.

use core::sync::atomic::{AtomicU64, Ordering::{Acquire, Relaxed, Release}};

pub const FENETRE_NS: u64 = 500_000_000;
pub const GARDEES: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cause { #[default] Aucune, FondFige, Trames, Main }
impl Cause {
    pub fn nom(self) -> &'static str {
        match self { Cause::Aucune => "aucune", Cause::FondFige => "fond-fige", Cause::Trames => "trames", Cause::Main => "main" }
    }
}

/// Une demi-seconde vue par l'utilisateur.
#[derive(Clone, Copy, Debug, Default)]
pub struct Releve {
    pub t_ms: u64,
    pub indice: u8,
    pub cause: Cause,
    /// La souris bougeait-elle ?
    pub gestes: u32,
    pub trames: u32,
    /// Avances du fond ; `trou_us` : le plus long temps sans rien de neuf.
    pub avances: u32,
    pub trou_us: u32,
    /// Du rapport de la souris a la fin de la trame : moyenne et pire.
    pub main_us: u32,
    pub main_max_us: u32,
}

/// Un element qui devrait avancer a chaque trame.
#[derive(Clone, Copy, Default)]
struct Suivi { dernier: u64, perdu: u64, trou: u64, n: u32 }
impl Suivi {
    fn avance(&mut self, t: u64, periode: u64) {
        if self.dernier != 0 { self.compte(t.saturating_sub(self.dernier), periode); }
        self.dernier = t;
        self.n += 1;
    }
    fn compte(&mut self, trou: u64, periode: u64) {
        self.trou = self.trou.max(trou);
        if trou * 2 <= periode * 3 { return; }
        // Le temps perdu, alourdi au-dela de 50 ms.
        let perdu = trou - periode;
        self.perdu += perdu + perdu / 1000 * (trou.saturating_sub(50_000_000) / 1000) / 50_000 * 1000;
    }
    fn note(&self) -> u8 { 100 - (self.perdu.min(FENETRE_NS) * 100 / FENETRE_NS) as u8 }
}

pub struct Ressenti {
    debut: u64,
    fond: Suivi,
    trames: Suivi,
    gestes: u32,
    vus: u32,
    main_somme: u64,
    main_max: u64,
    main_notes: [u32; 8],
}

impl Ressenti {
    pub const fn neuf() -> Self {
        const S: Suivi = Suivi { dernier: 0, perdu: 0, trou: 0, n: 0 };
        Ressenti { debut: 0, fond: S, trames: S, gestes: 0, vus: 0, main_somme: 0, main_max: 0, main_notes: [0; 8] }
    }

    /// Une trame partie a `t`. `fond` : `Some(true)` s'il y a avance, `None`
    /// s'il n'a pas a bouger. `mouvement` : le plus vieux rapport de souris
    /// qu'elle montre ; elle est visible a `fin`.
    pub fn trame(&mut self, t: u64, fin: u64, periode: u64, fond: Option<bool>, mouvement: Option<u64>) {
        match fond {
            Some(true) => self.fond.avance(t, periode),
            Some(false) => {}
            None => self.fond.dernier = 0,
        }
        self.trames.n += 1;
        if let Some(m) = mouvement {
            // Entre deux trames d'un geste, quelque chose devait changer.
            self.trames.avance(t, periode);
            self.trames.n -= 1;
            let age = fin.saturating_sub(m);
            self.vus += 1;
            self.main_somme += age;
            self.main_max = self.main_max.max(age);
            self.main_notes[((age / 10_000_000) as usize).min(7)] += 1;
        } else {
            self.trames.dernier = 0;
        }
    }

    pub fn gestes(&mut self, n: u32) { self.gestes += n; }

    /// Ferme la demi-seconde si elle est finie. `fond` : doit-il bouger ?
    pub fn passe(&mut self, t: u64, periode: u64, fond: bool) -> Option<Releve> {
        if self.debut == 0 { self.debut = t; }
        if t.saturating_sub(self.debut) < FENETRE_NS { return None; }
        // Un gel encore ouvert compte dans la demi-seconde ou il dure.
        if fond && self.fond.dernier != 0 {
            let trou = t.saturating_sub(self.fond.dernier);
            if trou * 2 > periode * 3 { self.fond.compte(trou, periode); self.fond.dernier = t; }
        } else if !fond { self.fond.dernier = 0; }
        let retard = {
            // Le neuvieme decile, par tranches de 10 ms.
            let (mut reste, mut i) = (self.vus / 10, 7usize);
            while i > 0 && self.main_notes[i] <= reste { reste -= self.main_notes[i]; i -= 1; }
            i as u64 * 10 + 5
        };
        let main = if self.vus == 0 { 100 } else { 100 - (retard.saturating_sub(20) * 2).min(100) as u8 };
        let (f, i) = (self.fond.note(), self.trames.note());
        let indice = f.min(i).min(main);
        let cause = if indice >= 95 { Cause::Aucune } else if indice == i { Cause::Trames } else if indice == f { Cause::FondFige } else { Cause::Main };
        let r = Releve {
            t_ms: t / 1_000_000, indice, cause, gestes: self.gestes, trames: self.trames.n, avances: self.fond.n,
            trou_us: (self.fond.trou.max(self.trames.trou) / 1000) as u32,
            main_us: (self.main_somme / self.vus.max(1) as u64 / 1000) as u32, main_max_us: (self.main_max / 1000) as u32,
        };
        for s in [&mut self.fond, &mut self.trames] { *s = Suivi { dernier: s.dernier, ..Suivi::default() }; }
        (self.debut, self.gestes, self.vus, self.main_somme, self.main_max, self.main_notes) = (t, 0, 0, 0, 0, [0; 8]);
        Some(r)
    }
}

// Le bureau publie, le pilotage lit : sans verrou, un lecteur preempte
// retiendrait une trame.
static GARDES: [[AtomicU64; 4]; GARDEES] = [const { [const { AtomicU64::new(0) }; 4] }; GARDEES];
static PUBLIES: AtomicU64 = AtomicU64::new(0);

pub fn publie(r: &Releve) {
    let mots = [r.t_ms, r.indice as u64 | (r.cause as u64) << 8 | (r.gestes as u64) << 16,
        r.trames as u64 | (r.avances as u64) << 16 | (r.trou_us as u64) << 32, r.main_us as u64 | (r.main_max_us as u64) << 32];
    #[cfg(bureau_ring3)]
    crate::appel::ressenti(mots);
    garde(mots);
}

pub fn garde(mots: [u64; 4]) {
    let n = PUBLIES.load(Relaxed);
    for (g, m) in GARDES[n as usize % GARDEES].iter().zip(mots) { g.store(m, Relaxed); }
    PUBLIES.store(n + 1, Release);
}

/// Les releves a partir du numero `depuis`, et le numero du suivant.
pub fn depuis(depuis: u64) -> (u64, impl Iterator<Item = Releve>) {
    let n = PUBLIES.load(Acquire);
    // Le plus ancien peut etre en cours de remplacement.
    let debut = depuis.max(n.saturating_sub(GARDEES as u64 - 1)).min(n);
    (n, (debut..n).map(|i| {
        let [a, b, c, d] = core::array::from_fn(|k| GARDES[i as usize % GARDEES][k].load(Relaxed));
        Releve { t_ms: a, indice: b as u8, cause: [Cause::Aucune, Cause::FondFige, Cause::Trames, Cause::Main][(b >> 8 & 3) as usize],
            gestes: (b >> 16) as u32, trames: c as u16 as u32, avances: (c >> 16) as u16 as u32, trou_us: (c >> 32) as u32,
            main_us: d as u32, main_max_us: (d >> 32) as u32 }
    }))
}
