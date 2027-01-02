//! BOUCHAUD_DCN_ECHANGE_V1 : triple tampon et echange de page au balayage.
//!
//! Le bureau compose en memoire ordinaire. Au lieu d'ecrire dans la surface
//! que l'ecran est en train de lire, la trame finie va dans une surface libre,
//! puis HUBP0 en prend l'adresse au retour vertical : jamais une demi-image.
//!
//! Chaque surface garde la liste de ce qui a change depuis qu'elle a ete
//! ecrite. Avec trois surfaces, il y en a toujours une ni affichee ni en
//! attente : aucune attente du balayage dans la boucle de rendu.
//!
//! Registres : dcn_2_1_0_offset.h ; sequence : dcn20_hubp.c et dcn10_hubp.c
//! (`hubp2_program_surface_flip_and_addr`, `hubp1_is_flip_pending`, MIT).
//! VRAM : `vram_usagebyfirmware` de la ROM reserve zero octet ; le curseur
//! occupe 16 a 16,25 Mio.

/// x0, y0, x1, y1 ; bornes hautes exclues.
pub type Zone = (u32, u32, u32, u32);
const ZONES: usize = 24;
pub const SURFACES: usize = 3;
/// Emplacement de chaque surface dans la VRAM ; la premiere est celle du GOP.
const PLACES: [u64; SURFACES] = [0, 32 << 20, 48 << 20];

/// Ce qu'il manque a une surface pour montrer la derniere image.
#[derive(Clone, Copy)]
pub struct Retard {
    zones: [Zone; ZONES],
    n: usize,
}

impl Retard {
    pub const fn neuf() -> Self {
        Retard { zones: [(0, 0, 0, 0); ZONES], n: 0 }
    }
    pub fn zones(&self) -> &[Zone] {
        &self.zones[..self.n]
    }
    pub fn vide(&mut self) {
        self.n = 0;
    }
    pub fn ajoute(&mut self, z: Zone) {
        if z.0 >= z.2 || z.1 >= z.3 {
            return;
        }
        let dans = |a: &Zone, b: &Zone| a.0 >= b.0 && a.1 >= b.1 && a.2 <= b.2 && a.3 <= b.3;
        if self.zones().iter().any(|v| dans(&z, v)) {
            return;
        }
        let mut n = 0;
        for i in 0..self.n {
            if !dans(&self.zones[i], &z) {
                self.zones[n] = self.zones[i];
                n += 1;
            }
        }
        self.n = n;
        if n == ZONES {
            // Trop morcele : l'englobant, une fois.
            let u = self.zones.iter().fold(z, |a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
            self.zones[0] = u;
            self.n = 1;
            return;
        }
        self.zones[n] = z;
        self.n = n + 1;
    }
}

/// La surface a ecrire : ni celle que l'ecran lit, ni la derniere soumise
/// (qu'il peut prendre a tout instant). A egalite, la moins en retard.
pub fn cible(lue: usize, soumise: usize, pixels: [u64; SURFACES]) -> usize {
    (0..SURFACES).filter(|&i| i != lue && i != soumise).min_by_key(|&i| pixels[i]).unwrap_or(0)
}

#[cfg(not(test))]
mod materiel {
    use super::*;
    use crate::drivers::{dcn_audio::Registres, gfx};
    use crate::kernel::sync::SpinLock;
    use crate::kernel::timer::monotonic_ns;
    use crate::drivers::{composition_gpu::R, virtio_gpu::CoucheGpu};
    use core::fmt::Write;
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

    const SEG: usize = 0x34c0;
    const ADRESSE: usize = 0x60a;
    const FLIP: usize = 0x61b;
    const LUE: usize = 0x625;
    const MC: u64 = 0xf4_0000_0000;
    const OCTETS: u64 = 1920 * 1080 * 4;

    struct Etat {
        r: Registres,
        /// Adresses du processeur, en ecriture combinee.
        cpu: [usize; SURFACES],
        retards: [Retard; SURFACES],
        soumise: usize,
        soumise_ns: u64,
        ouverte: bool,
        actif: bool,
    }
    static ETAT: SpinLock<Option<Etat>> = SpinLock::new(None);
    static ACTIF: AtomicBool = AtomicBool::new(false);
    static VOULU: AtomicBool = AtomicBool::new(false);
    static PANNE: AtomicBool = AtomicBool::new(false);
    static ECHANGES: AtomicU64 = AtomicU64::new(0);
    static REMPLACES: AtomicU64 = AtomicU64::new(0);
    static PIXELS: AtomicU64 = AtomicU64::new(0);

    fn lit64(r: Registres, bas: usize) -> u64 {
        (r.lis(SEG, bas + 1) as u64 & 0xffff) << 32 | r.lis(SEG, bas) as u64
    }
    fn surface(adresse: u64) -> Option<usize> {
        PLACES.iter().position(|p| MC + p == adresse)
    }
    /// Haut puis bas : l'ecriture du bas arme l'echange, pris au retour
    /// vertical.
    fn soumet(r: Registres, i: usize) {
        let a = MC + PLACES[i];
        r.ecris(SEG, ADRESSE + 1, (a >> 32) as u32);
        r.ecris(SEG, ADRESSE, a as u32);
    }

    /// Reconnait le materiel et prepare les surfaces ; n'active rien.
    pub fn prepare(gop: usize) -> bool {
        use crate::arch::x86_64::pci;
        let Some(gpu) = pci::find_display() else { return false };
        let pci::Bar::Memoire64 { adresse: bar, prefetch: true } = pci::bar_decode(&gpu, 0) else { return false };
        let Some(r) = Registres::ouvre() else { return false };
        if (gpu.vendor, gpu.device) != (0x1002, 0x1638)
            || gfx::dimensions_gop() != Some((1920, 1080))
            || crate::drivers::dcn_audio::otg_affichant(r) != Some(0)
            || r.lis(SEG, 0x607) != 1920
            || r.lis(SEG, 0x5e5) & 127 != 8
            || r.lis(SEG, FLIP) & 2 != 0
            || lit64(r, ADRESSE) != MC
            // Taille de la VRAM, en Mio.
            || r.lis(0xd20, 0xc3) < 1024
        {
            return false;
        }
        let mut cpu = [gop; SURFACES];
        for i in 1..SURFACES {
            let Ok(p) = crate::kernel::memory::mappe_mmio(bar + PLACES[i], OCTETS) else { return false };
            if crate::kernel::vmm::passe_en_ecriture_combinee(p as u64, OCTETS).is_err() {
                return false;
            }
            // La fenetre porte vraiment de la memoire, aux deux bouts.
            for o in [0, OCTETS as usize / 4 - 1] {
                let q = unsafe { (p as *mut u32).add(o) };
                for v in [0x5aa5_1234u32, 0] {
                    unsafe { core::ptr::write_volatile(q, v) };
                    core::sync::atomic::fence(SeqCst);
                    unsafe { core::arch::asm!("sfence", options(nostack, preserves_flags)) };
                    if unsafe { core::ptr::read_volatile(q) } != v {
                        return false;
                    }
                }
            }
            cpu[i] = p as usize;
        }
        *ETAT.lock() = Some(Etat {
            r, cpu, retards: [Retard::neuf(); SURFACES], soumise: 0, soumise_ns: 0, ouverte: false, actif: false,
        });
        crate::serial_println!("BOUCHAUD_DCN_ECHANGE pret=1 surfaces={} mio={:?}", SURFACES, PLACES.map(|p| p >> 20));
        true
    }

    /// Demande la mise en marche ou l'arret ; pris au debut de la trame qui suit.
    pub fn demande(actif: bool) -> bool {
        if actif && (PANNE.load(Acquire) || ETAT.lock().is_none()) {
            return false;
        }
        VOULU.store(actif, Release);
        true
    }

    /// Le moteur de copie a fini de lire le bureau. S'il a ete ecarte, l'etat
    /// de sa derniere surface est inconnu : tout recopier.
    fn attend_moteur(e: &mut Etat) {
        if !crate::drivers::amd::sdma::attend() {
            for t in &mut e.retards {
                t.vide();
                t.ajoute((0, 0, 1920, 1080));
            }
            // L'echange confie au moteur n'est peut-etre jamais parti.
            e.soumise = surface(lit64(e.r, LUE)).unwrap_or(0);
            e.soumise_ns = 0;
        }
    }

    pub fn pret() -> bool {
        ETAT.lock().is_some()
    }
    pub fn en_panne() -> bool {
        PANNE.load(Acquire)
    }
    pub fn actif() -> bool {
        ACTIF.load(Acquire)
    }

    /// Ouvre une trame : les zones presentees partiront ensemble.
    pub fn debut() {
        let voulu = VOULU.load(Acquire);
        if !voulu && !actif() {
            return;
        }
        let mut garde = ETAT.lock();
        let Some(e) = garde.as_mut() else { return };
        attend_moteur(e);
        if voulu && !e.actif {
            for t in &mut e.retards[1..] {
                t.vide();
                t.ajoute((0, 0, 1920, 1080));
            }
            e.retards[0].vide();
            e.soumise = 0;
            e.actif = true;
            ACTIF.store(true, Release);
        }
        e.ouverte = true;
    }

    /// Retient une zone presentee. `None` : echange inactif, ecrire comme
    /// avant ; `Some(true)` : hors trame, presenter tout de suite.
    pub fn note(z: Zone) -> Option<bool> {
        if !actif() {
            return None;
        }
        let mut garde = ETAT.lock();
        let e = garde.as_mut().filter(|e| e.actif)?;
        e.retards.iter_mut().for_each(|t| t.ajoute(z));
        Some(!e.ouverte)
    }

    /// Ferme la trame : `copie(surface, zone)` met a jour une surface libre,
    /// puis l'ecran la prend au prochain retour vertical.
    ///
    /// `couches` : applications que le moteur lit lui-meme. Faux : il n'a pas
    /// pu, et l'image du bureau ne les contient pas ; tout est a repeindre.
    pub fn fin(couches: &[CoucheGpu], mut copie: impl FnMut(*mut u32, Zone)) -> bool {
        // L'image du bureau est-elle entiere ? Sinon, qui la montre ment.
        let entiere = couches.is_empty() && crate::drivers::amd::bureau::zones().1 == 0;
        if !actif() {
            return entiere;
        }
        let mut garde = ETAT.lock();
        let Some(e) = garde.as_mut().filter(|e| e.actif) else { return entiere };
        for c in couches {
            let s = R { x: c.sale.x + c.origine.0, y: c.sale.y + c.origine.1, ..c.sale };
            for v in c.visibles {
                let z = v.inter(&s).inter(&R::neuf(0, 0, 1920, 1080));
                if !z.vide() {
                    let z = (z.x as u32, z.y as u32, z.droite() as u32, z.bas() as u32);
                    e.retards.iter_mut().for_each(|t| t.ajoute(z));
                }
            }
        }
        e.ouverte = false;
        attend_moteur(e);
        let arret = !VOULU.load(Acquire);
        let maintenant = monotonic_ns();
        let r = e.r;
        let lue = surface(lit64(r, LUE));
        let en_vol = lue != Some(e.soumise) || r.lis(SEG, FLIP) >> 8 & 1 != 0;
        // Un echange doit aboutir en une trame. Sinon : retour definitif a la
        // surface du micrologiciel, que le chemin d'avant sait remplir.
        let panne = lue.is_none() || (en_vol && maintenant - e.soumise_ns > 100_000_000 && e.soumise_ns != 0);
        if e.retards[e.soumise].zones().is_empty() && !arret && !panne {
            return true;
        }
        let i = if arret || panne { 0 } else {
            let aire = |t: &Retard| t.zones().iter().map(|z| (z.2 - z.0) as u64 * (z.3 - z.1) as u64).sum();
            cible(lue.unwrap_or(0), e.soumise, [aire(&e.retards[0]), aire(&e.retards[1]), aire(&e.retards[2])])
        };
        // Sous la loupe ou un panneau scelle, l'image vient du processeur.
        if !arret && !panne && !crate::gui::atelier::loupe::active() && !gfx::sceau::actif() {
            let a = MC + PLACES[i];
            let reg = (SEG + ADRESSE) as u32;
            if crate::drivers::amd::sdma::presente(a, e.retards[i].zones(), couches, [(reg + 1, (a >> 32) as u32), (reg, a as u32)]) {
                e.retards[i].zones().iter().for_each(|z| { PIXELS.fetch_add((z.2 - z.0) as u64 * (z.3 - z.1) as u64, Relaxed); });
                e.retards[i].vide();
                e.soumise = i;
                e.soumise_ns = maintenant.max(1);
                ECHANGES.fetch_add(1, Relaxed);
                REMPLACES.fetch_add(en_vol as u64, Relaxed);
                crate::drivers::amd::sdma::compare(a, couches);
                return true;
            }
            if !entiere {
                // L'ecran garde la derniere image juste ; les retards aussi.
                return false;
            }
        }
        let p = e.cpu[i] as *mut u32;
        let mut derniere = 0;
        for &z in e.retards[i].zones() {
            copie(p, z);
            PIXELS.fetch_add((z.2 - z.0) as u64 * (z.3 - z.1) as u64, Relaxed);
            derniere = (z.3 as usize - 1) * 1920 + z.2 as usize - 1;
        }
        e.retards[i].vide();
        // Les ecritures combinees sortent du processeur, puis une relecture
        // attend qu'elles soient en memoire avant que l'ecran ne les lise.
        unsafe {
            core::arch::asm!("sfence", options(nostack, preserves_flags));
            core::ptr::read_volatile(p.add(derniere));
        }
        soumet(r, i);
        e.soumise = i;
        e.soumise_ns = maintenant.max(1);
        ECHANGES.fetch_add(1, Relaxed);
        REMPLACES.fetch_add(en_vol as u64, Relaxed);
        if arret || panne {
            e.actif = false;
            ACTIF.store(false, Release);
            VOULU.store(false, Release);
            PANNE.fetch_or(panne, AcqRel);
            crate::serial_println!("BOUCHAUD_DCN_ECHANGE actif=0 panne={} lue={:?}", panne, lue);
        }
        entiere
    }

    /// L'ecran vient d'etre arrete puis relance par un changement de mode :
    /// l'echange soumis juste avant n'a pas pu aboutir pendant l'arret. Son
    /// delai repart d'ici ; s'il n'aboutit toujours pas, la panne est reelle.
    pub fn ecran_relance() {
        if let Some(e) = ETAT.lock().as_mut().filter(|e| e.actif && e.soumise_ns != 0) {
            e.soumise_ns = monotonic_ns();
        }
    }

    /// Panique : l'ecran relit la surface du micrologiciel. Sans verrou.
    pub fn urgence() {
        gfx::sceau::urgence();
        crate::drivers::amd::sdma::urgence();
        if ACTIF.swap(false, AcqRel) {
            if let Some(r) = Registres::ouvre() {
                soumet(r, 0);
            }
        }
    }

    pub fn releve_json(t: &mut impl Write) {
        let _ = write!(t, ",\"echange\":{{\"actif\":{},\"pret\":{},\"panne\":{},\"echanges\":{},\"remplaces\":{},\"pixels\":{}}}",
            actif(), ETAT.lock().is_some(), PANNE.load(Relaxed), ECHANGES.load(Relaxed), REMPLACES.load(Relaxed), PIXELS.load(Relaxed));
    }
}
#[cfg(not(test))]
pub use materiel::{actif, debut, demande, ecran_relance, en_panne, fin, note, prepare, pret, releve_json, urgence};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retards_sans_doublon_ni_perte() {
        let mut t = Retard::neuf();
        t.ajoute((10, 10, 20, 20));
        t.ajoute((12, 12, 15, 15));
        t.ajoute((5, 5, 5, 9));
        assert_eq!(t.zones(), [(10, 10, 20, 20)]);
        t.ajoute((0, 0, 30, 30));
        assert_eq!(t.zones(), [(0, 0, 30, 30)]);
        for i in 0..40 {
            t.ajoute((100 + i * 10, 50, 105 + i * 10, 60));
        }
        assert!(t.zones().len() <= ZONES);
        for i in 0..40 {
            let z = (100 + i * 10, 50, 105 + i * 10, 60);
            assert!(t.zones().iter().any(|v| v.0 <= z.0 && v.1 <= z.1 && v.2 >= z.2 && v.3 >= z.3), "{z:?}");
        }
        t.vide();
        assert!(t.zones().is_empty());
    }

    #[test]
    fn jamais_la_surface_affichee_ni_en_attente() {
        for lue in 0..SURFACES {
            for soumise in 0..SURFACES {
                let c = cible(lue, soumise, [5, 3, 1]);
                assert!(c != lue && c != soumise);
            }
        }
        assert_eq!(cible(0, 0, [0, 9, 4]), 2);
    }

    /// Un ecran simule, des degats quelconques, des trames plus rapides ou
    /// plus lentes que lui : ce qu'il montre est toujours une image entiere.
    #[test]
    fn l_ecran_montre_toujours_une_image_complete() {
        const N: usize = 64;
        let mut a = 0x9e37_79b9u32;
        let mut hasard = |n: u32| { a ^= a << 13; a ^= a >> 17; a ^= a << 5; a % n };
        let mut bureau = [0u32; N];
        let mut surfaces = [[0u32; N]; SURFACES];
        let mut images = [[0u32; N]; SURFACES];
        let mut retards = [Retard::neuf(); SURFACES];
        let (mut lue, mut soumise) = (0, 0);
        for trame in 1..20_000u32 {
            for _ in 0..1 + hasard(4) {
                let x = hasard(N as u32);
                let fin = (x + 1 + hasard(20)).min(N as u32);
                bureau[x as usize..fin as usize].fill(trame);
                retards.iter_mut().for_each(|t| t.ajoute((x, 0, fin, 1)));
            }
            let i = cible(lue, soumise, [0; SURFACES]);
            assert!(i != lue && i != soumise);
            for z in retards[i].zones() {
                let (d, f) = (z.0 as usize, z.2 as usize);
                surfaces[i][d..f].copy_from_slice(&bureau[d..f]);
            }
            retards[i].vide();
            images[i] = bureau;
            soumise = i;
            if hasard(3) != 0 {
                lue = soumise;
            }
            assert_eq!(surfaces[lue], images[lue], "trame {trame}");
        }
    }
}
