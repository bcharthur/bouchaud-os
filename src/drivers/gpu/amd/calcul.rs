//! Une file de calcul du GPU AMD (MEC, premier groupe, VMID 0).
//!
//! Etape 4 de `PILOTE_AMD_3D.md` : le moteur execute de vraies commandes PM4,
//! ecrit en memoire et rend une borne de fin. Pas encore de programme de calcul.
//!
//! Sources : Linux v6.12, amdgpu (MIT) -- gfx_v9_0.c (`rlc_resume`,
//! `mqd_init`, `kiq_init_register`, `ring_emit_fence`), soc15d.h,
//! gc_9_1_offset.h, gc_9_1_sh_mask.h, vega10_enum.h, nbio_v7_0.c.

/// Mots de l'anneau, et d'une soumission : le moteur lit par blocs de 256.
pub const ANNEAU: usize = 4096;
pub const BLOC: usize = 256;
/// Commande vide d'un seul mot (`PACKET3(NOP, 0x3fff)`).
const VIDE: u32 = paquet(0x10, 0x3fff);


pub const fn paquet(ordre: u32, mots_moins_un: u32) -> u32 {
    3 << 30 | (mots_moins_un & 0x3fff) << 16 | (ordre & 0xff) << 8
}
/// WRITE_DATA : un mot en memoire, confirme avant la suite.
pub fn ecrit(adresse: u64, valeur: u32) -> [u32; 5] {
    [paquet(0x37, 3), 5 << 8 | 1 << 20, adresse as u32, (adresse >> 32) as u32, valeur]
}
/// RELEASE_MEM : une fois tout fini et les caches vides, la borne.
pub fn borne(adresse: u64, valeur: u32) -> [u32; 8] {
    // CACHE_FLUSH_AND_INV_TS_EVENT ; caches L1, L2 et metadonnees.
    let caches = 1 << 16 | 1 << 17 | 1 << 21 | 1 << 15;
    [paquet(0x49, 6), caches | 0x14 | 5 << 8, 1 << 29, adresse as u32, (adresse >> 32) as u32, valeur, 0, 0]
}
/// WAIT_REG_MEM : attend qu'un mot de la memoire vaille `valeur`.
pub fn attend(adresse: u64, valeur: u32) -> [u32; 7] {
    [paquet(0x3c, 5), 3 | 1 << 4, adresse as u32, (adresse >> 32) as u32, valeur, u32::MAX, 0x20]
}
/// Longueur d'une soumission de `mots` mots : des blocs entiers, completes de
/// commandes vides. `None` si elle tiendrait plus de la moitie de l'anneau.
pub fn longueur(mots: usize) -> Option<usize> {
    (1..=ANNEAU / 2).contains(&mots).then(|| mots.next_multiple_of(BLOC))
}

#[cfg(not(test))]
pub(super) use materiel::{arrete, bloque, adresse_borne, confie, confie_un_blocage, demarre, demarre_en, dessine, etat, fini, floute, sonne, FILE_LINUX, MEC, fond, libere, place, prouve, provoque_faute, soumissions, VITRE, VIVANT};
#[cfg(not(test))]
mod materiel {
    use super::*;
    use super::super::acces::{jusqua, pause, Gpu};
    use super::super::memoire::{BUREAU, HUB_GFX, LIBRE, MC, ZONE};
    use super::super::programmes::{Boite, Echelle, Fond, Fondu, Calque, AGRANDIT, BOITE_COLONNE, BOITE_LIGNE, CALQUE_LIGNE, FOND, FONDU, REDUIT, VERRE};
    use crate::arch::x86_64::pci;
    use crate::kernel::timer::monotonic_ns;
    use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};

    // Index absolus : GC segment 0 (0x2000), segment 1 (0xa000), NBIF (0xd20).
    const G0: usize = 0x2000;
    const G1: usize = 0xa000;
    const CHOIX: usize = G0 + 0x22;
    pub(in super::super) const MEC: usize = G0 + 0x8d;
    const RLC: usize = G1 + 0x4c00;
    const REMISE: usize = G0 + 8;
    const FILE_ACTIVE: usize = G0 + 0x1247;
    const FILE_ARRET: usize = G0 + 0x125d;
    const FILE_ECRIT: usize = G0 + 0x127b;
    const SONNETTES: usize = 0xd20 + 0xc0;
    /// Notre file : groupe << 2 | tuyau. Linux met la sienne en `FILE_LINUX`.
    static FILE: AtomicU32 = AtomicU32::new(1 << 2);
    pub(in super::super) const FILE_LINUX: u32 = 2 << 2 | 1;
    /// Rang de notre sonnette, en mots de 32 bits.
    const SONNETTE: u32 = 2;

    // Dans la zone du pilote : descripteur, fins, positions, borne, cible, anneau.
    const BASE: u64 = 30 << 20;
    const FINS: u64 = BASE + 0x1000;
    const LU: u64 = BASE + 0x2000;
    const ECRIT: u64 = BASE + 0x2040;
    const BORNE: u64 = BASE + 0x2080;
    const CIBLE: u64 = BASE + 0x20c0;
    const PQ: u64 = BASE + 0x8000;
    const PROGRAMME: u64 = BASE + 0x4000;
    const FLOU: u64 = BASE + 0x5000;
    pub(in super::super) const VIVANT: u64 = BASE + 0x6000;
    pub(in super::super) const VITRE: u64 = BASE + 0x7000;

    static POSITION: AtomicU64 = AtomicU64::new(0);
    static NUMERO: AtomicU32 = AtomicU32::new(0);
    static CLOCHE: AtomicU64 = AtomicU64::new(0);
    /// Remises a zero jouees depuis le demarrage.
    static REMISES: AtomicU32 = AtomicU32::new(0);

    /// Reglages propres a Renoir (`golden_settings_gc_9_1_rn`).
    const REGLAGES: [(usize, u32, u32); 12] = [
        (G0 + 0x680, 0xfffd_f3cf, 0x0001_4104), (G0 + 0x682, 0xff7f_ffff, 0x0a00_0000),
        (G0 + 0x60d, 0xf00f_ffff, 0x0000_0400), (G0 + 0x63e, 0xf3e7_77ff, 0x2400_0042),
        (G0 + 0x642, 0xf3e7_77ff, 0x2400_0042), (G0 + 0x2fc, 0x3fff_ffff, 0x0000_0001),
        (G0 + 0x2fd, 0xffff_ffff, 0x0404_0000), (G1 + 0x2281, 0x0000_ff0f, 0x0000_0000),
        (G0 + 0x542, 0xffff_feef, 0x010b_0000), (G0 + 0xb04, 0xffff_ffff, 0x0000_0000),
        (G0 + 0xb03, 0xffff_ffff, 0x0000_3120), (G0 + 0x70c, 0xffff_ffff, 0x0000_cccc),
    ];

    fn sonnettes() -> Result<u64, &'static str> {
        let deja = CLOCHE.load(Acquire);
        if deja != 0 {
            return Ok(deja);
        }
        let g = pci::find_display().ok_or("puce-inconnue")?;
        let pci::Bar::Memoire64 { adresse, .. } = pci::bar_decode(&g, 2) else { return Err("bar2") };
        let v = crate::kernel::memory::mappe_mmio(adresse, 4096).map_err(|_| "projection")? as u64;
        CLOCHE.store(v, Release);
        Ok(v)
    }

    /// Le gardien du moteur (RLC) seul, processeurs de commandes arretes.
    fn lance_rlc(g: Gpu) {
        for (reg, masque, v) in REGLAGES {
            g.maj(reg, masque, v);
        }
        // Horloges et tensions du moteur : jamais coupees par le RLC.
        g.ecrit(G1 + 0x4c49, 0);
        g.maj(G1 + 0x4c71, 0xf, 0xf);
        g.maj(RLC, 1, 1);
        pause(1);
    }

    /// Microcodes charges : met le RLC et le premier groupe du MEC en marche,
    /// puis ouvre une file. Sequence de `gfx_v9_0_cp_resume`, une seule file.
    pub(in super::super) fn demarre(g: Gpu) -> Result<(), &'static str> {
        // Second groupe toujours arrete ; premier groupe en marche.
        demarre_en(g, 1 << 2, 1 << 28)
    }
    /// `file` : ou la mettre ; `arrets` : les groupes qui restent arretes.
    pub(in super::super) fn demarre_en(g: Gpu, file: u32, arrets: u32) -> Result<(), &'static str> {
        let cloche = sonnettes()?;
        arrete(g);
        FILE.store(file, Release);
        lance_rlc(g);
        // Acces memoire non alignes permis (VMID 0).
        g.ecrit(CHOIX, 0);
        g.ecrit(G0 + 0x30d, 3 << 3);
        g.ecrit(G0 + 0x30a, 0);

        for o in (0..0x8000).step_by(4) {
            g.pose(BASE + o, 0);
        }
        for i in 0..ANNEAU as u64 {
            g.pose(PQ + 4 * i, VIDE);
        }
        POSITION.store(0, Release);
        NUMERO.store(0, Release);
        let mc = |o: u64| MC + ZONE + o;
        // Descripteur de file (`v9_mqd`) : en-tete seul, le noyau ecrit les registres.
        g.pose(BASE, 0xc031_0800);
        g.relit(BASE);
        g.vidange();

        g.ecrit(MEC, arrets);
        pause(1);
        let mut issue = Ok(());
        g.ecrit(CHOIX, FILE.load(Acquire));
        {
            g.maj(G0 + 0x1083, 1 << 31, 0);
            ferme(g);
            let deux = |reg: usize, v: u64| {
                g.ecrit(reg, v as u32);
                g.ecrit(reg + 1, (v >> 32) as u32);
            };
            deux(G0 + 0x126a, mc(FINS) >> 8);
            g.ecrit(G0 + 0x1254, 0);
            deux(G0 + 0x1245, mc(BASE));
            g.maj(G0 + 0x1267, 0xf, 0);
            deux(G0 + 0x124d, mc(PQ) >> 8);
            // 2^(11+1) mots, position rendue par page, file du noyau.
            g.maj(G0 + 0x1256, 0xf002_3f3f, 11 | 9 << 8 | 1 << 30 | 1 << 31);
            deux(G0 + 0x1250, mc(LU));
            deux(G0 + 0x1252, mc(ECRIT));
            g.ecrit(SONNETTES, 1);
            g.ecrit(G0 + 0x105c, 0);
            g.ecrit(G0 + 0x105d, 16 << 2);
            g.ecrit(G0 + 0x1254, SONNETTE << 2 | 1 << 30);
            g.ecrit(G0 + 0x124f, 0);
            deux(FILE_ECRIT, 0);
            g.ecrit(G0 + 0x1248, 0);
            // Cette file est celle du noyau aux yeux du RLC : groupe, tuyau, 0.
            let f = g.lit(G1 + 0x4caa) & !0xff | (file >> 2) << 5 | (file & 3) << 3;
            g.ecrit(G1 + 0x4caa, f);
            g.ecrit(G1 + 0x4caa, f | 0x80);
            g.ecrit(FILE_ACTIVE, 1);
            g.maj(G0 + 0x10b8, 2, 2);
            if g.lit(FILE_ACTIVE) & 1 == 0 {
                issue = Err("file-refusee");
            }
        }
        g.ecrit(CHOIX, 0);
        crate::serial_println!("BOUCHAUD_AMD_CALCUL file cloche={:#x} issue={:?}", cloche, issue);
        issue
    }

    /// Remet la file choisie, inactive, a ses valeurs de depart
    /// (`gc_9_0_default.h`). Toute la plage, comme `kgd_hqd_load` : une position,
    /// un compte de place libre ou une erreur (`CP_HQD_ERROR`) de la file
    /// precedente bloque la suivante, et survit a la remise a zero du bloc.
    /// Annonce une position dans la page des sonnettes (deja ouverte).
    pub(in super::super) fn sonne(rang: u32, position: u64) {
        let cloche = CLOCHE.load(Acquire);
        if cloche != 0 && rang < 1023 {
            unsafe { core::ptr::write_volatile((cloche + 4 * rang as u64) as *mut u64, position) };
        }
    }

    fn ferme(g: Gpu) {
        g.ecrit(G0 + 0x1254, 1 << 30);
        for reg in 0x1245..=0x127c {
            g.ecrit(G0 + reg, match reg {
                0x1249 => 0x0be0_5301,
                0x1256 => 0x0030_8509,
                0x125a => 0x0030_0000,
                0x1265 => 1 << 30,
                0x1267 => 0x100,
                // Fins de commande : 2^(9+1) mots, tous libres, rien a lire.
                0x126c => 9,
                0x126d => 1 << 30,
                0x126e => 0x3ff << 16 | 1 << 15,
                _ => 0,
            });
        }
    }

    /// Vide la file puis arrete les processeurs. Sans danger s'ils le sont deja.
    pub(in super::super) fn arrete(g: Gpu) {
        let mut bloquee = false;
        if g.lit(MEC) & if FILE.load(Acquire) >> 2 == 2 { 1 << 28 } else { 1 << 30 } == 0 {
            g.ecrit(CHOIX, FILE.load(Acquire));
            if g.lit(FILE_ACTIVE) & 1 != 0 {
                g.ecrit(FILE_ARRET, 1);
                bloquee = !jusqua(50, || g.lit(FILE_ACTIVE) & 1 == 0);
                if bloquee {
                    g.ecrit(FILE_ACTIVE, 0);
                }
                g.ecrit(FILE_ARRET, 0);
            }
            ferme(g);
            g.ecrit(CHOIX, 0);
        }
        g.ecrit(MEC, 5 << 28);
        g.maj(RLC, 1, 0);
        pause(1);
        if bloquee {
            // Une file qui ne se vide pas : remise a zero des processeurs de
            // commandes seuls (`gfx_v9_0_soft_reset`). Ni l'affichage ni la
            // copie n'en dependent.
            g.maj(REMISE, 1, 1);
            g.lit(REMISE);
            pause(1);
            g.maj(REMISE, 1, 0);
            g.lit(REMISE);
            pause(1);
            REMISES.fetch_add(1, Relaxed);
        }
    }

    /// Registres qui disent ou en est le premier groupe, pour le journal.
    pub(in super::super) fn etat(g: Gpu, quand: &str) {
        g.ecrit(CHOIX, FILE.load(Acquire));
        let l = |r: usize| g.lit(G0 + r);
        crate::serial_println!("BOUCHAUD_AMD_CALCUL_ETAT {} pc={:#x} erreur={:#x} int={:#x} l1={:#x}/{:#x}/{:#x} l2={:#x} microcode={:#x}:{:#x}/{:#x} cpf={:#x}/{:#x}/{:#x} fins={:#x}/{:#x} grbm={:#x}/{:#x}/{:#x}",
            quand, l(0x1a8), l(0x1278), l(0x10b5), l(0x11b5), l(0x11b6), l(0x105f), l(0x843), l(0x10ba), l(0x10b9), l(0x10bb),
            l(0x87), l(0x88), l(0x89), l(0x126d), l(0x126e), l(4), l(2), l(5));
        g.ecrit(CHOIX, 0);
    }

    pub(in super::super) fn adresse_borne() -> u64 { MC + ZONE + BORNE }
    /// Le travail `numero`, le dernier confie, est-il fini ?
    pub(in super::super) fn fini(g: Gpu, numero: u32) -> bool {
        g.relecture();
        g.relit(BORNE) == numero
    }

    /// Rend a la place du moteur la borne d'un travail perdu : le moteur de
    /// copie, qui l'attend, repart au lieu de tomber avec lui.
    pub(in super::super) fn libere(g: Gpu, numero: u32) {
        g.pose(BORNE, numero);
        g.relit(BORNE);
        g.vidange();
    }

    /// Confie une soumission au moteur sans attendre ; rend son numero, jamais
    /// nul. Un seul appelant a la fois, et un seul travail en vol.
    pub(in super::super) fn confie(g: Gpu, commandes: &[u32]) -> Result<u32, &'static str> {
        if CLOCHE.load(Acquire) == 0 {
            return Err("file-jamais-ouverte");
        }
        let numero = NUMERO.load(Acquire).wrapping_add(1).max(1);
        NUMERO.store(numero, Release);
        let borne = borne(MC + ZONE + BORNE, numero);
        let longueur = longueur(commandes.len() + borne.len()).ok_or("trop-long")?;
        let p = POSITION.load(Acquire);
        let mots = commandes.iter().chain(&borne).copied().chain(core::iter::repeat(VIDE));
        for (i, v) in mots.take(longueur).enumerate() {
            g.pose(PQ + 4 * ((p + i as u64) % ANNEAU as u64), v);
        }
        let p = p + longueur as u64;
        POSITION.store(p, Release);
        g.pose(ECRIT, p as u32);
        g.pose(ECRIT + 4, (p >> 32) as u32);
        g.relit(ECRIT);
        g.vidange();
        sonne(SONNETTE, p);
        Ok(numero)
    }

    /// Donne une soumission au moteur et attend sa borne ; rend l'attente en ns.
    fn soumet(g: Gpu, commandes: &[u32], delai_ms: u64) -> Result<u64, &'static str> {
        let numero = confie(g, commandes)?;
        let t = monotonic_ns();
        if jusqua(delai_ms, || fini(g, numero)) {
            return Ok(monotonic_ns() - t);
        }
        etat(g, "muette");
        g.ecrit(CHOIX, FILE.load(Acquire));
        crate::serial_println!("BOUCHAUD_AMD_CALCUL muette numero={} borne={} lu={:#x} ecrit={:#x} active={:#x} mec={:#x} cpc={:#x}/{:#x}/{:#x} pc={:#x} grbm={:#x} rlc={:#x}",
            numero, g.relit(BORNE), g.lit(G0 + 0x124f), g.lit(FILE_ECRIT), g.lit(FILE_ACTIVE), g.lit(MEC),
            g.lit(G0 + 0x84), g.lit(G0 + 0x85), g.lit(G0 + 0x86), g.lit(G0 + 0x1a8), g.lit(G0 + 4), g.lit(G1 + 0x4c04));
        g.ecrit(CHOIX, 0);
        Err("borne-muette")
    }

    /// La premiere commande : un mot connu, ecrit par le moteur.
    pub(in super::super) fn prouve(g: Gpu) -> Result<u64, &'static str> {
        g.pose(CIBLE, 0xcafe_dead);
        g.relit(CIBLE);
        g.vidange();
        let ns = soumet(g, &ecrit(MC + ZONE + CIBLE, 0xdead_beef), 500)?;
        g.relecture();
        if g.relit(CIBLE) == 0xdead_beef { Ok(ns) } else { Err("mot-faux") }
    }

    /// `n` soumissions, chacune avec un mot different, toutes relues.
    /// Rend `(faites, attente moyenne, attente la pire)` en ns.
    pub(in super::super) fn soumissions(g: Gpu, n: u32) -> Result<(u32, u64, u64), &'static str> {
        let (mut somme, mut pire) = (0, 0);
        for i in 0..n {
            let v = i.wrapping_mul(0x9e37_79b1) | 1;
            let ns = soumet(g, &ecrit(MC + ZONE + CIBLE, v), 500)?;
            if g.relit(CIBLE) != v {
                return Err("mot-faux");
            }
            somme += ns;
            pire = ns.max(pire);
        }
        Ok((n, somme / n.max(1) as u64, pire))
    }

    /// Fait viser au moteur une page fermee : la faute doit etre nommee, et la
    /// file repondre encore.
    pub(in super::super) fn provoque_faute(g: Gpu) -> Result<(u32, u64), &'static str> {
        HUB_GFX.efface_faute(g);
        let suite = soumet(g, &ecrit(HUB_GFX.debut + 0x5000, 1), 500);
        let faute = HUB_GFX.faute(g).ok_or("faute-non-signalee")?;
        suite?;
        prouve(g)?;
        Ok(faute)
    }

    /// Remplit et melange dans une surface hors ecran, puis compare chaque point,
    /// marges comprises, a la formule du processeur. Rend `(points compares,
    /// duree d'un ecran 1920 x 1080 melange)` en ns.
    pub(in super::super) fn dessine(g: Gpu) -> Result<(u32, u64), &'static str> {
        const SURFACE: u64 = 26 << 20;
        const LARGE: u32 = 512;
        const HAUT: u32 = 96;
        place(g, PROGRAMME, FONDU);
        let fond = |i: u32| i.wrapping_mul(0x9e37_79b1) >> 8;
        let mut points = 0;
        for (x, y, largeur, hauteur, rgb, opacite) in [
            (0, 0, 512, 96, 0x0012_3456, 255), (3, 5, 1, 1, 0x00ff_ffff, 128), (7, 2, 64, 90, 0x00ff_8000, 1),
            (1, 1, 65, 33, 0x0000_ff7f, 254), (100, 10, 411, 80, 0x00ab_cdef, 77), (0, 0, 512, 96, 0, 0),
        ] {
            for i in 0..LARGE * HAUT {
                g.pose(SURFACE + 4 * i as u64, fond(i));
            }
            g.relit(SURFACE);
            g.vidange();
            let r = Fondu { adresse: MC + ZONE + SURFACE + 4 * (y * LARGE + x) as u64, ligne: 4 * LARGE, largeur, hauteur, rgb, opacite };
            soumet(g, &r.commandes(MC + ZONE + PROGRAMME).ok_or("rectangle")?, 500)?;
            g.relecture();
            for i in 0..LARGE * HAUT {
                let (px, py) = (i % LARGE, i / LARGE);
                let dedans = px >= x && px < x + largeur && py >= y && py < y + hauteur;
                let attendu = if dedans { crate::drivers::gfx::pixels::melange(fond(i), rgb, opacite) } else { fond(i) };
                let lu = g.relit(SURFACE + 4 * i as u64);
                if lu != attendu {
                    crate::serial_println!("BOUCHAUD_AMD_DESSIN faux x={} y={} lu={:#x} attendu={:#x} rectangle={:?}", px, py, lu, attendu, r);
                    return Err("point-faux");
                }
                points += 1;
            }
        }
        // Un ecran entier, dans la part de l'allocateur, que rien n'emploie encore.
        let ecran = Fondu { adresse: MC + LIBRE.0, ligne: 7680, largeur: 1920, hauteur: 1080, rgb: 0x0012_3456, opacite: 128 };
        let mut meilleur = u64::MAX;
        for _ in 0..20 {
            meilleur = meilleur.min(soumet(g, &ecran.commandes(MC + ZONE + PROGRAMME).ok_or("ecran")?, 500)?);
        }
        Ok((points, meilleur))
    }

    pub(in super::super) fn place(g: Gpu, ou: u64, programme: &[u8]) {
        for (i, m) in programme.chunks_exact(4).enumerate() {
            g.pose(ou + 4 * i as u64, u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
        }
    }

    /// Floute hors ecran, compare a `atelier::flou` : le flou seul, puis la
    /// suite complete du bureau (reduction, flou, agrandissement). Rend
    /// `(points compares, duree d'un ecran 1920 x 1080 floute)` en ns.
    pub(in super::super) fn floute(g: Gpu) -> Result<(u32, u64), &'static str> {
        use crate::gui::atelier::flou;
        type Mots = alloc::vec::Vec<u32>;
        const SURFACE: u64 = 26 << 20;
        const AUTRE: u64 = 27 << 20;
        const PETITE: u64 = 28 << 20;
        const PETITE_AUTRE: u64 = 29 << 20;
        let ou = |i: u64| MC + ZONE + FLOU + 0x400 * i;
        for (i, p) in [BOITE_LIGNE, BOITE_COLONNE, REDUIT, AGRANDIT].iter().enumerate() {
            place(g, FLOU + 0x400 * i as u64, p);
        }
        let deux_passes = |b: Boite, s: &mut Mots| -> Option<()> {
            for _ in 0..2 {
                s.extend_from_slice(&b.commandes(ou(0))?);
                s.extend_from_slice(&Boite { source: b.vers, vers: b.source, ..b }.commandes(ou(1))?);
            }
            Some(())
        };
        let complet = |e: Echelle, autre: u64, rayon: u32| -> Option<Mots> {
            let (largeur, hauteur) = e.reduite();
            let mut s = Mots::new();
            s.extend_from_slice(&e.reduit(ou(2))?);
            deux_passes(Boite { source: e.petite, vers: autre, ligne: 4 * largeur, largeur, hauteur, rayon }, &mut s)?;
            s.extend_from_slice(&e.agrandit(ou(3))?);
            Some(s)
        };
        let mut points = 0;
        // Facteur 1 : le flou seul.
        for (largeur, hauteur, rayon, f) in [(200u32, 96u32, 2u32, 1u32), (65, 70, 1, 1), (300, 40, 9, 1), (3, 3, 7, 1),
                                             (201, 97, 4, 4), (640, 90, 4, 4), (130, 67, 3, 8), (5, 7, 2, 2), (97, 200, 1, 16)] {
            let (l, h, n) = (largeur as usize, hauteur as usize, largeur * hauteur);
            let mut attendu: Mots = (0..n).map(|i| i.wrapping_mul(0x9e37_79b1) >> 8).collect();
            for (i, v) in attendu.iter().enumerate() {
                g.pose(SURFACE + 4 * i as u64, *v);
            }
            g.relit(SURFACE);
            g.vidange();
            let mut s = Mots::new();
            let grande = MC + ZONE + SURFACE;
            if f == 1 {
                flou::floute_pixels(&mut attendu, l, h, rayon as usize, 2);
                deux_passes(Boite { source: grande, vers: MC + ZONE + AUTRE, ligne: 4 * largeur, largeur, hauteur, rayon }, &mut s).ok_or("flou")?;
            } else {
                flou::floute_reduit(&mut attendu, l, h, f as usize, rayon as usize);
                let e = Echelle { grande, ligne: 4 * largeur, largeur, hauteur, petite: MC + ZONE + PETITE, f };
                s = complet(e, MC + ZONE + PETITE_AUTRE, rayon).ok_or("flou")?;
            }
            soumet(g, &s, 500)?;
            g.relecture();
            for (i, v) in attendu.iter().enumerate() {
                let lu = g.relit(SURFACE + 4 * i as u64);
                if lu != *v {
                    crate::serial_println!("BOUCHAUD_AMD_FLOU faux={}x{} rayon={} f={} rang={} lu={:#x} attendu={:#x}", l, h, rayon, f, i, lu, v);
                    return Err("flou-faux");
                }
            }
            points += n;
        }
        // Un ecran, comme le verre du bureau : f = 4, rayon 4.
        let e = Echelle { grande: MC + LIBRE.0, ligne: 7680, largeur: 1920, hauteur: 1080, petite: MC + LIBRE.0 + (16 << 20), f: 4 };
        let s = complet(e, MC + LIBRE.0 + (24 << 20), 4).ok_or("ecran")?;
        let mut meilleur = u64::MAX;
        for _ in 0..10 {
            meilleur = meilleur.min(soumet(g, &s, 500)?);
        }
        Ok((points, meilleur))
    }

    /// Une commande qui ne finira jamais, confiee sans attendre.
    pub(in super::super) fn confie_un_blocage(g: Gpu) -> Result<u32, &'static str> {
        g.pose(CIBLE, 0);
        g.relit(CIBLE);
        g.vidange();
        confie(g, &attend(MC + ZONE + CIBLE, 1))
    }

    /// Peint le fond vivant hors ecran, a plusieurs moments, et le compare en
    /// entier au processeur. Rend `(points compares, duree d'un ecran)` en ns.
    pub(in super::super) fn fond(g: Gpu) -> Result<(u32, u64), &'static str> {
        use crate::gui::atelier::fond_anime::{prepare, Champ};
        const L: usize = 1920;
        const H: usize = 1080;
        // La place du bureau, libre tant qu'il n'emploie pas le GPU.
        use super::super::bureau::{CALQUE, FLOUTEE, IMAGE, TABLES};
        const TABLE: u64 = TABLES[0];
        const SURFACE: u64 = 16 << 20;
        place(g, VIVANT, FOND);
        place(g, VITRE, VERRE);
        // Un calque quelconque : toutes les opacites, net et floute meles.
        const VITRINE: (u32, u32, u32, u32) = (1540, 54, 356, 356);
        let hasard = |i: u32| i.wrapping_mul(0x9e37_79b1) ^ i.wrapping_mul(0x85eb_ca77) >> 7;
        let mut floutee: alloc::vec::Vec<u32> = (0..(L * H) as u32).map(|i| hasard(i) >> 8).collect();
        // Comme toute image du fond : sans plafond, le calcul du processeur deborde.
        prepare(&mut floutee);
        for (i, v) in floutee.iter().enumerate() {
            g.pose_bureau(FLOUTEE + 4 * i as u64, *v);
        }
        let calque = |x: u32, y: u32| {
            let h = hasard(y * CALQUE_LIGNE + x);
            (h, h.count_ones() & 1 != 0)
        };
        for y in 0..VITRINE.3 {
            for x in 0..VITRINE.2 {
                let (argb, flou) = calque(x, y);
                let ou = CALQUE + 8 * (y * CALQUE_LIGNE + x) as u64;
                g.pose_bureau(ou, argb);
                g.pose_bureau(ou + 4, if flou { (FLOUTEE - IMAGE) as u32 } else { 0 });
            }
        }
        let mut image: alloc::vec::Vec<u32> = (0..(L * H) as u32).map(|i| i.wrapping_mul(0x9e37_79b1) >> 8).collect();
        prepare(&mut image);
        for (i, v) in image.iter().enumerate() {
            g.pose_bureau(IMAGE + 4 * i as u64, *v);
        }
        let mut champ = Champ::neuf(L, H);
        let mut attendu = alloc::vec![0u32; L];
        let (mut points, mut meilleur) = (0, u64::MAX);
        let tout = (0, 0, L as u32, H as u32);
        // (instant, souris, zone) ; hors de la zone, rien ne doit changer.
        for (i, (ms, souris, zone)) in [
            (0, (960, 540), tout), (3_000, (100, 1000), tout), (7_000, (1900, 200), (70, 48, 1851, 977)),
            (11_000, (640, 300), (0, 100, 1, 900)), (16_000, (960, 540), (1000, 31, 1064, 33)), (23_000, (5, 5), tout),
        ].into_iter().enumerate() {
            for pas in 0..20 {
                champ.avance_sur_grille((ms + pas * 60) * 1_000_000, souris, 0, Some(1));
            }
            for (k, v) in champ.table().enumerate() {
                g.pose_bureau(TABLE + 4 * k as u64, v as u32);
            }
            let temoin = 0x0100_0000 | i as u32;
            for p in 0..(L * H) as u64 {
                g.pose_bureau(SURFACE + 4 * p, temoin);
            }
            g.relit_bureau(SURFACE);
            g.vidange();
            let ou = MC + BUREAU;
            let f = Fond { image: ou + IMAGE, vers: ou + SURFACE, table: ou + TABLE, largeur: L as u32, hauteur: H as u32, colonnes: champ.colonnes() as u32 };
            let ns = soumet(g, &f.commandes(MC + ZONE + VIVANT, zone, None).ok_or("fond")?, 500)?;
            if zone == tout {
                meilleur = meilleur.min(ns);
            }
            g.relecture();
            for y in 0..H {
                attendu.fill(temoin);
                if (zone.1..zone.3).contains(&(y as u32)) {
                    champ.ligne(&image, zone.0 as usize, y, &mut attendu[zone.0 as usize..zone.2 as usize]);
                }
                // Relire la memoire graphique est lent : une image entiere, puis
                // un point sur 13 (tous les restes modulo 64 y passent).
                let pas = if i == 1 { 1 } else { 13 };
                for (x, v) in attendu.iter().enumerate().skip((y * L).next_multiple_of(pas) - y * L).step_by(pas) {
                    points += 1;
                    let lu = g.relit_bureau(SURFACE + 4 * (y * L + x) as u64);
                    if lu != *v {
                        crate::serial_println!("BOUCHAUD_AMD_FOND faux={} x={} y={} lu={:#x} attendu={:#x}", i, x, y, lu, v);
                        return Err("fond-faux");
                    }
                }
            }
            // Le verre par-dessus, en deux morceaux qui coupent un groupe.
            let (x0, y0, x1, y1) = (VITRINE.0, VITRINE.1, VITRINE.0 + VITRINE.2, VITRINE.1 + VITRINE.3);
            for morceau in [(x0, y0, x0 + 101, y1), (x0 + 101, y0, x1, y1)] {
                let pose = Calque { ecart: (CALQUE - IMAGE) as u32, ou: VITRINE };
                soumet(g, &f.commandes(MC + ZONE + VITRE, morceau, Some(pose)).ok_or("verre")?, 500)?;
            }
            g.relecture();
            let (mut net, mut flou) = (alloc::vec![0u32; VITRINE.2 as usize], alloc::vec![0u32; VITRINE.2 as usize]);
            for y in y0..y1 {
                champ.ligne(&image, x0 as usize, y as usize, &mut net);
                champ.ligne(&floutee, x0 as usize, y as usize, &mut flou);
                for x in 0..VITRINE.2 {
                    let (argb, sous) = calque(x, y - y0);
                    let dessous = if sous { flou[x as usize] } else { net[x as usize] };
                    let v = crate::drivers::gfx::pixels::melange(dessous, argb & 0xff_ffff, argb >> 24);
                    let lu = g.relit_bureau(SURFACE + 4 * (y as u64 * L as u64 + (x0 + x) as u64));
                    points += 1;
                    if lu != v {
                        crate::serial_println!("BOUCHAUD_AMD_VERRE faux={} x={} y={} lu={:#x} attendu={:#x} calque={:#x}", i, x, y, lu, v, argb);
                        return Err("verre-faux");
                    }
                }
            }
        }
        Ok((points, meilleur))
    }

    /// Bloque la file pour de bon, la releve, et verifie qu'elle execute de
    /// nouveau. Rend `(remises a zero, releve la plus longue)` en ns.
    pub(in super::super) fn bloque(g: Gpu, fois: u32, releve: fn(Gpu) -> Result<(), &'static str>) -> Result<(u32, u64), &'static str> {
        let avant = REMISES.load(Relaxed);
        let mut pire = 0;
        for _ in 0..fois {
            g.pose(CIBLE, 0);
            g.relit(CIBLE);
            g.vidange();
            if soumet(g, &attend(MC + ZONE + CIBLE, 1), 20).is_ok() {
                return Err("blocage-manque");
            }
            let t = monotonic_ns();
            releve(g)?;
            pire = pire.max(monotonic_ns() - t);
        }
        Ok((REMISES.load(Relaxed) - avant, pire))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paquets_de_reference() {
        // Valeurs calculees a la main depuis les macros de soc15d.h.
        assert_eq!(VIDE, 0xffff_1000);
        assert_eq!(ecrit(0xf4_1234_5678, 7), [0xc003_3700, 0x0010_0500, 0x1234_5678, 0xf4, 7]);
        assert_eq!(attend(0x1_0000_0040, 1), [0xc005_3c00, 0x13, 0x40, 1, 1, 0xffff_ffff, 0x20]);
        assert_eq!(borne(0x1_0000_0040, 9), [0xc006_4900, 0x0023_8514, 0x2000_0000, 0x40, 1, 9, 0, 0]);
    }

    #[test]
    fn soumission_en_blocs_entiers() {
        assert_eq!([1, 256, 257, 2048].map(longueur), [Some(256), Some(256), Some(512), Some(2048)]);
        assert_eq!([0, 2049, usize::MAX].map(longueur), [None; 3]);
    }
}
