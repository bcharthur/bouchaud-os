//! Changement de mode natif du DCN 2.1 (BOUCHAUD_DCN_MODE_V1).
//!
//! Passe la sortie HDMI du Trigkey du mode du micrologiciel (1080p60, lien
//! DVI) au 1080p100 que l'ecran declare lui-meme dans son EDID, puis verifie
//! le resultat sur les compteurs du materiel. Ordre des operations de Linux
//! (`dcn20_hwseq.c`, `dcn10_optc.c`, `dcn10_stream_encoder.c`, MIT) :
//!
//!   lecture des surfaces coupee -> OTG arrete -> emetteur eteint -> PLL du
//!   PHY -> timings -> OTG relance -> encodeur en HDMI -> emetteur allume ->
//!   lecture des surfaces rendue -> mesure.
//!
//! TROIS FILETS. Une repetition a blanc (lectures reelles, ecritures en
//! memoire) doit aller au bout avant toute ecriture. Un controle rate rejoue
//! la meme sequence avec les valeurs du micrologiciel. Et une bascule reussie
//! doit etre CONFIRMEE : les compteurs prouvent que le GPU emet, pas que
//! l'ecran affiche. Sans confirmation, retour au mode d'origine.

#[cfg(not(test))]
extern crate alloc;

/// Un mode : horloge en kHz ; [total, porche avant, synchro] par axe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub khz: u32,
    pub h: [u32; 3],
    pub v: [u32; 3],
    pub positif: [bool; 2],
}

const LARGEUR: u32 = 1920;
const HAUTEUR: u32 = 1080;
/// Horloge de reference du DCHUB sur Renoir et Cezanne.
const REF_KHZ: u64 = 48_000;

impl Mode {
    pub fn mhz(&self) -> u64 {
        self.khz as u64 * 1_000_000 / (self.h[0] as u64 * self.v[0] as u64)
    }
}

// Registres du segment 2 (dcn_2_1_0_offset.h), pipe, OTG et DIG numero 0.
const VTG: usize = 0x0528;
const HUBP: usize = 0x05f3;
const OPTC: usize = 0x1aca;
const OTG_CONTROL: usize = 0x1b41;
const OTG_HORLOGE: usize = 0x1b86;
const DIG_FE: usize = 0x2068;
const DIG_FIFO: usize = 0x206e;
const DIG_BE: usize = 0x20af;
const DIG_EN: usize = 0x20b0;
const HPD: usize = 0x1f14;

/// Registres de timing et d'echeances, ecrits OTG arrete.
fn timings(m: &Mode, vstartup: u32) -> [(usize, u32); 17] {
    let ([ht, hf, hs], [vt, vf, vs]) = (m.h, m.v);
    let (hd, vd) = (ht - hf, vt - vf);
    let (hb, vb) = (hd - LARGEUR, vd - HAUTEUR);
    // Rapport horloge de reference / horloge pixel, en virgule fixe
    // (display_rq_dlg_calc_21.c, sans entrelacement ni memoire virtuelle).
    let ratio = |n: u64, bits: u32| ((REF_KHZ * n) << bits) / m.khz as u64;
    let polarite = |p: bool| !p as u32;
    let fp2 = vstartup.saturating_sub(vb + 1);
    [
        (0x1b2a, ht - 1),
        (0x1b2b, hb << 16 | hd),
        (0x1b2c, hs << 16),
        (0x1b2d, polarite(m.positif[0])),
        (0x1b2f, vt - 1),
        (0x1b30, vt - 1),
        (0x1b31, vt - 1),
        (0x1b36, vb << 16 | vd),
        (0x1b37, vs << 16),
        (0x1b38, polarite(m.positif[1])),
        (0x1b87, vstartup),
        (VTG, vd << 16 | fp2),
        // DLG : fin des suppressions, debut de trame, periodes en cycles.
        (0x0646, vb << 16 | ratio(hb as u64, 0) as u32),
        (0x0647, vd * 4),
        (0x0648, ratio(ht as u64, 8) as u32),
        (0x065f, ratio(1, 19) as u32),
        (0x1b33, 0),
    ]
}

/// Paquet AVI : RVB, 16/9, plage par defaut d'un mode informatique (pleine).
fn avi() -> [u32; 5] {
    let entete = [0x82u8, 2, 13];
    let corps = [0x10u8, 0x28, 0, 0, 0];
    let somme = entete.iter().chain(&corps).fold(0u8, |s, v| s.wrapping_sub(*v));
    [
        u32::from_le_bytes([0x82, 2, 13, 0]),
        u32::from_le_bytes([somme, corps[0], corps[1], corps[2]]),
        0,
        0,
        0,
    ]
}

/// Marge d'horloge d'affichage : le DISPCLK doit depasser l'horloge pixel.
fn dispclk_suffit(dispclk_khz: u32, pixel_khz: u32) -> bool {
    dispclk_khz as u64 * 100 >= pixel_khz as u64 * 105
}

/// La frequence mesuree est celle du mode, a 0,2 % pres.
fn frequence_tenue(mesuree_mhz: u64, m: &Mode) -> bool {
    mesuree_mhz.abs_diff(m.mhz()) * 500 <= m.mhz()
}

/// Parametres ATOM : (commande, trois mots). Structures v1.7, v1.5 et v1.6
/// d'atomfirmware.h ; emetteur A, encodeur 0, OTG 0, detection 1, HDMI A.
fn horloge(m: &Mode, mode_dig: u32) -> (usize, [u32; 3]) {
    (12, [m.khz * 10, 0x14 | 0x1e << 8 | mode_dig << 16, 0])
}
fn flux(m: &Mode, mode_dig: u32) -> (usize, [u32; 3]) {
    (4, [0x0f << 8 | mode_dig << 16 | 4 << 24, m.khz / 10, 2])
}
fn emetteur(m: &Mode, mode_dig: u32, action: u32) -> (usize, [u32; 3]) {
    (76, [action << 8 | mode_dig << 16 | 4 << 24, m.khz / 10, 0x000c_0101])
}

#[cfg(not(test))]
mod materiel {
    use super::*;
    use crate::drivers::dcn_atom::{self, exec};
    use crate::drivers::dcn_audio::{otg_affichant, Registres};
    use crate::drivers::dcn_cadence as cadence;
    use crate::kernel::sync::{SleepMutex, SpinLock};
    use crate::kernel::timer::monotonic_ns;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};

    const SEG: usize = 0x34c0;
    const DVI: u32 = 2;
    const HDMI: u32 = 3;
    const MS: u64 = 1_000_000;

    /// Registres remis tels quels au retour, en plus des timings.
    const SORTIE: [usize; 15] = [
        0x2071, 0x2075, 0x2076, 0x2078, 0x207b, 0x2086, 0x208c, 0x208d, 0x208e, 0x208f, 0x2090,
        0x2095, 0x20ab, 0x20e6, DIG_BE,
    ];

    struct Origine {
        mode: Mode,
        dig: u32,
        hubp: u32,
        otg: u32,
        timings: Vec<(usize, u32)>,
        sortie: Vec<(usize, u32)>,
    }

    struct Bascule {
        origine: Origine,
        mode: Mode,
        /// Echeance de confirmation ; `None` une fois confirmee.
        limite_ns: Option<u64>,
    }
    // Tenu pendant toute une bascule (~0,5 s) : un verrou qui dort.
    static BASCULE: SleepMutex<Option<Bascule>> = SleepMutex::new(None);

    // Demandes, servies par le seul fil compositeur.
    const RIEN: u8 = 0;
    const APPLIQUE: u8 = 1;
    const CONFIRME: u8 = 2;
    const RETABLIT: u8 = 3;
    const REPETE: u8 = 4;
    static DEMANDE: AtomicU8 = AtomicU8::new(RIEN);
    static DELAI_S: AtomicU32 = AtomicU32::new(15);
    static PIXEL_KHZ: AtomicU32 = AtomicU32::new(148_500);
    static VERDICT: SpinLock<&'static str> = SpinLock::new("aucune-demande");
    static MESURE_MHZ: AtomicU32 = AtomicU32::new(0);

    /// Reveil du a l'expiration d'une bascule non confirmee (0 : aucune).
    static LIMITE_NS: AtomicU64 = AtomicU64::new(0);
    pub fn echeance_ns() -> Option<u64> {
        Some(LIMITE_NS.load(Ordering::Relaxed)).filter(|&l| l != 0)
    }

    /// Horloge pixel de la sortie, pour la position du curseur materiel.
    /// L'ecran a-t-il manque de donnees depuis le dernier appel ? (HUBP, OPTC)
    pub fn releve_manques() -> Option<(bool, bool)> {
        let r = Registres::ouvre()?;
        let m = manques(r);
        efface_manques(r);
        Some(m)
    }
    /// Frequence mesuree a la derniere bascule, et l'ecran manque-t-il de
    /// donnees ? Lecture seule : les temoins restent leves.
    pub fn mesure_mhz() -> u32 {
        MESURE_MHZ.load(Ordering::Relaxed)
    }
    pub fn affame() -> bool {
        Registres::ouvre().is_some_and(|r| { let m = manques(r); m.0 || m.1 })
    }
    /// L'ecran attend d'etre confirme : secondes restantes.
    pub fn a_confirmer() -> Option<u64> {
        echeance_ns().map(|l| l.saturating_sub(monotonic_ns()).div_ceil(1_000_000_000))
    }
    /// Vitesse native de l'ecran proposee par le bureau : l'autre que
    /// l'actuelle, si le moniteur annonce les 100 Hz.
    pub fn alterne() -> bool {
        let action = if echeance_ns().is_some() {
            CONFIRME
        } else if pixel_khz() != 148_500 {
            RETABLIT
        } else if crate::drivers::dcn_edid::mode_cent().is_some() {
            APPLIQUE
        } else {
            return false;
        };
        demande(action, 15)
    }
    pub fn pixel_khz() -> u32 {
        PIXEL_KHZ.load(Ordering::Relaxed)
    }

    /// Depose une demande : 1 appliquer, 2 confirmer, 3 retablir, 4 repeter a
    /// blanc. Le compositeur la sert a son prochain tour.
    pub fn demande(action: u8, delai_s: u32) -> bool {
        if !(APPLIQUE..=REPETE).contains(&action) {
            return false;
        }
        if action == APPLIQUE {
            DELAI_S.store(delai_s.clamp(5, 3600), Ordering::Relaxed);
        }
        let ok = DEMANDE
            .compare_exchange(RIEN, action, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        crate::kernel::sync::reveil::INTERFACE
            .signale(crate::kernel::sync::reveil::Source::Explicite);
        ok
    }

    fn attend(us: u64) {
        let fin = monotonic_ns() + us * 1000;
        while monotonic_ns() < fin {
            core::hint::spin_loop();
        }
    }
    fn jusqua(ms: u64, mut vrai: impl FnMut() -> bool) -> bool {
        let fin = monotonic_ns() + ms * MS;
        loop {
            if vrai() {
                return true;
            }
            if monotonic_ns() > fin {
                return false;
            }
            attend(20);
        }
    }

    /// Acces reel, ou a blanc quand `ombre` retient les ecritures.
    struct Acces {
        r: Registres,
        ombre: Option<Vec<(u32, u32)>>,
        fin_ns: u64,
        interdit: u32,
        ecritures: u32,
    }
    impl Acces {
        fn neuf(r: Registres, blanc: bool) -> Self {
            Acces { r, ombre: blanc.then(Vec::new), fin_ns: 0, interdit: 0, ecritures: 0 }
        }
    }
    impl exec::Materiel for Acces {
        fn lit(&mut self, reg: u32) -> u32 {
            if let Some(v) = self.ombre.as_ref().and_then(|o| o.iter().rev().find(|e| e.0 == reg)) {
                return exec::reponse_phy(reg, v.1);
            }
            if !dcn_atom::registre_affichage(reg) {
                self.interdit = reg;
                return 0;
            }
            self.r.lis(0, reg as usize)
        }
        fn ecrit(&mut self, reg: u32, v: u32) -> bool {
            if self.interdit != 0 || !dcn_atom::registre_affichage(reg) {
                self.interdit = self.interdit.max(reg);
                return false;
            }
            self.ecritures += 1;
            match &mut self.ombre {
                Some(o) if o.len() < 4096 => o.push((reg, v)),
                Some(_) => return false,
                None => self.r.ecris(0, reg as usize, v),
            }
            true
        }
        fn attend_us(&mut self, us: u32) {
            if self.ombre.is_none() {
                attend(us as u64);
            }
        }
        fn expire(&mut self) -> bool {
            monotonic_ns() > self.fin_ns
        }
    }

    fn atom(a: &mut Acces, (id, p): (usize, [u32; 3])) -> Result<(), &'static str> {
        a.fin_ns = monotonic_ns() + 500 * MS;
        a.interdit = 0;
        let (fini, etapes, dernier) = dcn_atom::avec_rom(|rom| {
            let mut m = exec::Machine::neuve(a, &p);
            let fini = m.execute(rom, id).is_some();
            (fini, m.etapes, m.dernier)
        });
        if !fini || a.interdit != 0 {
            crate::serial_println!(
                "BOUCHAUD_DCN_MODE_ATOM commande={} blanc={} fini={} etapes={} dernier={:?} interdit={:#x}",
                id, a.ombre.is_some(), fini, etapes, dernier, a.interdit
            );
            return Err("commande-atom");
        }
        Ok(())
    }

    fn lis(r: Registres, o: usize) -> u32 {
        r.lis(SEG, o)
    }
    fn maj(r: Registres, o: usize, masque: u32, v: u32) {
        r.ecris(SEG, o, lis(r, o) & !masque | v & masque);
    }

    fn dispclk_khz(r: Registres) -> u32 {
        // CLK1_CLK0_CURRENT_CNT, en centaines de kHz (rn_clk_mgr.c).
        r.lis(0, 0x16e8a).saturating_mul(100)
    }

    /// La seule configuration que ce module sait piloter.
    fn conditions(r: Registres, m: &Mode) -> Result<(), &'static str> {
        let fe = lis(r, DIG_FE);
        if otg_affichant(r) != Some(0) || fe & 7 != 0 {
            return Err("sortie-inattendue");
        }
        if lis(r, DIG_EN) & 1 == 0 || lis(r, DIG_BE) >> 8 & 0x7f != 1 || lis(r, DIG_BE) >> 28 & 7 != 0 {
            return Err("encodeur-inattendu");
        }
        if !matches!(lis(r, DIG_BE) >> 16 & 7, DVI | HDMI) {
            return Err("lien-non-tmds");
        }
        if lis(r, HPD) & 2 == 0 {
            return Err("ecran-debranche");
        }
        // DMCUB actif : il possederait la programmation du lien.
        if lis(r, 0x32a0) >> 16 & 1 != 0 {
            return Err("dmcub-actif");
        }
        if (1..4).any(|i| r.lis_otg(i, OTG_CONTROL) & 1 != 0) {
            return Err("plusieurs-sorties");
        }
        if r.lis(0xc0, 0x80) & 0x13 != 0 {
            return Err("horloge-inattendue");
        }
        if crate::drivers::dcn_audio::son_ouvert() {
            return Err("son-hdmi-ouvert");
        }
        if !dcn_atom::tables_connues() {
            return Err("rom-inconnue");
        }
        if !dispclk_suffit(dispclk_khz(r), m.khz) {
            return Err("dispclk-insuffisant");
        }
        Ok(())
    }

    fn releve_origine(r: Registres) -> Origine {
        let h = lis(r, 0x1b2b);
        let v = lis(r, 0x1b36);
        let (ht, vt) = ((lis(r, 0x1b2a) & 0x7fff) + 1, (lis(r, 0x1b2f) & 0x7fff) + 1);
        let mode = Mode {
            // 148,5 MHz : exige par `prepare`, mesure par la cadence.
            khz: 148_500,
            h: [ht, ht - (h & 0x7fff), lis(r, 0x1b2c) >> 16],
            v: [vt, vt - (v & 0x7fff), lis(r, 0x1b37) >> 16],
            positif: [lis(r, 0x1b2d) & 1 == 0, lis(r, 0x1b38) & 1 == 0],
        };
        Origine {
            mode,
            dig: lis(r, DIG_BE) >> 16 & 7,
            hubp: lis(r, HUBP),
            otg: lis(r, OTG_CONTROL),
            timings: timings(&mode, 13).iter().map(|e| (e.0, lis(r, e.0))).collect(),
            sortie: SORTIE.iter().map(|&o| (o, lis(r, o))).collect(),
        }
    }

    /// Eteint la sortie : lecture de surface, OTG, emetteur. L'inverse est
    /// `programme`, qui repasse par ici.
    fn coupe(r: Registres, a: &mut Acces, m: &Mode, dig: u32) -> Result<(), &'static str> {
        let mut faute: Result<(), &'static str> = Ok(());
        let mut note = |e: Result<(), &'static str>| { if faute.is_ok() { faute = e; } };
        // 1. Plus de lecture de surface.
        maj(r, HUBP, 1 | 1 << 12, 1 | 1 << 12);
        if !jusqua(40, || lis(r, HUBP) & 2 != 0) {
            note(Err("hubp-occupe"));
        }
        // 2. OTG arrete en fin de trame, puis generateur vertical.
        maj(r, OTG_CONTROL, 0x301, 0x300);
        maj(r, VTG, 1 << 31, 0);
        if !jusqua(100, || lis(r, OTG_HORLOGE) >> 16 & 1 == 0) {
            note(Err("otg-ne-s-arrete-pas"));
        }
        // 3. Emetteur eteint.
        note(atom(a, emetteur(m, dig, 0)));
        faute
    }

    /// La sequence entiere. `origine` : valeurs a remettre au lieu de calculer.
    fn programme(r: Registres, ancien: &Mode, m: &Mode, dig: u32, origine: &Origine, retour: bool)
        -> Result<(), &'static str>
    {
        let mut a = Acces::neuf(r, false);
        let dig_avant = lis(r, DIG_BE) >> 16 & 7;
        // Aucune erreur ne coupe la sequence au milieu : on note la premiere
        // et on va jusqu'au bout, l'appelant decide du retour.
        let mut faute: Result<(), &'static str> = Ok(());
        let mut note = |e: Result<(), &'static str>| { if faute.is_ok() { faute = e; } };

        // 1 a 3. Plus d'image, plus de balayage, plus d'emetteur.
        let eteint_ns = monotonic_ns();
        note(coupe(r, &mut a, ancien, dig_avant));
        // PLL du PHY.
        note(atom(&mut a, horloge(m, dig)));
        // 4. Timings, OTG arrete.
        if retour {
            for &(o, v) in &origine.timings {
                r.ecris(SEG, o, if o == VTG { v & !(1 << 31) } else { v });
            }
        } else {
            for (o, v) in timings(m, 13) {
                r.ecris(SEG, o, v);
            }
        }
        // 5. OTG relance.
        maj(r, VTG, 1 << 31, 1 << 31);
        maj(r, OTG_CONTROL, 0x301, 0x301);
        if !jusqua(60, || lis(r, OTG_CONTROL) & cadence::OTG_ACTIF != 0) {
            note(Err("otg-ne-repart-pas"));
        }
        // 6. Encodeur.
        if retour {
            for &(o, v) in &origine.sortie {
                r.ecris(SEG, o, v);
            }
        } else {
            maj(r, DIG_BE, 7 << 16, dig << 16);
            note(atom(&mut a, flux(m, dig)));
            // Paquets HDMI v1, 24 bits, sans brouillage (moins de 340 MHz).
            maj(r, 0x2071, 0x3100_001f, 0x19);
            maj(r, 0x2075, 0x1031, 0x31);
            maj(r, 0x207b, 1, 0);
            maj(r, 0x20e6, 1, 1);
            maj(r, 0x20ab, 0xf002_0000, 0x0002_0000);
            for (i, v) in avi().iter().enumerate() {
                r.ecris(SEG, 0x208c + i, *v);
            }
            maj(r, 0x20e7, 4, 4);
            maj(r, 0x2095, 0x3f, 2);
            maj(r, 0x2078, 3, 3);
        }
        // 7. Emetteur allume.
        note(atom(&mut a, emetteur(m, dig, 1)));
        PIXEL_KHZ.store(m.khz, Ordering::Relaxed);
        // 8. Lecture des surfaces rendue.
        r.ecris(SEG, HUBP, origine.hubp & 0x0fff_ffff & !1);
        attend(40_000);
        efface_manques(r);
        // Chaque extinction laisse sa ligne : `images_avant=0` veut dire que
        // personne n'a vu le bureau disparaitre.
        crate::serial_println!("BOUCHAUD_ECRAN_COUPE cause={} duree_ms={} images_avant={}",
            if retour { "retour" } else { "mode" }, (monotonic_ns() - eteint_ns) / MS,
            crate::gui::mesures_sortie::reference::cumul().0);
        faute
    }

    /// Acquitte les temoins de sous-alimentation, puis les reprend a zero.
    fn efface_manques(r: Registres) {
        let h = lis(r, HUBP) & 0x0fff_ffff;
        r.ecris(SEG, HUBP, h | 1 << 31);
        r.ecris(SEG, HUBP, h);
        let o = lis(r, OPTC);
        r.ecris(SEG, OPTC, o | 1 << 12);
        r.ecris(SEG, OPTC, o & !(1 << 12));
    }
    fn manques(r: Registres) -> (bool, bool) {
        (lis(r, HUBP) >> 28 & 7 != 0, lis(r, OPTC) >> 10 & 1 != 0)
    }

    /// Frequence sur ~300 ms du compteur de trames de l'OTG.
    fn mesure(r: Registres) -> Option<u64> {
        let lit = || lis(r, cadence::OTG_STATUS_FRAME_COUNT) & cadence::MASQUE_COMPTEUR;
        let front = || {
            let depart = lit();
            let fin = monotonic_ns() + 50 * MS;
            loop {
                let c = lit();
                let t_ns = monotonic_ns();
                if c != depart {
                    return Some(cadence::Repere { trame: c, t_ns });
                }
                if t_ns > fin {
                    return None;
                }
            }
        };
        let a = front()?;
        attend(300_000);
        cadence::frequence_mhz(a, front()?)
    }

    fn verifie(r: Registres, m: &Mode) -> Result<(), &'static str> {
        let f = mesure(r).ok_or("compteur-arrete")?;
        MESURE_MHZ.store(f as u32, Ordering::Relaxed);
        let (hubp, optc) = manques(r);
        let fifo = lis(r, DIG_FIFO);
        crate::serial_println!(
            "BOUCHAUD_DCN_MODE_MESURE hz={}.{:03} attendu={}.{:03} hubp_vide={} optc_vide={} fifo={:#x} en={:#x} hpd={:#x} dispclk_khz={}",
            f / 1000, f % 1000, m.mhz() / 1000, m.mhz() % 1000, hubp, optc, fifo,
            lis(r, DIG_EN), lis(r, HPD), dispclk_khz(r)
        );
        if !frequence_tenue(f, m) {
            return Err("frequence-non-tenue");
        }
        if hubp || optc {
            return Err("surface-sous-alimentee");
        }
        if fifo >> 29 & 1 == 0 || fifo & 1 != 0 {
            return Err("fifo-non-calibree");
        }
        if lis(r, HPD) & 2 == 0 {
            return Err("ecran-perdu");
        }
        Ok(())
    }

    fn repete(r: Registres, avant: &Mode, m: &Mode, dig: u32) -> Result<u32, &'static str> {
        let mut a = Acces::neuf(r, true);
        // Les commandes trouveront l'OTG deja arrete, comme dans `programme`.
        exec::Materiel::ecrit(&mut a, (SEG + OTG_CONTROL) as u32, 0x8000_0300);
        for c in [emetteur(avant, dig, 0), horloge(m, HDMI), flux(m, HDMI), emetteur(m, HDMI, 1)] {
            atom(&mut a, c)?;
        }
        Ok(a.ecritures)
    }

    fn applique(r: Registres, garde: &mut Option<Bascule>, blanc: bool) -> Result<(), &'static str> {
        if garde.is_some() {
            return Err("deja-bascule");
        }
        let m = crate::drivers::dcn_edid::mode_cent().ok_or("mode-non-atteste")?;
        conditions(r, &m)?;
        let origine = releve_origine(r);
        if origine.mode.h[0] != 2200 || origine.mode.v[0] != 1125 {
            return Err("mode-d-origine-inconnu");
        }
        let n = repete(r, &origine.mode, &m, origine.dig)?;
        crate::serial_println!("BOUCHAUD_DCN_MODE_BLANC ecritures={} pixel_khz={} dispclk_khz={}", n, m.khz, dispclk_khz(r));
        if blanc {
            return Ok(());
        }
        let t0 = monotonic_ns();
        let etat = programme(r, &origine.mode, &m, HDMI, &origine, false).and_then(|_| verifie(r, &m));
        crate::serial_println!("BOUCHAUD_DCN_MODE_APPLIQUE verdict={} duree_ms={}", etat.err().unwrap_or("ok"), (monotonic_ns() - t0) / MS);
        let limite_ns = Some(monotonic_ns() + DELAI_S.load(Ordering::Relaxed) as u64 * 1_000 * MS);
        *garde = Some(Bascule { origine, mode: m, limite_ns });
        if etat.is_err() {
            retablit(r, garde);
        }
        etat
    }

    fn retablit(r: Registres, garde: &mut Option<Bascule>) -> bool {
        let Some(b) = garde.take() else { return false };
        let o = &b.origine;
        // Deux essais : le retour est le filet, il n'a pas droit a l'a-peu-pres.
        for essai in 0..2 {
            let etat = programme(r, &b.mode, &o.mode, o.dig, o, true).and_then(|_| verifie(r, &o.mode));
            maj(r, OTG_CONTROL, 0x300, o.otg);
            crate::serial_println!("BOUCHAUD_DCN_MODE_RETOUR essai={} verdict={}", essai, etat.err().unwrap_or("ok"));
            if etat.is_ok() {
                return true;
            }
        }
        false
    }

    /// BOUCHAUD_VEILLE_V1 : l'etat a remettre quand la sortie est eteinte dans
    /// le mode du micrologiciel. En 100 Hz, `BASCULE` le tient deja.
    static ENDORMIE: SleepMutex<Option<Origine>> = SleepMutex::new(None);

    /// Eteint la sortie video ; l'ecran, sans signal, se met en veille. Une
    /// erreur AVANT la coupure ne touche a rien : l'image reste seulement noire.
    pub fn eteint_sortie() -> Result<(), &'static str> {
        let garde = BASCULE.lock();
        let r = Registres::ouvre().ok_or("materiel-absent")?;
        if garde.as_ref().is_some_and(|b| b.limite_ns.is_some()) {
            return Err("mode-a-confirmer");
        }
        let origine = releve_origine(r);
        let mode = garde.as_ref().map_or(origine.mode, |b| b.mode);
        conditions(r, &mode)?;
        if garde.is_none() && (origine.mode.h[0] != 2200 || origine.mode.v[0] != 1125) {
            return Err("mode-d-origine-inconnu");
        }
        let dig = lis(r, DIG_BE) >> 16 & 7;
        let etat = coupe(r, &mut Acces::neuf(r, false), &mode, dig);
        crate::serial_println!("BOUCHAUD_ECRAN_VEILLE pixel_khz={} verdict={}", mode.khz, etat.err().unwrap_or("ok"));
        *ENDORMIE.lock() = Some(origine);
        Ok(())
    }

    /// Rallume la sortie dans le mode ou elle etait. Un ecran encore endormi
    /// peut ne pas repondre tout de suite : le signal est emis quand meme.
    pub fn rallume_sortie() -> Result<(), &'static str> {
        let mut garde = BASCULE.lock();
        let origine = ENDORMIE.lock().take().ok_or("sortie-allumee")?;
        let r = Registres::ouvre().ok_or("materiel-absent")?;
        let mut essaie = |mode: &Mode, dig: u32, o: &Origine, retour: bool| {
            let etat = programme(r, mode, mode, dig, o, retour).and_then(|_| verifie(r, mode));
            if retour { maj(r, OTG_CONTROL, 0x300, o.otg); }
            if etat == Err("ecran-perdu") { Ok(()) } else { etat }
        };
        let etat = match garde.as_ref() {
            Some(b) => essaie(&b.mode, HDMI, &b.origine, false),
            None => essaie(&origine.mode, origine.dig, &origine, true)
                .or_else(|_| essaie(&origine.mode, origine.dig, &origine, true)),
        };
        // Le 100 Hz ne revient pas : le mode du micrologiciel reste le filet.
        if etat.is_err() && garde.is_some() {
            retablit(r, &mut garde);
        }
        crate::drivers::dcn_echange::ecran_relance();
        crate::drivers::dcn_cadence::oublie();
        crate::drivers::dcn_cadence::amorce();
        etat
    }

    /// BOUCHAUD_ECRAN_NOIR_V1 : changer de mode eteint l'ecran une a deux
    /// secondes. Le bureau attend donc, derriere l'ecran de demarrage, que
    /// `graphismed` ait choisi le mode. Borne : sans service ni reponse, il
    /// parait dans le mode du micrologiciel.
    static ECRAN_CHOISI: AtomicBool = AtomicBool::new(false);
    const ATTENTE_CHOIX_NS: u64 = 1_500 * MS;

    pub fn laisse_paraitre() -> bool {
        ECRAN_CHOISI.store(true, Ordering::Release);
        true
    }

    /// Appele une fois par le fil du bureau, avant sa premiere image.
    pub fn avant_le_bureau() {
        if crate::drivers::dcn_edid::mode_cent().is_none() {
            return;
        }
        let debut = monotonic_ns();
        let choisi = loop {
            // Lu avant de servir : l'ordre de mode precede toujours le signal.
            let choisi = ECRAN_CHOISI.load(Ordering::Acquire);
            sert(monotonic_ns());
            if choisi || monotonic_ns() - debut > ATTENTE_CHOIX_NS {
                break choisi;
            }
            crate::kernel::task::sleep_ticks(1);
        };
        crate::serial_println!("BOUCHAUD_ECRAN_AVANT_BUREAU choisi={} attente_ms={} pixel_khz={}",
            choisi as u8, (monotonic_ns() - debut) / MS, pixel_khz());
    }

    /// Le delai de confirmation part du bureau visible, pas d'un ecran de
    /// verrouillage qui peut durer.
    pub fn delai_depuis_le_bureau() {
        if let Some(b) = BASCULE.lock().as_mut().filter(|b| b.limite_ns.is_some()) {
            let limite = monotonic_ns() + DELAI_S.load(Ordering::Relaxed) as u64 * 1_000 * MS;
            b.limite_ns = Some(limite);
            LIMITE_NS.store(limite, Ordering::Relaxed);
        }
    }

    /// Appele a chaque tour du compositeur, hors trame. `true` : la frequence
    /// de l'ecran a change, la cadence doit etre mesuree a nouveau.
    pub fn sert(maintenant_ns: u64) -> bool {
        let demande = DEMANDE.swap(RIEN, Ordering::AcqRel);
        let mut garde = BASCULE.lock();
        let echue = garde.as_ref().is_some_and(|b| b.limite_ns.is_some_and(|l| maintenant_ns > l));
        if demande == RIEN && !echue {
            return false;
        }
        let Some(r) = Registres::ouvre() else {
            *VERDICT.lock() = "materiel-absent";
            return false;
        };
        let (verdict, change) = match demande {
            CONFIRME => match garde.as_mut() {
                Some(b) => { b.limite_ns = None; ("confirme", false) }
                None => ("rien-a-confirmer", false),
            },
            APPLIQUE | REPETE => {
                let blanc = demande == REPETE;
                crate::drivers::dcn_curseur::cache();
                match applique(r, &mut garde, blanc) {
                    Ok(()) if blanc => ("repetition-ok", false),
                    Ok(()) => ("applique-a-confirmer", true),
                    Err(e) => (e, !blanc),
                }
            }
            _ if garde.is_none() => ("rien-a-retablir", false),
            _ => {
                crate::drivers::dcn_curseur::cache();
                if retablit(r, &mut garde) {
                    (if echue { "retabli-sans-confirmation" } else { "retabli" }, true)
                } else {
                    ("retour-en-echec", true)
                }
            }
        };
        if demande != CONFIRME {
            crate::drivers::dcn_echange::ecran_relance();
        }
        LIMITE_NS.store(garde.as_ref().and_then(|b| b.limite_ns).unwrap_or(0), Ordering::Relaxed);
        *VERDICT.lock() = verdict;
        crate::serial_println!("BOUCHAUD_DCN_MODE_VERDICT demande={} verdict={}", demande, verdict);
        change
    }

    pub fn releve_json(t: &mut impl core::fmt::Write) {
        let _ = write!(t, ",\"verdict\":\"{}\",\"mesure_millihz\":{},\"pixel_khz\":{}",
            *VERDICT.lock(), MESURE_MHZ.load(Ordering::Relaxed), pixel_khz());
        let (actif, attend) = match &*BASCULE.lock() {
            Some(b) => (true, b.limite_ns.map(|l| l.saturating_sub(monotonic_ns()) / 1_000_000_000)),
            None => (false, None),
        };
        let _ = write!(t, ",\"natif\":{},\"confirmation_s\":{}", actif, attend.map_or(-1, |s| s as i64));
        if let Some(r) = Registres::ouvre() {
            let (hubp, optc) = manques(r);
            let _ = write!(t, ",\"hubp_vide\":{},\"optc_vide\":{},\"trames_otg\":{},\"dispclk_khz\":{},\"t_us\":{}",
                hubp, optc, lis(r, cadence::OTG_STATUS_FRAME_COUNT) & cadence::MASQUE_COMPTEUR, dispclk_khz(r), monotonic_ns() / 1000);
        }
    }
}
#[cfg(not(test))]
pub use materiel::{a_confirmer, affame, alterne, avant_le_bureau, delai_depuis_le_bureau, eteint_sortie, laisse_paraitre, rallume_sortie, mesure_mhz, demande, echeance_ns, pixel_khz, releve_json, releve_manques, sert};

#[cfg(test)]
mod tests {
    use super::*;
    const CENT: Mode = Mode {
        khz: 228_800,
        h: [2080, 48, 32],
        v: [1100, 3, 5],
        positif: [true, false],
    };
    const GOP: Mode = Mode {
        khz: 148_500,
        h: [2200, 88, 44],
        v: [1125, 4, 5],
        positif: [true, true],
    };
    fn lit(t: &[(usize, u32)], r: usize) -> u32 {
        t.iter().find(|e| e.0 == r).unwrap().1
    }
    #[test]
    fn timings_du_micrologiciel_retrouves() {
        // Valeurs relevees sur le Trigkey en 1080p60 le 22 decembre 2026.
        let t = timings(&GOP, 13);
        for (r, v) in [(0x1b2a, 0x897), (0x1b2b, 0xc00840), (0x1b2c, 0x2c0000), (0x1b2d, 0),
            (0x1b2f, 0x464), (0x1b36, 0x290461), (0x1b37, 0x50000), (0x1b38, 0), (0x1b87, 13)] {
            assert_eq!(lit(&t, r), v, "{r:x}");
        }
    }
    #[test]
    fn cent_hertz() {
        assert_eq!(CENT.mhz(), 100_000);
        let t = timings(&CENT, 13);
        assert_eq!(lit(&t, 0x1b2a), 2079);
        assert_eq!(lit(&t, 0x1b2b), 112 << 16 | 2032);
        assert_eq!(lit(&t, 0x1b2f), 1099);
        assert_eq!(lit(&t, 0x1b36), 17 << 16 | 1097);
        assert_eq!(lit(&t, 0x1b38), 1);
        // 48 / 228,8 en 2^19, et la meme chose sur une ligne en 2^8.
        assert_eq!(lit(&t, 0x065f), 109_990);
        assert_eq!(lit(&t, 0x0648), 111_709);
        assert_eq!(lit(&t, 0x0647), 4388);
        assert_eq!(lit(&t, 0x0646), 17 << 16 | 23);
    }
    #[test]
    fn controles() {
        assert!(!dispclk_suffit(228_800, 228_800));
        assert!(dispclk_suffit(400_000, 228_800));
        assert!(frequence_tenue(100_100, &CENT));
        assert!(!frequence_tenue(99_000, &CENT));
        assert!(!frequence_tenue(60_002, &CENT));
    }
    #[test]
    fn paquet_avi_somme_nulle() {
        let p = avi();
        let s = p.iter().flat_map(|m| m.to_le_bytes()).fold(0u8, |s, v| s.wrapping_add(v));
        assert_eq!(s, 0);
    }
    #[test]
    fn parametres_atom() {
        assert_eq!(horloge(&CENT, 3), (12, [2_288_000, 0x0003_1e14, 0]));
        assert_eq!(emetteur(&CENT, 3, 1), (76, [0x0403_0100, 22_880, 0x000c_0101]));
        assert_eq!(flux(&CENT, 3), (4, [0x0403_0f00, 22_880, 2]));
    }
}
