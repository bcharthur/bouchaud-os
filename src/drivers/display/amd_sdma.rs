//! BOUCHAUD_SDMA_V1 : le moteur de copie du GPU AMD (SDMA 4.1.2, Cezanne).
//!
//! Mise en marche, chaque attente bornee et chaque refus nomme :
//! 1. le SMU rallume le bloc, coupe par defaut (`PowerUpSdma`) ;
//! 2. le PSP, qui seul peut le faire, verifie et charge le microcode signe ;
//! 3. la MMHUB laisse le moteur adresser la VRAM directement ;
//! 4. un anneau de commandes, puis un remplissage et une copie relus au
//!    processeur, point par point ;
//! 5. une table GART rend la memoire ordinaire lisible, caches compris ;
//! 6. en service, le moteur porte les zones changees du bureau vers la
//!    surface libre, puis echange lui-meme la page affichee ;
//! 7. BOUCHAUD_COMPOSITION_DIRECTE_V1 : il lit aussi, en lecture seule, les
//!    pages des applications, et pose leurs pixels sans passer par le bureau.
//!
//! Sequence et registres : Linux v6.12, amdgpu (MIT) -- psp_v12_0.c,
//! amdgpu_psp.c, sdma_v4_0.c, mmhub_v1_0.c, smu_v12_0.c.
//! Microcode : `/lib/firmware/amdgpu/green_sardine_sdma.bin` (linux-firmware),
//! jamais versionne ; `tools/lab/prepare-firmware-wifi-bt.py` le depose dans
//! l'image. Absent, le bureau reste au processeur.

/// Remplit `octets` a `dst` avec `valeur`.
pub fn remplissage(dst: u64, octets: u32, valeur: u32) -> [u32; 5] {
    // Element de 32 bits ; le compte reste en octets, moins un.
    [11 | 2 << 30, dst as u32, (dst >> 32) as u32, valeur, octets - 1]
}
/// Copie lineaire, 4 Mio au plus.
pub fn copie(src: u64, dst: u64, octets: u32) -> [u32; 7] {
    [1, octets - 1, 0, src as u32, (src >> 32) as u32, dst as u32, (dst >> 32) as u32]
}
/// Ecrit `valeur` a `dst` une fois tout ce qui precede en memoire.
pub fn borne(dst: u64, valeur: u32) -> [u32; 4] {
    [5, dst as u32, (dst >> 32) as u32, valeur]
}

/// Rectangle de points de 32 bits entre deux images lineaires de `pas` points.
pub fn rectangle(src: u64, dst: u64, pas: u32, z: (u32, u32, u32, u32)) -> [u32; 13] {
    rectangle_de((src, pas, z.0, z.1), (dst, pas, z.0, z.1), (z.2 - z.0, z.3 - z.1))
}
/// Le meme entre deux images de pas et d'origines differents :
/// `(adresse, pas en points, x, y)`, puis `(largeur, hauteur)`.
pub fn rectangle_de(src: (u64, u32, u32, u32), dst: (u64, u32, u32, u32), t: (u32, u32)) -> [u32; 13] {
    let cote = |(a, pas, x, y): (u64, u32, u32, u32)|
        [a as u32, (a >> 32) as u32, x | y << 16, (pas - 1) << 13, pas * 1080 - 1];
    let (s, d) = (cote(src), cote(dst));
    [
        1 | 4 << 8 | 2 << 29,
        s[0], s[1], s[2], s[3], s[4],
        d[0], d[1], d[2], d[3], d[4],
        (t.0 - 1) | (t.1 - 1) << 16,
        0,
    ]
}
/// Ecriture d'un registre par le moteur, dans l'ordre des commandes.
pub fn registre(reg: u32, valeur: u32) -> [u32; 3] {
    [14 | 0xf << 28, reg, valeur]
}
/// Entree GART : page de memoire ordinaire, coherente avec les caches.
pub fn entree(phys: u64) -> u64 {
    // valide, systeme, espionnee, executable, lisible, inscriptible, MTYPE UC
    phys & 0x0000_ffff_ffff_f000 | 0x77 | 3 << 57
}
/// La meme, que le moteur ne peut QUE lire : une page d'application.
pub fn entree_lue(phys: u64) -> u64 {
    entree(phys) & !0x50
}
/// Projections d'applications a la fois : une de moins que `FENETRES_MAX`.
pub const PLACES: usize = 7;
/// Pages d'une projection : 16 Mio, deux tampons 1920 x 1080.
pub const PAGES_PAR_PLACE: usize = 4096;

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
    use crate::kernel::sync::{SleepMutex, SpinLock};
    use crate::kernel::timer::monotonic_ns;
    use crate::drivers::composition_gpu::{sources, R};
    use crate::drivers::virtio_gpu::CoucheGpu as Couche;
    use core::fmt::Write;
    use core::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::*};

    const MICROCODE: &str = "/lib/firmware/amdgpu/green_sardine_sdma.bin";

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
    const IMAGE: usize = 1920 * 1080;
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
    const TABLE: u64 = 0x3_0000;
    /// Bureau (8 Mio), comparaison (8 Mio), puis les applications.
    const PAGES: u64 = 4096 + (PLACES * PAGES_PAR_PLACE) as u64;
    /// Adresse, vue du moteur, de la memoire ordinaire projetee.
    const GART: u64 = 1 << 32;
    const APPLICATIONS: u64 = 16 << 20;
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
        anneau: Anneau,
        gart: bool,
        rectangle_us: u64,
        retour_us: u64,
        borne_psp: u32,
        commandes: u64,
        octets: u64,
        remplissage_us: u64,
        copie_us: u64,
        processeur_us: u64,
        verdict: &'static str,
        /// L'ecran a manque de donnees : avant l'etape, pendant.
        affame: [bool; 2],
    }
    #[derive(Default, Clone, Copy)]
    struct Anneau {
        ecrit: u64,
        borne: u32,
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
        let fichier = crate::drivers::iwx::pilote::lit_firmware(MICROCODE).ok_or("microcode-absent")?;
        let code = microcode(&fichier).filter(|c| c.len() as u64 <= ANNEAU - FW).ok_or("microcode-abime")?;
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
        e.anneau = Anneau::default();
        Ok(())
    }

    impl Anneau {
        /// Pousse des commandes et une borne, sans attendre.
        fn pousse<'a>(&mut self, g: Gpu, paquets: impl Iterator<Item = &'a [u32]>) {
            self.borne = self.borne.wrapping_add(1);
            let b = borne(MC + ZONE + RETOUR + 64, self.borne);
            let mut p = self.ecrit;
            let mut mot = |m: u32| {
                g.pose(ANNEAU + 4 * (p % ANNEAU_MOTS as u64), m);
                p += 1;
                p
            };
            for &m in paquets.flatten() {
                mot(m);
            }
            b.iter().for_each(|&m| { mot(m); });
            // Le moteur lit par lignes : finir la sienne avec des instructions vides.
            while mot(0) % 16 != 0 {}
            g.relit(ANNEAU + 4 * ((p - 1) % ANNEAU_MOTS as u64));
            g.vidange();
            self.ecrit = p;
            g.ecrit(SDMA + 0x85, (p << 2) as u32);
            g.ecrit(SDMA + 0x86, (p >> 30) as u32);
        }
        fn fini(&self, g: Gpu) -> bool {
            g.relecture();
            g.relit(RETOUR + 64) == self.borne
        }
    }

    /// Pousse, attend, et rend la duree en microsecondes.
    fn soumet(g: Gpu, e: &mut Etat, paquets: &[&[u32]]) -> Result<u64, &'static str> {
        let t = monotonic_ns();
        e.anneau.pousse(g, paquets.iter().copied());
        e.commandes += paquets.len() as u64;
        if !jusqua(500, || e.anneau.fini(g)) {
            return Err("moteur-muet");
        }
        Ok((monotonic_ns() - t) / 1000)
    }

    /// Table GART a un niveau : `octets` de memoire ordinaire contigue, vus
    /// a `GART + decalage`.
    fn projette(g: Gpu, decalage: u64, phys: u64, octets: u64, page: fn(u64) -> u64) {
        ecrit_table(g, decalage, (0..octets.div_ceil(4096)).map(|i| page(phys + i * 4096)));
    }
    fn ecrit_table(g: Gpu, decalage: u64, entrees: impl Iterator<Item = u64>) {
        for (i, v) in entrees.enumerate() {
            let o = TABLE + 8 * (decalage / 4096 + i as u64);
            g.pose(o, v as u32);
            g.pose(o + 4, (v >> 32) as u32);
        }
        g.relit(TABLE);
        g.vidange();
    }
    fn ouvre_gart(g: Gpu) -> Result<(), &'static str> {
        let table = (((g.lit(MMHUB + 0x817) as u64) << 24) + ZONE + TABLE) | 1;
        g.maj(MMHUB + 0x680, 0x03fc_0103, 3 | 1 << 19);
        g.maj(MMHUB + 0x681, 3, 3);
        g.ecrit(MMHUB + 0x682, 0x8010_0007 & !0x000f_803f | 9 | 6 << 15);
        g.ecrit(MMHUB + 0x697, 0xc1 & !0xc0);
        for (o, v) in [(0x72b, table), (0x74b, GART >> 12), (0x76b, (GART >> 12) + PAGES - 1)] {
            g.ecrit(MMHUB + o, v as u32);
            g.ecrit(MMHUB + o + 1, (v >> 32) as u32);
        }
        // Une faute rend une page connue au lieu d'aller n'importe ou.
        let secours = ((g.lit(MMHUB + 0x817) as u64) << 24) + ZONE + RETOUR + 4096;
        g.ecrit(MMHUB + 0x818, (secours >> 12) as u32);
        g.ecrit(MMHUB + 0x819, (secours >> 44) as u32);
        g.maj(MMHUB + 0x6c0, 0x87, 1);
        g.ecrit(MMHUB + 0x729, u32::MAX);
        g.ecrit(MMHUB + 0x72a, 0x1f);
        purge(g)
    }
    /// Oublie les traductions retenues (moteur d'invalidation 17, VMID 0).
    fn purge(g: Gpu) -> Result<(), &'static str> {
        if injectee(2) {
            return Err("purge-injectee");
        }
        g.ecrit(MMHUB + 0x6f4, 1 | 0x7c_0000);
        if jusqua(50, || g.lit(MMHUB + 0x706) & 1 != 0) { Ok(()) } else { Err("purge-muette") }
    }

    /// Un rectangle de la memoire ordinaire vers la VRAM, puis l'image entiere
    /// en retour, comparee par le processeur a travers ses caches.
    fn prouve_gart(g: Gpu, e: &mut Etat) -> Result<(), &'static str> {
        let sel = e.anneau.borne.wrapping_mul(0x9e37_79b9) | 1;
        let motif = |i: usize| (i as u32 ^ sel).wrapping_mul(0x85eb_ca6b);
        let mut source = alloc::vec![0u32; IMAGE + 1024];
        let mut retour = alloc::vec![0x5555_5555u32; IMAGE + 1024];
        let octets = (IMAGE + 1024) * 4;
        let phys = |v: &alloc::vec::Vec<u32>| crate::kernel::heap::phys_dans_arene(v.as_ptr() as *const u8, octets).ok_or("tas-non-contigu");
        let (ps, pr) = (phys(&source)?, phys(&retour)?);
        projette(g, 0, ps & !4095, octets as u64 + 4096, entree_lue);
        projette(g, 8 << 20, pr & !4095, octets as u64 + 4096, entree);
        if !e.gart {
            ouvre_gart(g)?;
            e.gart = true;
        } else {
            purge(g)?;
        }
        let (ms, mr) = (GART + (ps & 4095), GART + (8 << 20) + (pr & 4095));
        let vram = MC + ZONE + ESSAI;
        source.iter_mut().enumerate().for_each(|(i, p)| *p = motif(i));
        let z = (101, 57, 1634, 958);
        let tout = (0, 0, 1920, 1080);
        soumet(g, e, &[&remplissage(vram, 4 << 20, 0), &remplissage(vram + (4 << 20), 4 << 20, 0)])?;
        e.rectangle_us = soumet(g, e, &[&rectangle(ms, vram, 1920, z)])?;
        e.retour_us = match soumet(g, e, &[&rectangle(vram, mr, 1920, tout)]) {
            Ok(us) => us,
            Err(raison) => {
                // Le moteur ecrit peut-etre encore : ne jamais rendre ce tampon.
                core::mem::forget(retour);
                return Err(raison);
            }
        };
        e.octets += 2 * IMAGE as u64 * 4;
        // Les deux tampons vont etre rendus au tas.
        ferme_essais(g)?;
        let faux = (0..IMAGE).filter(|&i| {
            let (x, y) = ((i % 1920) as u32, (i / 1920) as u32);
            let dedans = x >= z.0 && x < z.2 && y >= z.1 && y < z.3;
            // SAFETY : borne par le tampon ; volatile, le moteur vient d'ecrire.
            (unsafe { core::ptr::read_volatile(retour.as_ptr().add(i)) }) != if dedans { motif(i) } else { 0 }
        }).count();
        // Le meme travail au processeur, pour comparer.
        let t = monotonic_ns();
        retour[..IMAGE].copy_from_slice(&source[..IMAGE]);
        core::hint::black_box(&mut retour);
        e.processeur_us = (monotonic_ns() - t) / 1000;
        crate::serial_println!("BOUCHAUD_SDMA gart points_faux={} rectangle_us={} retour_us={}", faux, e.rectangle_us, e.retour_us);
        if faux != 0 { Err("gart-faux") } else { Ok(()) }
    }

    /// Bureau et comparaison (16 Mio) hors d'atteinte du moteur.
    fn ferme_essais(g: Gpu) -> Result<(), &'static str> {
        ecrit_table(g, 0, core::iter::repeat_n(0, (APPLICATIONS / 4096) as usize));
        purge(g)
    }

    /// Le moteur au travail pour le bureau.
    struct Service {
        g: Gpu,
        anneau: Anneau,
        depart_ns: u64,
        /// Nœud de la surface projetee dans chaque place ; 0 : libre.
        places: [usize; PLACES],
    }
    static SERVICE: SpinLock<Option<Service>> = SpinLock::new(None);
    static EN_SERVICE: AtomicBool = AtomicBool::new(false);
    static PANNES: AtomicU64 = AtomicU64::new(0);
    static TRAMES: AtomicU64 = AtomicU64::new(0);
    static ZONES: AtomicU64 = AtomicU64::new(0);
    static POINTS: AtomicU64 = AtomicU64::new(0);
    static ATTENTE_NS: AtomicU64 = AtomicU64::new(0);

    pub fn en_service() -> bool { EN_SERVICE.load(Acquire) }
    pub fn pannes() -> u64 { PANNES.load(Relaxed) }

    /// `image` : le tampon ou le bureau compose, 1920 x 1080, contigu.
    fn met_en_service(e: &mut Etat) -> Result<&'static str, &'static str> {
        let image = crate::drivers::gfx::image_bureau().ok_or("bureau-absent")?;
        let phys = crate::kernel::heap::phys_dans_arene(image.0 as *const u8, IMAGE * 4).ok_or("tas-non-contigu")?;
        let g = ouvre()?;
        projette(g, 0, phys & !4095, IMAGE as u64 * 4 + 4096, entree_lue);
        // La VRAM garde n'importe quoi au demarrage : aucune page d'office.
        ecrit_table(g, APPLICATIONS, core::iter::repeat_n(0, PLACES * PAGES_PAR_PLACE));
        purge(g)?;
        DECALAGE.store(phys & 4095, Release);
        *SERVICE.lock() = Some(Service { g, anneau: e.anneau, depart_ns: 0, places: [0; PLACES] });
        EN_SERVICE.store(true, Release);
        Ok("en-service")
    }
    static DECALAGE: AtomicU64 = AtomicU64::new(0);

    /// Attend la fin du travail precedent : apres, l'image du bureau peut
    /// changer. Faux : le moteur vient d'etre ecarte, tout est a recopier.
    pub fn attend() -> bool {
        if PERDU.swap(false, AcqRel) {
            return false;
        }
        if !en_service() {
            return true;
        }
        let mut garde = SERVICE.lock();
        let Some(s) = garde.as_mut() else { return true };
        if s.depart_ns == 0 {
            return true;
        }
        let t = monotonic_ns();
        // Une image entiere prend environ une milliseconde.
        let ok = jusqua(8, || s.anneau.fini(s.g));
        ATTENTE_NS.fetch_add(monotonic_ns() - t, Relaxed);
        s.depart_ns = 0;
        if !ok {
            ecarte(&mut garde);
        }
        ok
    }
    /// Le moteur ne repond plus : l'arreter, le bureau reprend au processeur.
    fn ecarte(garde: &mut Option<Service>) {
        if let Some(s) = garde.take() {
            arrete(s.g);
            ferme_tout(s.g);
        }
        A_RELANCER.store(true, Release);
        PANNES.fetch_add(1, Relaxed);
        EN_SERVICE.store(false, Release);
        crate::serial_println!("BOUCHAUD_SDMA panne=1 retour=processeur");
    }
    /// Le moteur a ete arrete : son anneau est a refaire avant tout essai.
    static A_RELANCER: AtomicBool = AtomicBool::new(false);
    /// Hors service, plus aucune page de memoire ordinaire n'est atteignable.
    fn ferme_tout(g: Gpu) {
        ecrit_table(g, 0, core::iter::repeat_n(0, PAGES as usize));
        if purge(g).is_err() {
            crate::serial_println!("BOUCHAUD_SDMA fermeture=purge-muette moteur=arrete");
        }
    }
    /// Ecarte hors d'une trame : le prochain `attend` doit le dire.
    static PERDU: AtomicBool = AtomicBool::new(false);
    static DIRECTE: AtomicBool = AtomicBool::new(true);
    static POINTS_DIRECTS: AtomicU64 = AtomicU64::new(0);

    /// Le moteur peut-il lire les applications lui-meme ?
    pub fn directe() -> bool { en_service() && DIRECTE.load(Acquire) }

    /// Plus aucune lecture en cours : un tampon peut etre rendu a son
    /// application. Faux, et rien n'est perdu : redemander au tour suivant.
    pub fn repos() -> bool {
        if !en_service() {
            return true;
        }
        match SERVICE.lock().as_ref() {
            Some(s) if s.depart_ns != 0 => jusqua(8, || s.anneau.fini(s.g)),
            _ => true,
        }
    }

    /// La surface `noeud` va rendre ses pages : le moteur ne doit plus pouvoir
    /// les atteindre quand cet appel revient.
    pub fn oublie(noeud: usize) {
        if !en_service() {
            return;
        }
        let mut garde = SERVICE.lock();
        let Some(s) = garde.as_mut() else { return };
        let Some(p) = s.places.iter().position(|&n| n == noeud && n != 0) else { return };
        if !jusqua(8, || s.anneau.fini(s.g)) {
            ecarte(&mut garde);
            PERDU.store(true, Release);
            return;
        }
        s.places[p] = 0;
        ecrit_table(s.g, place(p), core::iter::repeat_n(0, PAGES_PAR_PLACE));
        if purge(s.g).is_err() {
            ecarte(&mut garde);
            PERDU.store(true, Release);
        }
    }
    fn place(p: usize) -> u64 {
        APPLICATIONS + (p * PAGES_PAR_PLACE * 4096) as u64
    }

    /// Adresse, vue du moteur, de la surface de `c`. Moteur au repos.
    /// `Ok(None)` : pas de place. `Err` : la purge a echoue, le moteur peut
    /// encore suivre d'anciennes adresses et doit etre ecarte.
    fn projette_application(s: &mut Service, c: &Couche, utiles: &[Couche]) -> Result<Option<u64>, &'static str> {
        if let Some(p) = s.places.iter().position(|&n| n == c.noeud) {
            return Ok(Some(GART + place(p)));
        }
        if c.noeud == 0 || c.frames.is_empty() || c.frames.len() > PAGES_PAR_PLACE {
            return Ok(None);
        }
        let libre = |n: usize| n == 0 || !utiles.iter().any(|u| u.noeud == n);
        let Some(p) = s.places.iter().position(|&n| n == 0).or_else(|| s.places.iter().position(|&n| libre(n)))
            else { return Ok(None) };
        s.places[p] = 0;
        // Le reste de la place devient invalide : jamais la page d'une autre.
        let vides = core::iter::repeat_n(0, PAGES_PAR_PLACE - c.frames.len());
        ecrit_table(s.g, place(p), c.frames.iter().map(|&f| entree_lue(f)).chain(vides));
        purge(s.g)?;
        s.places[p] = c.noeud;
        Ok(Some(GART + place(p)))
    }

    /// Porte `zones` du bureau vers la surface `dst`, puis y amene l'ecran.
    /// `echange` : registres a ecrire apres les copies, dans l'ordre.
    ///
    /// Les morceaux visibles de `couches` se lisent dans leur application, le
    /// reste dans l'image du bureau. Faux : rien n'est parti.
    pub fn presente(dst: u64, zones: &[(u32, u32, u32, u32)], couches: &[Couche], echange: [(u32, u32); 2]) -> bool {
        if !en_service() {
            return false;
        }
        let mut copies = alloc::vec::Vec::new();
        let visibles = |k: usize| couches.get(k).map_or(&[][..], |c| c.visibles);
        let liste: [&[R]; PLACES] = core::array::from_fn(visibles);
        if couches.len() > PLACES || !sources(zones.iter().map(en_r), &liste, COPIES_MAX, &mut copies) {
            return false;
        }
        let mut garde = SERVICE.lock();
        let Some(s) = garde.as_mut() else { return false };
        let mut adresses = [0u64; PLACES];
        for (a, c) in adresses.iter_mut().zip(couches) {
            let base = match projette_application(s, c, couches) {
                Ok(Some(base)) => base,
                Ok(None) => return false,
                Err(_) => {
                    ecarte(&mut garde);
                    return false;
                }
            };
            *a = base + c.face as u64 * c.octets as u64;
        }
        let bureau = GART + DECALAGE.load(Acquire);
        let mut mots = alloc::vec::Vec::with_capacity(copies.len() * 13 + 6);
        let mut directs = 0;
        for &(couche, r) in &copies {
            let (x, y, taille) = (r.x as u32, r.y as u32, (r.l as u32, r.h as u32));
            let src = match couche {
                Some(k) => {
                    directs += r.aire();
                    let c = &couches[k];
                    let (sx, sy) = (r.x - c.origine.0, r.y - c.origine.1);
                    // Hors de la surface : ne jamais lire a cote.
                    if sx < 0 || sy < 0 || (sx + r.l) as u32 > c.largeur || (sy + r.h) as u32 > c.hauteur {
                        return false;
                    }
                    (adresses[k], c.pas / 4, sx as u32, sy as u32)
                }
                None => (bureau, 1920, x, y),
            };
            mots.extend_from_slice(&rectangle_de(src, (dst, 1920, x, y), taille));
        }
        for (r, v) in echange {
            mots.extend_from_slice(&registre(r, v));
        }
        if injectee(1) {
            s.g.maj(SDMA + 0x2a, 1, 1);
        }
        s.anneau.pousse(s.g, core::iter::once(&mots[..]));
        s.depart_ns = monotonic_ns();
        TRAMES.fetch_add(1, Relaxed);
        ZONES.fetch_add(copies.len() as u64, Relaxed);
        POINTS.fetch_add(copies.iter().map(|(_, r)| r.aire()).sum(), Relaxed);
        POINTS_DIRECTS.fetch_add(directs, Relaxed);
        true
    }
    /// Copies d'une trame ; 13 mots chacune, l'anneau en porte 4096.
    const COPIES_MAX: usize = 256;
    fn en_r(z: &(u32, u32, u32, u32)) -> R {
        R::neuf(z.0 as i32, z.1 as i32, (z.2 - z.0) as i32, (z.3 - z.1) as i32)
    }

    static VERIFIE: AtomicBool = AtomicBool::new(false);
    static COMPARAISONS: AtomicU64 = AtomicU64::new(0);
    static POINTS_FAUX: AtomicU64 = AtomicU64::new(0);

    /// Sur demande du labo : relit la surface `mc`, a jour, et la compare point
    /// par point a ce que la trame devait montrer : le bureau compose, et les
    /// pixels des applications la ou elles sont posees directement.
    pub fn compare(mc: u64, couches: &[Couche]) {
        if !en_service() || !VERIFIE.swap(false, AcqRel) || !repos() {
            return;
        }
        let Some((image, _)) = crate::drivers::gfx::image_bureau() else { return };
        let octets = (IMAGE + 1024) * 4;
        let relu = alloc::vec![0x5555_5555u32; IMAGE + 1024];
        let Some(phys) = crate::kernel::heap::phys_dans_arene(relu.as_ptr() as *const u8, octets) else { return };
        let mut garde = SERVICE.lock();
        let Some(s) = garde.as_mut() else { return };
        projette(s.g, 8 << 20, phys & !4095, octets as u64 + 4096, entree);
        if purge(s.g).is_err() {
            ecarte(&mut garde);
            PERDU.store(true, Release);
            core::mem::forget(relu);
            return;
        }
        let vers = GART + (8 << 20) + (phys & 4095);
        s.anneau.pousse(s.g, core::iter::once(&rectangle(mc, vers, 1920, (0, 0, 1920, 1080))[..]));
        if !jusqua(20, || s.anneau.fini(s.g)) {
            // Le moteur ecrit peut-etre encore : ne jamais rendre ce tampon.
            ecarte(&mut garde);
            PERDU.store(true, Release);
            core::mem::forget(relu);
            return;
        }
        // Le tampon va etre rendu : le moteur ne doit plus pouvoir l'atteindre.
        ecrit_table(s.g, 8 << 20, core::iter::repeat_n(0, (octets + 4096).div_ceil(4096)));
        if purge(s.g).is_err() {
            ecarte(&mut garde);
            PERDU.store(true, Release);
            core::mem::forget(relu);
            return;
        }
        // SAFETY : les deux images font IMAGE points ; l'octet reserve ne
        // s'affiche pas et n'est pas compare.
        let bureau = |i: usize| unsafe { image.add(i).read_volatile() };
        let attendu = |i: usize| {
            let (x, y) = ((i % 1920) as i32, (i / 1920) as i32);
            let dedans = |r: &R| x >= r.x && y >= r.y && x < r.droite() && y < r.bas();
            let Some(c) = couches.iter().find(|c| c.visibles.iter().any(dedans)) else { return bureau(i) };
            let o = c.face as usize * c.octets as usize
                + (y - c.origine.1) as usize * c.pas as usize + (x - c.origine.0) as usize * 4;
            // SAFETY : page de la surface, que la trame en cours tient ouverte.
            c.frames.get(o / 4096).map_or(0, |&f| unsafe {
                crate::kernel::memory::phys_to_virt(f).add(o % 4096).cast::<u32>().read_volatile()
            })
        };
        let faux = (0..IMAGE).filter(|&i| unsafe {
            (relu.as_ptr().add(i).read_volatile() ^ attendu(i)) & 0x00ff_ffff != 0
        }).count();
        COMPARAISONS.fetch_add(1, Relaxed);
        POINTS_FAUX.fetch_add(faux as u64, Relaxed);
    }

    fn arrete(g: Gpu) {
        g.maj(SDMA + 0x80, 1, 0);
        g.maj(SDMA + 0x8a, 1, 0);
        g.maj(SDMA + 0x2a, 1, 1);
    }
    /// Pannes provoquees par le labo : 0 aucune, 1 moteur arrete juste avant
    /// la prochaine trame, 2 prochaine purge donnee pour muette.
    static INJECTION: AtomicU8 = AtomicU8::new(0);
    fn injectee(n: u8) -> bool {
        INJECTION.compare_exchange(n, 0, AcqRel, Relaxed).is_ok()
    }
    /// Panique : plus aucune commande, sans verrou.
    pub fn urgence() {
        if EN_SERVICE.swap(false, AcqRel) {
            if let Ok(g) = ouvre() {
                arrete(g);
            }
        }
    }
    /// Rend l'anneau aux essais ; le bureau reprend au processeur.
    fn retire(e: &mut Etat) {
        attend();
        let mut garde = SERVICE.lock();
        // Une trame a pu partir depuis : le moteur au repos, ou ecarte.
        if garde.as_ref().is_some_and(|s| !jusqua(8, || s.anneau.fini(s.g))) {
            ecarte(&mut garde);
            PERDU.store(true, Release);
        }
        if let Some(s) = garde.take() {
            e.anneau = s.anneau;
            ferme_tout(s.g);
        }
        EN_SERVICE.store(false, Release);
        drop(garde);
        if A_RELANCER.swap(false, AcqRel) {
            e.pret = false;
        }
    }

    /// Remplissage puis copie de 8 Mio, relus au processeur.
    fn prouve(g: Gpu, e: &mut Etat) -> Result<(), &'static str> {
        const N: u32 = 4 << 20;
        let (a, b) = (ESSAI, ESSAI + (12 << 20));
        let (ma, mb) = (MC + ZONE + a, MC + ZONE + b);
        // Un motif propre a chaque essai : une memoire restee d'avant ne
        // peut pas passer pour un resultat.
        let motif = 0xb0c4_0000 | (e.anneau.borne & 0xffff);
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
        if etape == 3 || !e.pret {
            prouve(g, e)?;
            e.pret = true;
        }
        if etape == 3 {
            return Ok("copie-prouvee");
        }
        if let Err(raison) = prouve_gart(g, e) {
            // Moteur dans un etat inconnu : arrete, pages fermees, a refaire.
            arrete(g);
            ferme_tout(g);
            e.pret = false;
            return Err(raison);
        }
        if etape == 4 { Ok("gart-prouve") } else { met_en_service(e) }
    }

    /// Essai du labo. Etapes cumulees : 1 alimentation, 2 microcode, 3 anneau,
    /// remplissage et copie, 4 memoire ordinaire, 5 en service, 6 retire, 7 comparer l'image affichee,
    /// 8 et 9 applications lues directement ou non, 10 et 11 provoquer une
    /// panne (moteur arrete en pleine trame, purge muette). Le chien de garde redemarre une machine figee.
    pub fn essaie(etape: u8) -> bool {
        if etape == 7 {
            VERIFIE.store(en_service(), Release);
            return en_service();
        }
        if etape == 8 || etape == 9 {
            DIRECTE.store(etape == 8, Release);
            return true;
        }
        if etape == 10 || etape == 11 {
            INJECTION.store(if en_service() { etape - 9 } else { 0 }, Release);
            return en_service();
        }
        let mut garde = ETAT.lock();
        let e = garde.get_or_insert_with(Etat::default);
        if !crate::platform::pc::chien_fch::arme(60) {
            e.verdict = "sans-chien-de-garde";
            return false;
        }
        retire(e);
        if etape == 6 {
            crate::platform::pc::chien_fch::desarme();
            e.verdict = "retire";
            return true;
        }
        let affame = || {
            pause(50);
            crate::drivers::dcn_mode::releve_manques().is_some_and(|m| m.0 || m.1)
        };
        e.affame[0] = affame();
        let issue = joue(e, etape);
        e.verdict = match issue { Ok(v) | Err(v) => v };
        e.affame[1] = affame();
        crate::platform::pc::chien_fch::desarme();
        crate::serial_println!("BOUCHAUD_SDMA etape={} verdict={} remplissage_us={} copie_us={}", etape, e.verdict, e.remplissage_us, e.copie_us);
        issue.is_ok()
    }

    pub fn releve_json(t: &mut impl Write) {
        let mut garde = ETAT.lock();
        let e = garde.get_or_insert_with(|| Etat { verdict: "jamais-essaye", ..Etat::default() });
        let _ = write!(t, ",\"verdict\":\"{}\",\"affame_avant\":{},\"affame_pendant\":{},\"smu\":{},\"psp\":{},\"microcode\":{},\"pret\":{},\"commandes\":{},\"octets\":{},\"remplissage_us\":{},\"copie_us\":{},\"processeur_us\":{},\"rectangle_us\":{},\"retour_us\":{},\"en_service\":{},\"pannes\":{},\"trames\":{},\"zones\":{},\"points\":{},\"attente_ns\":{},\"comparaisons\":{},\"points_faux\":{},\"directe\":{},\"points_directs\":{}",
            e.verdict, e.affame[0], e.affame[1], e.smu, e.psp, e.charge, e.pret, e.commandes, e.octets, e.remplissage_us, e.copie_us, e.processeur_us, e.rectangle_us, e.retour_us,
            en_service(), PANNES.load(Relaxed), TRAMES.load(Relaxed), ZONES.load(Relaxed), POINTS.load(Relaxed), ATTENTE_NS.load(Relaxed), COMPARAISONS.load(Relaxed), POINTS_FAUX.load(Relaxed),
            directe(), POINTS_DIRECTS.load(Relaxed));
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
pub use materiel::{attend, compare, directe, en_service, essaie, oublie, pannes, presente, releve_json, repos, urgence};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paquets() {
        assert_eq!(remplissage(0xf4_1234_5678, 4096, 7), [0x8000_000b, 0x1234_5678, 0xf4, 7, 4095]);
        assert_eq!(copie(0xf4_0000_1000, 0xf4_0200_0000, 64), [1, 63, 0, 0x1000, 0xf4, 0x0200_0000, 0xf4]);
        assert_eq!(borne(0xf4_0000_0040, 9), [5, 0x40, 0xf4, 9]);
        // Rectangle 3 x 2 en (5, 7) : etendues et pas moins un.
        let r = rectangle(0x1_0000_0800, 0xf4_0200_0000, 1920, (5, 7, 8, 9));
        assert_eq!(r, [0x4000_0401, 0x800, 1, 0x0007_0005, 1919 << 13, 2_073_599,
            0x0200_0000, 0xf4, 0x0007_0005, 1919 << 13, 2_073_599, 0x0001_0002, 0]);
        assert_eq!(registre(0x3aca, 0xf4), [0xf000_000e, 0x3aca, 0xf4]);
        assert_eq!(entree(0x1_2345_6fff), 0x0600_0001_2345_6077);
        // Valide, systeme, espionnee, lisible ; ni inscriptible ni executable.
        assert_eq!(entree_lue(0x1_2345_6fff), 0x0600_0001_2345_6027);
        let r = rectangle_de((0x1_0100_0000, 1912, 3, 4), (0xf4_0200_0000, 1920, 8, 34), (100, 50));
        assert_eq!(r, [0x4000_0401, 0x100_0000, 1, 0x0004_0003, 1911 << 13, 1912 * 1080 - 1,
            0x0200_0000, 0xf4, 0x0022_0008, 1919 << 13, 2_073_599, 99 | 49 << 16, 0]);
    }

    #[test]
    fn microcode_sain_et_fichiers_abimes() {
        // Un faux fichier au format amdgpu : en-tete, puis 8 octets utiles.
        let mut f = std::vec![0u8; 264];
        f[..4].copy_from_slice(&264u32.to_le_bytes());
        f[20..24].copy_from_slice(&8u32.to_le_bytes());
        f[24..28].copy_from_slice(&256u32.to_le_bytes());
        f[256] = 7;
        assert_eq!(microcode(&f).unwrap(), [7, 0, 0, 0, 0, 0, 0, 0]);
        assert!(microcode(&f[..f.len() - 1]).is_none());
        let mut g = f.clone();
        g[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(microcode(&g).is_none());
        assert!(microcode(&[]).is_none());
    }
}
