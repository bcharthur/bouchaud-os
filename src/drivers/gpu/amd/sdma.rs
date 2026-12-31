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
/// Attend qu'un mot de la memoire vaille `valeur`, quelques millisecondes au
/// plus : passe ce delai, le moteur continue et le bureau voit la borne manquer.
pub fn attend_mot(adresse: u64, valeur: u32) -> [u32; 6] {
    [8 | 3 << 28 | 1 << 31, adresse as u32, (adresse >> 32) as u32, valeur, u32::MAX, 0xffe << 16 | 200]
}
/// Projections d'applications a la fois : une de moins que `FENETRES_MAX`.
pub const PLACES: usize = 7;
/// Pages d'une projection : 16 Mio, deux tampons 1920 x 1080.
pub const PAGES_PAR_PLACE: usize = 4096;

#[cfg(not(test))]
mod materiel {
    use super::*;
    use super::super::acces::{jusqua, ouvre, pause, smu, Gpu, SMU_REPONSE};
    use super::super::memoire::*;
    use super::super::psp::{self, PSP_COMMANDE, PSP_ECRITURE};
    use crate::kernel::sync::{SleepMutex, SpinLock};
    use crate::kernel::timer::monotonic_ns;
    use crate::drivers::composition_gpu::{sources, R};
    use crate::drivers::virtio_gpu::CoucheGpu as Couche;
    use core::fmt::Write;
    use core::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::*};

    const MICROCODE: &str = "/lib/firmware/amdgpu/green_sardine_sdma.bin";

    const IMAGE: usize = 1920 * 1080;
    const SDMA: usize = 0x1260;
    // Dans la zone du pilote.
    const ANNEAU: u64 = 0x2_0000;
    const RETOUR: u64 = 0x2_8000;
    const ESSAI: u64 = 0x10_0000;
    const APPLICATIONS: u64 = 16 << 20;
    const ANNEAU_MOTS: u32 = 4096;

    #[derive(Default)]
    struct Etat {
        smu: bool,
        charge: bool,
        pret: bool,
        /// Position d'ecriture de l'anneau SDMA, en mots.
        anneau: Anneau,
        gart: bool,
        rectangle_us: u64,
        retour_us: u64,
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

    fn demarre(g: Gpu, e: &mut Etat) -> Result<(), &'static str> {
        // La VRAM entiere, adressee directement par les moteurs de la MMHUB.
        HUB_COPIE.ouvre_vram(g);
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
            HUB_COPIE.ouvre_table(g)?;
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

    /// La derniere copie finit-elle ? Une image entiere prend environ une
    /// milliseconde ; au-dela de quatre, elle attend peut-etre le fond.
    fn acheve(s: &Service) -> bool {
        jusqua(4, || s.anneau.fini(s.g)) || {
            super::super::bureau::delivre();
            jusqua(8, || s.anneau.fini(s.g))
        }
    }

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
        let ok = acheve(s);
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
            Some(s) if s.depart_ns != 0 => acheve(s),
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
        if !acheve(s) {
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
        // Le fond que le GPU peint est une source de plus, la derniere.
        let (fond, n) = super::super::bureau::zones();
        let liste: [&[R]; PLACES + 1] = core::array::from_fn(|k| if k == PLACES { &fond[..n] } else { visibles(k) });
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
        // Les morceaux du fond partent d'abord : les deux moteurs travaillent
        // ensemble, sur des points differents de la meme surface.
        let peints: alloc::vec::Vec<R> = copies.iter().filter(|c| c.0 == Some(PLACES)).map(|c| c.1).collect();
        copies.retain(|c| c.0 != Some(PLACES));
        let mut borne_fond = None;
        if !peints.is_empty() {
            borne_fond = super::super::bureau::peint(dst, &peints);
            if borne_fond.is_none() {
                return false;
            }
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
        if let Some((adresse, numero)) = borne_fond {
            mots.extend_from_slice(&attend_mot(adresse, numero));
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
    /// Sous le fond du GPU, quand le bureau est un programme : la formule est chez lui.
    static POINTS_NON_VERIFIES: AtomicU64 = AtomicU64::new(0);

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
        // Sous le fond du GPU, l'image du bureau est en retard : la formule du
        // processeur, a cet instant, fait foi.
        let (fond, n) = super::super::bureau::zones();
        let calcule = crate::gui::atelier::fond::releve(&fond[..n]);
        let non_verifies = core::cell::Cell::new(0u64);
        let bureau = |i: usize| {
            let (x, y) = ((i % 1920) as i32, (i / 1920) as i32);
            let peint_par_le_gpu = fond[..n].iter().any(|r| x >= r.x && x < r.droite() && y >= r.y && y < r.bas());
            match &calcule {
                Some(c) if peint_par_le_gpu => c[i],
                None if peint_par_le_gpu => {
                    non_verifies.set(non_verifies.get() + 1);
                    unsafe { relu.as_ptr().add(i).read_volatile() }
                }
                _ => unsafe { image.add(i).read_volatile() },
            }
        };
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
        POINTS_NON_VERIFIES.fetch_add(non_verifies.get(), Relaxed);
    }

    fn arrete(g: Gpu) {
        g.maj(SDMA + 0x80, 1, 0);
        g.maj(SDMA + 0x8a, 1, 0);
        g.maj(SDMA + 0x2a, 1, 1);
    }
    /// Pannes provoquees par le labo : 0 aucune, 1 moteur arrete juste avant
    /// la prochaine trame, 2 prochaine purge donnee pour muette.
    static INJECTION: AtomicU8 = AtomicU8::new(0);
    pub fn injectee(n: u8) -> bool {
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
        if garde.as_ref().is_some_and(|s| !acheve(s)) {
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
            let fichier = crate::drivers::iwx::pilote::lit_firmware(MICROCODE).ok_or("microcode-absent")?;
            psp::charge(g, psp::entier(&fichier, 9))?;
            e.charge = true;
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
        let _ = write!(t, ",\"verdict\":\"{}\",\"affame_avant\":{},\"affame_pendant\":{},\"smu\":{},\"psp\":{},\"microcode\":{},\"pret\":{},\"commandes\":{},\"octets\":{},\"remplissage_us\":{},\"copie_us\":{},\"processeur_us\":{},\"rectangle_us\":{},\"retour_us\":{},\"en_service\":{},\"pannes\":{},\"trames\":{},\"zones\":{},\"points\":{},\"attente_ns\":{},\"comparaisons\":{},\"points_faux\":{},\"points_non_verifies\":{},\"directe\":{},\"points_directs\":{}",
            e.verdict, e.affame[0], e.affame[1], e.smu, psp::pret(), e.charge, e.pret, e.commandes, e.octets, e.remplissage_us, e.copie_us, e.processeur_us, e.rectangle_us, e.retour_us,
            en_service(), PANNES.load(Relaxed), TRAMES.load(Relaxed), ZONES.load(Relaxed), POINTS.load(Relaxed), ATTENTE_NS.load(Relaxed), COMPARAISONS.load(Relaxed), POINTS_FAUX.load(Relaxed), POINTS_NON_VERIFIES.load(Relaxed),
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
pub(super) use materiel::injectee;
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
        let r = rectangle_de((0x1_0100_0000, 1912, 3, 4), (0xf4_0200_0000, 1920, 8, 34), (100, 50));
        assert_eq!(r, [0x4000_0401, 0x100_0000, 1, 0x0004_0003, 1911 << 13, 1912 * 1080 - 1,
            0x0200_0000, 0xf4, 0x0022_0008, 1919 << 13, 2_073_599, 99 | 49 << 16, 0]);
    }
}
