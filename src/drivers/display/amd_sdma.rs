//! BOUCHAUD_SDMA_V1 : le moteur de copie du GPU AMD (SDMA 4.1.2, Cezanne).
//!
//! Mise en marche, chaque attente bornee et chaque refus nomme :
//! 1. le SMU rallume le bloc, coupe par defaut (`PowerUpSdma`) ;
//! 2. le PSP, qui seul peut le faire, verifie et charge le microcode signe ;
//! 3. la MMHUB laisse le moteur adresser la VRAM directement ;
//! 4. un anneau de commandes, puis un remplissage et une copie relus au
//!    processeur, point par point.
//!
//! Sequence et registres : Linux v6.12, amdgpu (MIT) -- psp_v12_0.c,
//! amdgpu_psp.c, sdma_v4_0.c, mmhub_v1_0.c, smu_v12_0.c.
//! Microcode : linux-firmware `green_sardine_sdma.bin`, non modifie.

/// Remplit `octets` a `dst` avec `valeur`.
pub fn remplissage(dst: u64, octets: u32, valeur: u32) -> [u32; 5] {
    [11, dst as u32, (dst >> 32) as u32, valeur, octets - 1]
}
/// Copie lineaire, 4 Mio au plus.
pub fn copie(src: u64, dst: u64, octets: u32) -> [u32; 7] {
    [1, octets - 1, 0, src as u32, (src >> 32) as u32, dst as u32, (dst >> 32) as u32]
}
/// Ecrit `valeur` a `dst` une fois tout ce qui precede en memoire.
pub fn borne(dst: u64, valeur: u32) -> [u32; 4] {
    [5, dst as u32, (dst >> 32) as u32, valeur]
}

/// Le contenu utile d'un fichier de microcode amdgpu (en-tete commun).
pub fn microcode(f: &[u8]) -> Option<&[u8]> {
    let mot = |o: usize| f.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if mot(0)? != f.len() {
        return None;
    }
    let (taille, debut) = (mot(20)?, mot(24)?);
    f.get(debut..debut.checked_add(taille)?).filter(|c| !c.is_empty())
}

#[cfg(not(test))]
mod materiel {
    use super::*;
    use crate::arch::x86_64::pci;
    use crate::drivers::dcn_audio::Registres;
    use crate::kernel::sync::SleepMutex;
    use crate::kernel::timer::monotonic_ns;
    use core::fmt::Write;

    static MICROCODE: &[u8] = include_bytes!("../../assets/microcode/green_sardine_sdma.bin");

    // Index absolus : base du bloc (renoir_ip_offset.h) + registre.
    const MP0: usize = 0x16000;
    const PSP_COMMANDE: usize = MP0 + 0x80;
    const PSP_ECRITURE: usize = MP0 + 0x83;
    const PSP_BAS: usize = MP0 + 0x85;
    const PSP_VIVANT: usize = MP0 + 0x91;
    const SMU_MESSAGE: usize = 0x16282;
    const SMU_ARGUMENT: usize = 0x16292;
    const SMU_REPONSE: usize = 0x1629a;
    const MMHUB: usize = 0x1a000;
    const SDMA: usize = 0x1260;
    /// NBIO, HDP_MEM_COHERENCY_FLUSH_CNTL.
    const HDP_VIDANGE: usize = 0xd20 + 0xf7;
    /// HDP_READ_CACHE_INVALIDATE.
    const HDP_RELECTURE: usize = 0xf20 + 0xd1;

    // Memoire du pilote en VRAM, apres les surfaces de `dcn_echange`.
    const MC: u64 = 0xf4_0000_0000;
    const ZONE: u64 = 96 << 20;
    const PSP_ANNEAU: u64 = 0;
    const PSP_TAMPON: u64 = 0x1000;
    const PSP_BORNE: u64 = 0x2000;
    const FW: u64 = 0x1_0000;
    const ANNEAU: u64 = 0x2_0000;
    const RETOUR: u64 = 0x2_8000;
    const ESSAI: u64 = 0x10_0000;
    const OCTETS: u64 = 32 << 20;
    /// Memoire de confiance du PSP : 4 Mio, alignes sur 1 Mio.
    const TMR: u64 = 128 << 20;
    const TMR_OCTETS: u32 = 4 << 20;
    const ANNEAU_MOTS: u32 = 4096;

    #[derive(Default)]
    struct Etat {
        smu: bool,
        psp: bool,
        charge: bool,
        pret: bool,
        /// Position d'ecriture de l'anneau SDMA, en mots.
        ecrit: u32,
        borne: u32,
        borne_psp: u32,
        commandes: u64,
        octets: u64,
        remplissage_us: u64,
        copie_us: u64,
        processeur_us: u64,
        verdict: &'static str,
    }
    static ETAT: SleepMutex<Option<Etat>> = SleepMutex::new(None);

    #[derive(Clone, Copy)]
    struct Gpu {
        r: Registres,
        cpu: u64,
    }
    impl Gpu {
        fn lit(self, reg: usize) -> u32 { self.r.lis(0, reg) }
        fn ecrit(self, reg: usize, v: u32) { self.r.ecris(0, reg, v) }
        fn maj(self, reg: usize, masque: u32, v: u32) {
            self.ecrit(reg, self.lit(reg) & !masque | v & masque);
        }
        fn mem(self, o: u64) -> *mut u32 { (self.cpu + o) as *mut u32 }
        fn pose(self, o: u64, v: u32) { unsafe { core::ptr::write_volatile(self.mem(o), v) } }
        /// Les ecritures du processeur deviennent visibles des moteurs.
        fn vidange(self) {
            self.ecrit(HDP_VIDANGE, 0);
            self.lit(HDP_VIDANGE);
        }
        /// Les ecritures des moteurs deviennent visibles du processeur.
        fn relecture(self) {
            self.ecrit(HDP_RELECTURE, 1);
        }
        fn relit(self, o: u64) -> u32 { unsafe { core::ptr::read_volatile(self.mem(o)) } }
    }
    fn jusqua(ms: u64, mut vrai: impl FnMut() -> bool) -> bool {
        let fin = monotonic_ns() + ms * 1_000_000;
        loop {
            if vrai() { return true; }
            if monotonic_ns() > fin { return false; }
            core::hint::spin_loop();
        }
    }
    fn pause(ms: u64) { jusqua(ms, || false); }

    fn ouvre() -> Result<Gpu, &'static str> {
        let g = pci::find_display().filter(|g| (g.vendor, g.device) == (0x1002, 0x1638)).ok_or("puce-inconnue")?;
        let pci::Bar::Memoire64 { adresse, prefetch: true } = pci::bar_decode(&g, 0) else { return Err("bar0") };
        let r = Registres::ouvre().ok_or("bar5")?;
        if r.lis(0xd20, 0xc3) != 3072 || r.lis(0, MMHUB + 0x82c) & 0xffffff != (MC >> 24) as u32 {
            return Err("vram-inattendue");
        }
        // Non cachable : anneaux et bornes sont lus par les deux cotes.
        let cpu = crate::kernel::memory::mappe_mmio(adresse + ZONE, OCTETS).map_err(|_| "projection")? as u64;
        Ok(Gpu { r, cpu })
    }

    fn smu(g: Gpu, message: u32, argument: u32) -> Result<u32, &'static str> {
        if !jusqua(100, || g.lit(SMU_REPONSE) != 0) {
            return Err("smu-occupe");
        }
        g.ecrit(SMU_REPONSE, 0);
        g.ecrit(SMU_ARGUMENT, argument);
        g.ecrit(SMU_MESSAGE, message);
        if !jusqua(200, || g.lit(SMU_REPONSE) != 0) {
            return Err("smu-muet");
        }
        if g.lit(SMU_REPONSE) != 1 {
            return Err("smu-refus");
        }
        Ok(g.lit(SMU_ARGUMENT))
    }

    fn psp_anneau(g: Gpu) -> Result<(), &'static str> {
        if g.lit(PSP_VIVANT) == 0 {
            return Err("psp-absent");
        }
        if g.lit(PSP_COMMANDE) & 0x8000_ffff != 0x8000_0000 {
            return Err("psp-pas-pret");
        }
        for o in (0..0x3000).step_by(4) {
            g.pose(o, 0);
        }
        let a = MC + ZONE + PSP_ANNEAU;
        g.ecrit(PSP_BAS, a as u32);
        g.ecrit(PSP_BAS + 1, (a >> 32) as u32);
        g.ecrit(PSP_BAS + 2, 0x1000);
        // Type 2 : anneau du pilote (PSP_RING_TYPE__KM).
        g.ecrit(PSP_COMMANDE, 2 << 16);
        pause(20);
        if !jusqua(500, || g.lit(PSP_COMMANDE) & 0x8000_0000 != 0) {
            return Err("psp-muet");
        }
        if g.lit(PSP_COMMANDE) & 0xffff != 0 {
            return Err("psp-anneau-refuse");
        }
        Ok(())
    }

    /// Une commande `psp_gfx_cmd_resp` ; rend son mot d'etat.
    fn psp(g: Gpu, e: &mut Etat, id: u32, corps: &[u32]) -> Result<u32, &'static str> {
        for o in (0..1024).step_by(4) {
            g.pose(PSP_TAMPON + o, 0);
        }
        g.pose(PSP_TAMPON + 8, id);
        for (i, &v) in corps.iter().enumerate() {
            g.pose(PSP_TAMPON + 28 + 4 * i as u64, v);
        }
        e.borne_psp += 1;
        let position = g.lit(PSP_ECRITURE);
        // Trames de 64 octets, position en mots dans un anneau de 4 Kio.
        let trame = PSP_ANNEAU + (position % 1024) as u64 * 4;
        let (t, b) = (MC + ZONE + PSP_TAMPON, MC + ZONE + PSP_BORNE);
        let mots = [t as u32, (t >> 32) as u32, 0, b as u32, (b >> 32) as u32, e.borne_psp];
        for i in 0..16 {
            g.pose(trame + 4 * i as u64, mots.get(i).copied().unwrap_or(0));
        }
        // Relire attend que tout soit en memoire avant de prevenir le PSP.
        g.relit(trame + 20);
        g.vidange();
        g.ecrit(PSP_ECRITURE, (position + 16) % 1024);
        if !jusqua(2000, || { g.relecture(); g.relit(PSP_BORNE) == e.borne_psp }) {
            return Err("psp-commande-muette");
        }
        Ok(g.relit(PSP_TAMPON + 864))
    }

    fn charge(g: Gpu, e: &mut Etat) -> Result<(), &'static str> {
        let code = microcode(MICROCODE).ok_or("microcode-abime")?;
        if !e.psp {
            psp_anneau(g)?;
            e.psp = true;
            // Adresse vue de la puce, et adresse physique (decalage MMHUB).
            let (mc, phys) = (MC + TMR, ((g.lit(MMHUB + 0x817) as u64) << 24) + TMR);
            let etat = psp(g, e, 5, &[mc as u32, (mc >> 32) as u32, TMR_OCTETS, 2, phys as u32, (phys >> 32) as u32])?;
            crate::serial_println!("BOUCHAUD_SDMA psp_tmr etat={:#x} phys={:#x}", etat, phys);
        }
        for (i, m) in code.chunks(4).enumerate() {
            let mut b = [0u8; 4];
            b[..m.len()].copy_from_slice(m);
            g.pose(FW + 4 * i as u64, u32::from_le_bytes(b));
        }
        let a = MC + ZONE + FW;
        let etat = psp(g, e, 6, &[a as u32, (a >> 32) as u32, code.len() as u32, 9])?;
        crate::serial_println!("BOUCHAUD_SDMA psp_microcode etat={:#x} octets={}", etat, code.len());
        if etat != 0 {
            return Err("microcode-refuse");
        }
        e.charge = true;
        Ok(())
    }

    fn demarre(g: Gpu, e: &mut Etat) -> Result<(), &'static str> {
        // La VRAM entiere, adressee directement par les moteurs de la MMHUB.
        let (bas, haut) = (g.lit(MMHUB + 0x82c) & 0xffffff, g.lit(MMHUB + 0x82d) & 0xffffff);
        g.ecrit(MMHUB + 0x831, bas << 6);
        g.ecrit(MMHUB + 0x832, (haut + 1) << 6);
        g.maj(MMHUB + 0x833, 0x3879, 1 | 3 << 3 | 1 << 6 | 3 << 11 | 1 << 13);
        for (reg, masque, v) in [
            (0x1d, 0xfe93_1f07, 0x0283_1f07), (0x1b, u32::MAX, 0x3f00_0100),
            (0x1e, 0x0018_773f, 2), (0x1f, 0x0018_773f, 2),
            (0x87, 0xffff_fff7, 0x0040_3000), (0x1a, 0x003f_ff07, 0x4000_0051),
            (0x48, 0x3ff, 0x3e0), (0x3d, 0xfc00_0000, 0x03fb_e1fe),
        ] {
            // Comme `soc15_program_register_sequence` : hors du masque, l'ancien.
            let ancien = if masque == u32::MAX { 0 } else { g.lit(SDMA + reg) & !masque };
            g.ecrit(SDMA + reg, ancien | v & masque);
        }
        g.maj(SDMA + 0x2a, 1, 0);
        g.ecrit(SDMA + 0x21, 0);
        let a = MC + ZONE + ANNEAU;
        for i in 0..ANNEAU_MOTS as u64 {
            g.pose(ANNEAU + 4 * i, 0);
        }
        g.pose(RETOUR, 0);
        g.pose(RETOUR + 64, 0);
        // Taille : log2 des mots.
        g.maj(SDMA + 0x80, 0x7f, ANNEAU_MOTS.trailing_zeros() << 1);
        for o in 0x83..=0x86 {
            g.ecrit(SDMA + o, 0);
        }
        let retour = MC + ZONE + RETOUR;
        g.ecrit(SDMA + 0x88, (retour >> 32) as u32);
        g.ecrit(SDMA + 0x89, retour as u32);
        g.ecrit(SDMA + 0x81, (a >> 8) as u32);
        g.ecrit(SDMA + 0x82, (a >> 40) as u32);
        g.ecrit(SDMA + 0xb5, 1);
        g.maj(SDMA + 0x92, 1 << 28, 0);
        g.ecrit(SDMA + 0x85, 0);
        g.ecrit(SDMA + 0x86, 0);
        g.ecrit(SDMA + 0xb5, 0);
        g.maj(SDMA + 0x80, 1 | 1 << 12, 1 | 1 << 12);
        g.maj(SDMA + 0x8a, 1, 1);
        g.maj(SDMA + 0x1c, 2, 2);
        e.ecrit = 0;
        Ok(())
    }

    /// Pousse des mots, une borne, et attend. Rend la duree en microsecondes.
    fn soumet(g: Gpu, e: &mut Etat, paquets: &[&[u32]]) -> Result<u64, &'static str> {
        e.borne += 1;
        let b = borne(MC + ZONE + RETOUR + 64, e.borne);
        let mut p = e.ecrit;
        for &m in paquets.iter().copied().chain([&b[..]]).flatten() {
            g.pose(ANNEAU + 4 * (p % ANNEAU_MOTS) as u64, m);
            p += 1;
        }
        // Le moteur lit par lignes : finir la sienne avec des instructions vides.
        while p % 16 != 0 {
            g.pose(ANNEAU + 4 * (p % ANNEAU_MOTS) as u64, 0);
            p += 1;
        }
        g.relit(ANNEAU + 4 * ((p - 1) % ANNEAU_MOTS) as u64);
        g.vidange();
        e.ecrit = p;
        e.commandes += paquets.len() as u64;
        let t = monotonic_ns();
        g.ecrit(SDMA + 0x85, p << 2);
        g.ecrit(SDMA + 0x86, p >> 30);
        if !jusqua(500, || { g.relecture(); g.relit(RETOUR + 64) == e.borne }) {
            return Err("moteur-muet");
        }
        Ok((monotonic_ns() - t) / 1000)
    }

    /// Remplissage puis copie de 8 Mio, relus au processeur.
    fn prouve(g: Gpu, e: &mut Etat) -> Result<(), &'static str> {
        const N: u32 = 4 << 20;
        let (a, b) = (ESSAI, ESSAI + (12 << 20));
        let (ma, mb) = (MC + ZONE + a, MC + ZONE + b);
        // Un motif propre a chaque essai : une memoire restee d'avant ne
        // peut pas passer pour un resultat.
        let motif = 0xb0c4_0000 | (e.borne & 0xffff);
        for o in [0, N - 4, N, 2 * N - 4] {
            g.pose(b + o as u64, !motif);
        }
        e.remplissage_us = soumet(g, e, &[&remplissage(ma, N, motif), &remplissage(ma + N as u64, N, motif ^ 0xffff)])?;
        // Quelques points du processeur dans la source : la copie doit les rendre.
        for i in 0..512u64 {
            g.pose(a + i * 16_388, (i as u32).wrapping_mul(0x9e37_79b9));
        }
        g.relit(a + 511 * 16_388);
        e.copie_us = soumet(g, e, &[&copie(ma, mb, N), &copie(ma + N as u64, mb + N as u64, N)])?;
        e.octets += 4 * N as u64;
        for i in 0..512u64 {
            if g.relit(b + i * 16_388) != (i as u32).wrapping_mul(0x9e37_79b9) {
                return Err("copie-fausse");
            }
            let o = (i * 16_388 + 4) % (2 * N as u64 - 4) & !3;
            let attendu = if o < N as u64 { motif } else { motif ^ 0xffff };
            if o % 16_388 != 0 && g.relit(b + o) != attendu {
                return Err("remplissage-faux");
            }
        }
        for (o, v) in [(2 * N - 4, motif ^ 0xffff), (N - 4, motif)] {
            if g.relit(b + o as u64) != v {
                return Err("fin-fausse");
            }
        }
        Ok(())
    }

    fn joue(e: &mut Etat, etape: u8) -> Result<&'static str, &'static str> {
        let g = ouvre()?;
        if etape >= 1 && !e.smu {
            let version = smu(g, 2, 0)?;
            crate::serial_println!("BOUCHAUD_SDMA smu_version={:#x}", version);
            smu(g, 0xe, 0)?;
            e.smu = true;
        }
        if etape == 1 {
            return Ok("alimente");
        }
        if !e.charge {
            charge(g, e)?;
        }
        if etape == 2 {
            return Ok("microcode-charge");
        }
        if !e.pret {
            demarre(g, e)?;
        }
        prouve(g, e)?;
        e.pret = true;
        Ok("copie-prouvee")
    }

    /// Essai du labo. Etapes cumulees : 1 alimentation, 2 microcode, 3 anneau,
    /// remplissage et copie. Le chien de garde redemarre une machine figee.
    pub fn essaie(etape: u8) {
        let mut garde = ETAT.lock();
        let e = garde.get_or_insert_with(Etat::default);
        if !crate::platform::pc::chien_fch::arme(60) {
            e.verdict = "sans-chien-de-garde";
            return;
        }
        e.verdict = match joue(e, etape) { Ok(v) | Err(v) => v };
        crate::platform::pc::chien_fch::desarme();
        crate::serial_println!("BOUCHAUD_SDMA etape={} verdict={} remplissage_us={} copie_us={}", etape, e.verdict, e.remplissage_us, e.copie_us);
    }

    pub fn releve_json(t: &mut impl Write) {
        let mut garde = ETAT.lock();
        let e = garde.get_or_insert_with(|| Etat { verdict: "jamais-essaye", ..Etat::default() });
        let _ = write!(t, ",\"verdict\":\"{}\",\"smu\":{},\"psp\":{},\"microcode\":{},\"pret\":{},\"commandes\":{},\"octets\":{},\"remplissage_us\":{},\"copie_us\":{},\"processeur_us\":{}",
            e.verdict, e.smu, e.psp, e.charge, e.pret, e.commandes, e.octets, e.remplissage_us, e.copie_us, e.processeur_us);
        let Ok(g) = ouvre() else { return };
        for (nom, reg) in [("fb_bas", MMHUB + 0x82c), ("fb_haut", MMHUB + 0x82d), ("fb_decalage", MMHUB + 0x817),
            ("ouverture_bas", MMHUB + 0x831), ("ouverture_haut", MMHUB + 0x832), ("tlb", MMHUB + 0x833),
            ("defaut", MMHUB + 0x68b), ("defaut_adresse", MMHUB + 0x68c),
            ("psp_commande", PSP_COMMANDE), ("psp_ecriture", PSP_ECRITURE), ("smu_reponse", SMU_REPONSE)] {
            let _ = write!(t, ",\"{}\":\"{:#x}\"", nom, g.lit(reg));
        }
        // Eteint, le bloc ne repond pas : ne jamais l'interroger avant.
        if e.smu {
            for (nom, reg) in [("sdma_etat", 0x25), ("sdma_f32", 0x2a), ("sdma_cntl", 0x1c), ("sdma_somme", 0x29),
                ("sdma_rptr", 0x83), ("sdma_wptr", 0x85), ("sdma_rb", 0x80)] {
                let _ = write!(t, ",\"{}\":\"{:#x}\"", nom, g.lit(SDMA + reg));
            }
        }
    }
}
#[cfg(not(test))]
pub use materiel::{essaie, releve_json};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paquets() {
        assert_eq!(remplissage(0xf4_1234_5678, 4096, 7), [0xb, 0x1234_5678, 0xf4, 7, 4095]);
        assert_eq!(copie(0xf4_0000_1000, 0xf4_0200_0000, 64), [1, 63, 0, 0x1000, 0xf4, 0x0200_0000, 0xf4]);
        assert_eq!(borne(0xf4_0000_0040, 9), [5, 0x40, 0xf4, 9]);
    }

    #[test]
    fn microcode_livre_et_fichiers_abimes() {
        let f = std::fs::read("src/assets/microcode/green_sardine_sdma.bin").unwrap();
        assert_eq!(microcode(&f).unwrap().len(), 0x4300);
        assert!(microcode(&f[..f.len() - 1]).is_none());
        let mut g = f.clone();
        g[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(microcode(&g).is_none());
        assert!(microcode(&[]).is_none());
    }
}
