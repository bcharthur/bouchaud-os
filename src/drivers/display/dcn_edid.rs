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
        for p in b[38..54].chunks_exact(2) {
            m.standard(p);
        }
        for d in b[54..126].chunks_exact(18) {
            match &d[..4] {
                [0, 0, 0, 0xfd] => {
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

static MAX_1080:core::sync::atomic::AtomicU32=core::sync::atomic::AtomicU32::new(0);
pub fn max_1080_mhz()->u32 { MAX_1080.load(core::sync::atomic::Ordering::Relaxed) }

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
    MAX_1080.store(modes.as_ref().map_or(0, |m|m.meilleur_1080_mhz),core::sync::atomic::Ordering::Relaxed);
    let cible=modes.as_ref().and_then(|m|{
 let t=m.cent?;
 let otg=t.otg()?;
 let compatible=(m.limite_verticale==0||m.limite_verticale>=100)&&(m.tmds_mhz==0||t.khz<=1000*m.tmds_mhz);
 crate::serial_println!("BOUCHAUD_DCN_100 simulation=1 dtd={} khz={} tmds_mhz={} positif={:?} otg={:x?} limites_connues_respectees={}",t.dtd,t.khz,m.tmds_mhz,t.positif,otg,compatible);
 compatible.then_some(t.khz)
 });
    crate::drivers::dcn_atom::simuler(cible);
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
