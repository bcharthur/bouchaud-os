//! Lecture E-DDC du moniteur relie au premier encodeur HDMI de Cezanne.
//! Registres AMD DCN 2.1, dcn_2_1_0_{offset,sh_mask}.h. Protocole de
//! transaction documente dans Linux AMD display/dc/dce/dce_i2c_hw.c (MIT).
//! Aucun changement de timing. La capacite annoncee et la mesure OTG restent
//! deux informations independantes.

#[derive(Default, Debug)]
pub struct Modes {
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
                        64 => 100,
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
            i = prochain;
        }
        for d in b[fin..127].chunks_exact(18) {
            m.detail(d);
        }
        self.hz120_1080 |= m.hz120_1080;
        self.hz120_720 |= m.hz120_720;
        self.meilleur_1080_mhz = self.meilleur_1080_mhz.max(m.meilleur_1080_mhz);
        true
    }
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
