//! Lecture E-DDC du moniteur relie au premier encodeur HDMI de Cezanne.
//! Registres AMD DCN 2.1, dcn_2_1_0_{offset,sh_mask}.h. Protocole de
//! transaction documente dans Linux AMD display/dc/dce/dce_i2c_hw.c (MIT).
//! Aucun changement de timing. La capacite annoncee et la mesure OTG restent
//! deux informations independantes.

// Timings progressifs uniquement. Le premier front de synchro ouvre le cycle OTG.
#[derive(Clone, Copy, Debug)]
struct Timing {
    khz: u32,
    h: [u32; 3],
    v: [u32; 3],
    positif: [bool; 2],
    dtd: bool,
}
impl Timing {
    fn axe(actif: u32, [total, avant, sync]: [u32; 3]) -> Option<[u32; 3]> {
        if avant == 0 || sync == 0 || total <= actif + avant + sync {
            return None;
        }
        Some([
            total - 1,
            ((total - actif - avant) << 16) | (total - avant),
            sync << 16,
        ])
    }
    fn otg(self) -> Option<[[u32; 3]; 2]> {
        Some([Self::axe(1920, self.h)?, Self::axe(1080, self.v)?])
    }
}
#[derive(Default, Debug)]
pub struct Modes {
    cent: Option<Timing>,
    tmds_mhz: u32,
    hdmi: bool,
    numerique: bool,
    profondeur: u8,
    horloge_max_mhz: u32,
    verticale_min: u16,
    horizontale_min: u16,
    horizontale_max: u16,
    pub hz120_1080: bool,
    pub hz120_720: bool,
    pub meilleur_1080_mhz: u32,
    pub limite_verticale: u16,
}

fn valide(b: &[u8; 128]) -> bool {
    b.iter().fold(0u8, |s, v| s.wrapping_add(*v)) == 0
}

impl Modes {
    fn standard(&mut self, p: &[u8]) {
        if p[0] == 1 || p[1] >> 6 != 3 {
            return;
        }
        let largeur = (p[0] as u32 + 31) * 8;
        let hz = (p[1] & 63) as u32 + 60;
        match largeur {
            1920 => {
                self.meilleur_1080_mhz = self.meilleur_1080_mhz.max(hz * 1000);
                self.hz120_1080 |= hz == 120;
            }
            1280 => self.hz120_720 |= hz == 120,
            _ => {}
        }
    }

    fn detail(&mut self, d: &[u8]) {
        let khz = u16::from_le_bytes([d[0], d[1]]) as u64 * 10;
        if khz == 0 || d[17] & 128 != 0 {
            return;
        }
        let actif = |i: usize| d[i] as u64 + ((d[i + 2] as u64 & 240) << 4);
        let total = |i: usize| actif(i) + d[i + 1] as u64 + ((d[i + 2] as u64 & 15) << 8);
        let (w, h) = (actif(2), actif(5));
        if !matches!((w, h), (1920, 1080) | (1280, 720)) {
            return;
        }
        let mhz = (khz * 1_000_000 / (total(2) * total(5))) as u32;
        if w == 1920
            && (99_800..=100_200).contains(&mhz)
            && d[17] & 0x78 == 0x18
            && d[15] == 0
            && d[16] == 0
        {
            let x = d[11] as u32;
            let t = Timing {
                khz: khz as u32,
                h: [
                    total(2) as u32,
                    d[8] as u32 + ((x >> 6) << 8),
                    d[9] as u32 + (((x >> 4) & 3) << 8),
                ],
                v: [
                    total(5) as u32,
                    (d[10] >> 4) as u32 + (((x >> 2) & 3) << 4),
                    (d[10] & 15) as u32 + ((x & 3) << 4),
                ],
                positif: [d[17] & 2 != 0, d[17] & 4 != 0],
                dtd: true,
            };
            if t.otg().is_some() {
                self.cent = Some(t)
            }
        }
        let cible = (119_800..=120_200).contains(&mhz);
        if w == 1920 {
            self.meilleur_1080_mhz = self.meilleur_1080_mhz.max(mhz);
            self.hz120_1080 |= cible;
        } else {
            self.hz120_720 |= cible;
        }
    }

    pub fn base(b: &[u8; 128]) -> Option<Self> {
        if b[..8] != [0, 255, 255, 255, 255, 255, 255, 0] || !valide(b) {
            return None;
        }
        let mut m = Self::default();
        m.numerique = b[20] & 0x80 != 0;
        if m.numerique && b[18] == 1 && b[19] >= 4 {
            m.profondeur = match (b[20] >> 4) & 7 {
                n @ 1..=6 => 4 + 2 * n,
                _ => 0,
            };
        }
        for p in b[38..54].chunks_exact(2) {
            m.standard(p);
        }
        for d in b[54..126].chunks_exact(18) {
            match &d[..4] {
                [0, 0, 0, 0xfd] => {
                    m.verticale_min = d[5] as u16 + if d[4] & 1 != 0 { 255 } else { 0 };
                    m.horizontale_min = d[7] as u16 + if d[4] & 4 != 0 { 255 } else { 0 };
                    m.horizontale_max = d[8] as u16 + if d[4] & 8 != 0 { 255 } else { 0 };
                    m.horloge_max_mhz = d[9] as u32 * 10;
                    m.limite_verticale = d[6] as u16 + if d[4] & 2 != 0 { 255 } else { 0 }
                }
                [0, 0, 0, 0xfa] => {
                    for p in d[5..17].chunks_exact(2) {
                        m.standard(p);
                    }
                }
                _ => m.detail(d),
            }
        }
        Some(m)
    }

    pub fn cta(&mut self, b: &[u8; 128]) -> bool {
        let fin = b[2] as usize;
        if !valide(b) || b[0] != 2 || b[1] < 3 || !(4..=127).contains(&fin) {
            return false;
        }
        let mut i = 4;
        let mut m = Self::default();
        while i < fin {
            let entete = b[i];
            i += 1;
            let prochain = i + (entete & 31) as usize;
            if prochain > fin {
                return false;
            }
            if entete >> 5 == 2 {
                for &v in &b[i..prochain] {
                    let vic = if (129..=192).contains(&v) { v & 127 } else { v };
                    let hz = match vic {
                        16 => 60,
                        31 => 50,
                        32 => 24,
                        33 => 25,
                        34 => 30,
                        64 => {
                            m.cent = Some(Timing {
                                khz: 297000,
                                h: [2640, 528, 44],
                                v: [1125, 4, 5],
                                positif: [true, true],
                                dtd: false,
                            });
                            100
                        }
                        63 => {
                            m.hz120_1080 = true;
                            120
                        }
                        47 => {
                            m.hz120_720 = true;
                            0
                        }
                        _ => 0,
                    };
                    m.meilleur_1080_mhz = m.meilleur_1080_mhz.max(hz * 1000);
                }
            }
            if entete >> 5 == 3 {
                let p = &b[i..prochain];
                m.hdmi |= matches!(p, [3, 12, 0, _, _, ..] | [216, 93, 196, _, _, _, _, ..]);
                let max = match p {
                    [3, 12, 0, _, _, _, n, ..] | [216, 93, 196, _, n, ..] => *n as u32 * 5,
                    _ => 0,
                };
                m.tmds_mhz = m.tmds_mhz.max(max);
            }
            i = prochain;
        }
        for d in b[fin..127].chunks_exact(18) {
            m.detail(d);
        }
        self.hdmi |= m.hdmi;
        self.tmds_mhz = self.tmds_mhz.max(m.tmds_mhz);
        if !self.cent.is_some_and(|t| t.dtd) {
            self.cent = m.cent.or(self.cent);
        }
        self.hz120_1080 |= m.hz120_1080;
        self.hz120_720 |= m.hz120_720;
        self.meilleur_1080_mhz = self.meilleur_1080_mhz.max(m.meilleur_1080_mhz);
        true
    }
}

// DIG0, RGB 4:4:4 standard. Le flux DVI ne transporte pas de deep color.
// HDMI_CONTROL et DIG_FE_CNTL : AMD dcn10_stream_encoder.c.
fn bpc(mode: u32, hdmi: u32, fe: u32) -> u32 {
    if fe & 0xf000_0000 != 0 || !matches!(mode, 2 | 3) || hdmi == u32::MAX {
        return 0;
    }
    if hdmi & (1 << 24) == 0 {
        return 8;
    }
    if mode != 3 {
        return 0;
    }
    match hdmi >> 28 & 3 {
        1 => 10,
        2 => 12,
        3 => 16,
        _ => 0,
    }
}
fn horloge_tmds(khz: u32, bpc: u32) -> Option<u32> {
    if !matches!(bpc, 8 | 10 | 12 | 16) {
        return None;
    }
    Some(khz.checked_mul(bpc)?.div_ceil(8))
}
impl Modes {
    fn controle(&self, complet: bool, mode: u32, bpc: u32) -> &'static str {
        let Some(t) = self.cent else {
            return "timing-absent";
        };
        if !complet || !self.numerique || t.otg().is_none() {
            return "edid-incomplet";
        }
        if self.verticale_min > 100
            || (self.limite_verticale != 0 && self.limite_verticale < 100)
            || t.khz < t.h[0] * self.horizontale_min as u32
            || (self.horizontale_max != 0 && t.khz > t.h[0] * self.horizontale_max as u32)
            || (self.horloge_max_mhz != 0 && t.khz > self.horloge_max_mhz * 1000)
        {
            return "hors-plage";
        }
        let Some(requis) = horloge_tmds(t.khz, bpc) else {
            return "format-inconnu";
        };
        // Le micrologiciel sort en DVI (2) ; la bascule passe le lien en HDMI,
        // ce que l'ecran doit donc declarer.
        if !matches!(mode, 2 | 3) || !self.hdmi {
            return "sortie-non-hdmi";
        }
        // Limite TMDS absente : ce n'est PAS une autorisation. Seul un timing
        // detaille par l'ecran lui-meme, sous l'horloge maximale que son
        // descripteur de plage declare, en tient lieu (Linux, lui, accepte
        // tout). Au-dela de 340 MHz il faudrait le brouillage HDMI 2.0.
        if self.tmds_mhz == 0 && !(t.dtd && self.horloge_max_mhz != 0 && requis <= 340_000) {
            return "tmds-non-atteste";
        }
        if self.tmds_mhz != 0 && requis > self.tmds_mhz * 1000 {
            return "tmds-insuffisant";
        }
        if bpc != 8 || (self.profondeur != 0 && self.profondeur < 8) {
            return "profondeur-non-validee";
        }
        "lien-a-qualifier"
    }
}

/// Le 1080p100 detaille par l'EDID, une fois tous les controles du lien
/// passes. Rien d'autre ne sera programme.
#[cfg(not(test))]
static CENT: crate::kernel::sync::SpinLock<Option<Timing>> = crate::kernel::sync::SpinLock::new(None);

#[cfg(not(test))]
pub fn mode_cent() -> Option<crate::drivers::dcn_mode::Mode> {
    let t = (*CENT.lock())?;
    Some(crate::drivers::dcn_mode::Mode { khz: t.khz, h: t.h, v: t.v, positif: t.positif })
}

static MAX_1080: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
pub fn max_1080_mhz() -> u32 {
    MAX_1080.load(core::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(test))]
pub fn sonde() {
    use crate::drivers::dcn_audio::Registres;
    use crate::kernel::timer::monotonic_ns;
    let Some(r) = Registres::ouvre() else { return };
    let lire = |o| r.lis(0x34c0, o);
    let ecrire = |o, v| r.ecris(0x34c0, o, v);
    // Uniquement DIG0 en DVI ou HDMI, DDC1 deja initialise par le GOP.
    if lire(0x20b0) & 1 == 0
        || !matches!((lire(0x20af) >> 16) & 7, 2 | 3)
        || lire(0x20af) >> 28 & 7 != 0
        || lire(0x1ea3) & 0x40 == 0
        || lire(0x1ea2) >> 16 == 0
    {
        return;
    }
    const CTRL: usize = 0x1e98;
    const ARB: usize = 0x1e99;
    const STAT: usize = 0x1e9b;
    const TX: usize = 0x1eae;
    const DATA: usize = 0x1eb2;
    let (ctrl, arb) = (lire(CTRL), lire(ARB));
    if ctrl & 15 != 0 || arb & 0x0330000c != 0 || lire(STAT) & 3 != 0 {
        return;
    }
    let (a, b) = (lire(TX), lire(TX + 1));
    ecrire(ARB, arb | 1 << 20);
    let bloc = |position: u32| -> Result<[u8; 128], u32> {
        ecrire(CTRL, 8);
        // Adresse EDID 0x50, position, redemarrage puis lecture de 128 octets.
        ecrire(TX, 0x11100);
        ecrire(TX + 1, 0x803101);
        ecrire(DATA, 0x8000a000);
        ecrire(DATA, position << 8);
        ecrire(DATA, 0xa100);
        ecrire(CTRL, 1 << 20);
        ecrire(CTRL, (1 << 20) | 1);
        let limite = monotonic_ns() + 60_000_000;
        loop {
            let s = lire(STAT);
            if s & 0xf1f0 != 0 || monotonic_ns() >= limite {
                return Err(s);
            }
            if s & 7 == 4 {
                break;
            }
            core::hint::spin_loop();
        }
        // Ne pas lire la FIFO hors transaction terminee.
        ecrire(DATA, 0x80030001);
        let mut d = [0u8; 128];
        for v in &mut d {
            let mot = lire(DATA);
            if mot == u32::MAX {
                return Err(mot);
            }
            *v = (mot >> 8) as u8;
        }
        Ok(d)
    };
    let base = bloc(0);
    let mut modes = base.as_ref().ok().and_then(Modes::base);
    let mut extension = false;
    if let (Ok(b), Some(m)) = (&base, &mut modes) {
        if b[126] > 0 {
            match bloc(128) {
                Ok(c) => extension = m.cta(&c),
                Err(s) => crate::serial_println!("BOUCHAUD_DDC extension_erreur={:#x}", s),
            }
        }
    }
    ecrire(CTRL, 8);
    ecrire(TX, a);
    ecrire(TX + 1, b);
    ecrire(CTRL, ctrl);
    ecrire(ARB, arb | 1 << 21);
    MAX_1080.store(
        modes.as_ref().map_or(0, |m| m.meilleur_1080_mhz),
        core::sync::atomic::Ordering::Relaxed,
    );
    if let (Ok(d), Some(m)) = (&base, &modes) {
        let complet = d[126] == 0 || (d[126] == 1 && extension);
        let be = lire(0x20af);
        let fe = lire(0x2068);
        let hdmi = lire(0x2071);
        let mode = (be >> 16) & 7;
        let profondeur = bpc(mode, hdmi, fe);
        let cible = m.cent;
        let khz = cible.map_or(0, |t| t.khz);
        let tmds = horloge_tmds(khz, profondeur).unwrap_or(0);
        let motif = m.controle(complet, mode, profondeur);
        *CENT.lock() = cible.filter(|_| motif == "lien-a-qualifier");
        let tables = crate::drivers::dcn_atom::tables_connues();
        crate::serial_println!("BOUCHAUD_DCN_LIEN dig=0 otg={} mode={} fe={:#x} hdmi={:#x} fmt0={:#x} bpc_lien={} bpc_edid={} hdmi_edid={} tmds_max_mhz={} pixel_max_mhz={} plage_h_khz={}-{} plage_v_hz={}-{} complet={} atom_connu={}",
        fe&7,mode,fe,hdmi,lire(0x1841),profondeur,m.profondeur,m.hdmi,m.tmds_mhz,m.horloge_max_mhz,m.horizontale_min,m.horizontale_max,m.verticale_min,m.limite_verticale,complet,tables);
        crate::serial_println!("BOUCHAUD_DCN_MODE demande=1080p100 dtd={} pixel_khz={} tmds_requis_khz={} h={:?} v={:?} polarites={:?} validation={} applique=0",
        cible.is_some_and(|t|t.dtd),khz,tmds,cible.map(|t|t.h),cible.map(|t|t.v),cible.map(|t|t.positif),motif);
    }
    match (base,modes) {
        (Ok(d),Some(m))=>crate::serial_println!("BOUCHAUD_DDC edid=ok extensions={} cta={} max_1080_millihz={} p1080_120={} p720_120={} limite_verticale_hz={}",d[126],extension,m.meilleur_1080_mhz,m.hz120_1080,m.hz120_720,m.limite_verticale),
        (Err(s),_)=>crate::serial_println!("BOUCHAUD_DDC erreur={:#x}",s),
        _=>crate::serial_println!("BOUCHAUD_DDC edid=invalide"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn signe(b: &mut [u8; 128]) {
        b[127] = 0;
        b[127] = b.iter().fold(0u8, |s, v| s.wrapping_sub(*v));
    }
    #[test]
    fn refus_lien_ambigu() {
        assert_eq!(bpc(2, 0x10011, 0x01000000), 8);
        assert_eq!(bpc(3, 0x11000000, 0), 10);
        assert_eq!(horloge_tmds(228800, 10), Some(286000));
        assert_eq!(bpc(3, 0, 1 << 28), 0);
        let mut m = Modes {
            cent: Some(Timing {
                khz: 228800,
                h: [2080, 48, 32],
                v: [1100, 3, 5],
                positif: [true, false],
                dtd: true,
            }),
            numerique: true,
            hdmi: true,
            ..Default::default()
        };
        assert_eq!(m.controle(true, 5, 8), "sortie-non-hdmi");
        m.hdmi = false;
        assert_eq!(m.controle(true, 2, 8), "sortie-non-hdmi");
        m.hdmi = true;
        assert_eq!(m.controle(true, 3, 8), "tmds-non-atteste");
        // L'ecran du Trigkey : timing detaille, horloge maximale 250 MHz.
        m.horloge_max_mhz = 250;
        assert_eq!(m.controle(true, 2, 8), "lien-a-qualifier");
        m.horloge_max_mhz = 220;
        assert_eq!(m.controle(true, 2, 8), "hors-plage");
        // Un mode CTA sans timing detaille n'atteste rien.
        m.horloge_max_mhz = 250;
        m.cent.as_mut().unwrap().dtd = false;
        assert_eq!(m.controle(true, 2, 8), "tmds-non-atteste");
        m.cent.as_mut().unwrap().dtd = true;
        m.horloge_max_mhz = 0;
        m.tmds_mhz = 165;
        assert_eq!(m.controle(true, 3, 8), "tmds-insuffisant");
        m.tmds_mhz = 300;
        assert_eq!(m.controle(true, 3, 8), "lien-a-qualifier");
        assert_eq!(m.controle(false, 3, 8), "edid-incomplet");
        m.horizontale_max = 109;
        assert_eq!(m.controle(true, 3, 8), "hors-plage");
    }
    #[test]
    fn timings_cent() {
        let mut b = [0; 128];
        b[..14].copy_from_slice(&[2, 3, 14, 0, 0x41, 64, 0x67, 3, 12, 0, 0, 0, 0, 60]);
        signe(&mut b);
        let mut m = Modes::default();
        assert!(m.cta(&b));
        assert_eq!(m.tmds_mhz, 300);
        let attendu = [[2639, 0xc00840, 44 << 16], [1124, 0x290461, 5 << 16]];
        assert_eq!(m.cent.unwrap().otg(), Some(attendu));
        let mut d = [
            4, 116, 128, 208, 114, 56, 45, 64, 16, 44, 69, 128, 0, 0, 0, 0, 0, 30,
        ];
        let mut m = Modes::default();
        m.detail(&d);
        assert_eq!(m.cent.take().unwrap().otg(), Some(attendu));
        d[9] = 220;
        m.detail(&d);
        assert!(m.cent.is_none());
    }
    #[test]
    fn modes_cta() {
        let mut b = [0; 128];
        b[..8].copy_from_slice(&[2, 3, 8, 0, 0x43, 16, 191, 47]);
        signe(&mut b);
        let mut m = Modes::default();
        assert!(m.cta(&b));
        assert!(m.hz120_1080 && m.hz120_720);
        assert_eq!(m.meilleur_1080_mhz, 120000);
    }
    #[test]
    fn pas_de_faux_positif() {
        let mut b = [0; 128];
        b[..8].copy_from_slice(&[2, 3, 8, 0, 0x43, 16, 64, 47]);
        signe(&mut b);
        let mut m = Modes::default();
        assert!(m.cta(&b));
        assert!(!m.hz120_1080);
        b[6] = 63;
        assert!(!m.cta(&b));
        b[4] = 0x5f;
        signe(&mut b);
        assert!(!m.cta(&b));
        assert!(!m.hz120_1080);
    }
    #[test]
    fn mode_standard_et_limite() {
        let mut b = [0; 128];
        b[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        b[38..40].copy_from_slice(&[209, 252]);
        b[57] = 0xfd;
        b[60] = 144;
        signe(&mut b);
        let m = Modes::base(&b).unwrap();
        assert_eq!(m.limite_verticale, 144);
        assert!(m.hz120_1080);
        b[39] = 232;
        signe(&mut b);
        assert!(!Modes::base(&b).unwrap().hz120_1080);
    }
    #[test]
    fn detail_progressif() {
        let mut b = [0; 128];
        b[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        b[54..62].copy_from_slice(&[4, 116, 128, 24, 113, 56, 45, 64]);
        signe(&mut b);
        assert!(Modes::base(&b).unwrap().hz120_1080);
        b[71] = 128;
        signe(&mut b);
        assert!(!Modes::base(&b).unwrap().hz120_1080);
    }
}
