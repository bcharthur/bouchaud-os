//! L'anneau graphique du GPU AMD, et son premier triangle (etape 9 de
//! `PILOTE_AMD_3D.md`) : sommets, decoupage en pixels et couleurs sont faits
//! par le materiel, hors ecran, puis compares au dessin du processeur.
//!
//! Sources, MIT : Linux v6.12, amdgpu -- gfx_v9_0.c (`cp_gfx_resume`,
//! `cp_gfx_start`), soc15d.h, gc_9_1_offset.h, gc_9_1_sh_mask.h,
//! vega10_enum.h ; Mesa 24.2 -- si_state.c, si_state_shaders.cpp.

use super::calcul::paquet;

/// Etat de depart des registres de contexte (`tools/gpu/etat_initial.py`).
pub const ETAT_INITIAL: &[u8] = include_bytes!("programmes/etat_initial.bin");
pub const SOMMETS: &[u8] = include_bytes!("programmes/sommets.bin");
pub const PIXELS: &[u8] = include_bytes!("programmes/pixels.bin");

/// Un sommet : position avant division (x y z w), couleur (r v b a).
pub type Sommet = [f32; 8];

/// Une image ARGB lineaire, et ce qu'on y dessine.
#[derive(Clone, Copy, Debug)]
pub struct Dessin {
    /// Alignee sur 256 ; largeur multiple de 64, lignes sans vide.
    pub image: u64,
    pub largeur: u32,
    pub hauteur: u32,
    pub sommets: u64,
    /// Nombre de sommets ; trois par triangle.
    pub nombre: u32,
    /// Programmes places, alignes sur 256.
    pub programme_sommets: u64,
    pub programme_pixels: u64,
    pub profondeur: Option<Profondeur>,
}

/// Le tampon de profondeur, un flottant par point. Le materiel le veut en
/// damier de 64 Kio, jamais lineaire : il ne se lit pas directement.
#[derive(Clone, Copy, Debug)]
pub struct Profondeur {
    /// Alignee sur 64 Kio ; largeur de l'image multiple de 128.
    pub tampon: u64,
    /// Vrai : seul le point le plus proche reste. Faux : tout s'ecrit, pour
    /// remplir le tampon.
    pub compare: bool,
}

/// Place du tampon de profondeur d'une image.
pub const fn octets_profondeur(largeur: u32, hauteur: u32) -> u64 {
    4 * largeur.next_multiple_of(128) as u64 * hauteur.next_multiple_of(128) as u64
}

/// Registres, par famille : adresse en octets, puis valeurs qui se suivent.
fn pose(mots: &mut impl FnMut(&[u32]), adresse: u32, valeurs: &[u32]) {
    let (ordre, base) = match adresse {
        0xb000..0xc000 => (0x76, 0xb000),
        0x2_8000..0x2_9000 => (0x69, 0x2_8000),
        _ => (0x79, 0x3_0000),
    };
    mots(&[paquet(ordre, valeurs.len() as u32), (adresse - base) / 4]);
    mots(valeurs);
}

impl Dessin {
    /// Les commandes du dessin. `None` : il n'a pas de sens.
    pub fn commandes(&self, mut mots: impl FnMut(&[u32])) -> Option<()> {
        let Dessin { image, largeur: l, hauteur: h, sommets, nombre, programme_sommets: ps, programme_pixels: pp, profondeur } = *self;
        if (image | ps | pp) & 0xff != 0 || sommets & 3 != 0 || l % 64 != 0 || !(1..=8192).contains(&l)
            || !(1..=8192).contains(&h) || nombre == 0 || nombre % 3 != 0 || nombre > 1 << 20
            || profondeur.is_some_and(|z| z.tampon & 0xffff != 0 || l % 128 != 0)
        {
            return None;
        }
        let f = f32::to_bits;
        let coin = l | h << 16;
        const SANS_DECALAGE: u32 = 1 << 31;
        let m = &mut mots;
        // Contexte neuf, caches de programme et de donnees relus.
        m(&[paquet(0x28, 1), 1 << 31, 1 << 31, paquet(0x12, 0), 0]);
        m(&[paquet(0x58, 5), 1 << 29 | 1 << 27 | 1 << 23 | 1 << 22 | 1 << 18, u32::MAX, 0xff_ffff, 0, 0, 10]);

        // Profondeur : flottants de 32 bits, sans resume (HTILE).
        pose(m, 0x2_8000, &[0, 0, 0, 2 | 2 << 2 | 2 << 4, 0]);
        match profondeur {
            None => {
                pose(m, 0x2_8038, &[0, 0]);
                pose(m, 0x2_8800, &[0]);
            }
            Some(Profondeur { tampon: z, compare }) => {
                let base = [(z >> 8) as u32, (z >> 40) as u32];
                pose(m, 0x2_801c, &[(l - 1) | (h - 1) << 16]);
                pose(m, 0x2_8038, &[3 | 8 << 4, 0, base[0], base[1], 0, 0, base[0], base[1], 0, 0]);
                pose(m, 0x2_8068, &[l - 1, 0]);
                pose(m, 0x2_8800, &[1 << 1 | 1 << 2 | if compare { 1 } else { 7 } << 4]);
            }
        }
        pose(m, 0x2_880c, &[1 << 4 | 1 << 15]);

        // Couleur : une image de 8 bits par canal, bleu en premier, lineaire.
        pose(m, 0x2_8238, &[0xf, 0xf]);
        pose(m, 0x2_8754, &[0, 0, 0]);
        pose(m, 0x2_8780, &[0]);
        pose(m, 0x2_87a0, &[l - 1]);
        pose(m, 0x2_8808, &[1 | 1 << 4 | 0xcc << 16]);
        pose(m, 0x2_8c60, &[
            (image >> 8) as u32, (image >> 40) as u32, (h - 1) | (l - 1) << 14, 0,
            0xa << 2 | 1 << 11 | 1 << 15 | 1 << 17, 1 << 28, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);

        // Fenetre : de [-1, 1] aux pixels, y vers le bas ; rien n'en deborde.
        pose(m, 0x2_8030, &[0, coin]);
        pose(m, 0x2_8200, &[0, SANS_DECALAGE, coin, 0xffff]);
        pose(m, 0x2_8230, &[0xaaaa_aaaa, 0]);
        pose(m, 0x2_8240, &[SANS_DECALAGE, coin]);
        pose(m, 0x2_8250, &[SANS_DECALAGE, coin]);
        pose(m, 0x2_82d0, &[0, f(1.0)]);
        let (dx, dy) = (l as f32 / 2.0, h as f32 / 2.0);
        pose(m, 0x2_843c, &[f(dx), f(dx), f(dy), f(dy), f(1.0), 0]);

        // Geometrie : triangles pleins, deux faces ; centre des pixels a un
        // demi, positions au 1/256 ; marge de garde avant decoupe.
        pose(m, 0x2_8810, &[1 << 19 | 1 << 24, 0, 0x43f, 0, 0]);
        pose(m, 0x2_882c, &[1 << 30 | 1 << 31, 0]);
        pose(m, 0x2_8a40, &[0]);
        pose(m, 0x2_8a48, &[1 << 1 | 1 << 5, 1 | 1 << 2 | 3 << 4 | 1 << 7 | 1 << 8 | 1 << 17 | 1 << 25 | 1 << 26 | 7 << 28]);
        pose(m, 0x2_8a84, &[0]);
        pose(m, 0x2_8aa0, &[1]);
        pose(m, 0x2_8aac, &[1]);
        pose(m, 0x2_8ab4, &[0]);
        pose(m, 0x2_8b54, &[2 << 15]);
        pose(m, 0x2_8b94, &[0, 0]);
        let garde = f(30_000.0 / l.max(h) as f32);
        pose(m, 0x2_8bdc, &[0, 0, 1 | 2 << 1 | 5 << 3, garde, f(1.0), garde, f(1.0)]);
        pose(m, 0x2_8c38, &[u32::MAX, u32::MAX, 0, 3 | 1 << 18, 1023 << 16 | 0xf, 1 << 20]);
        pose(m, 0x2_8c58, &[14, 16]);

        // Programmes : position sur quatre nombres, un attribut, une couleur.
        pose(m, 0x2_8644, &[0]);
        pose(m, 0x2_86c4, &[0]);
        pose(m, 0x2_86cc, &[2, 2, 0, 1]);
        pose(m, 0x2_86e0, &[2 << 16 | 1 << 24]);
        pose(m, 0x2_870c, &[4, 0, 9]);
        let registres = 12 << 6 | 0xc0 << 12 | 1 << 21;
        pose(m, 0xb01c, &[0xffff | 0x3f << 16]);
        pose(m, 0xb020, &[(pp >> 8) as u32, (pp >> 40) as u32, 1 | registres, 0]);
        pose(m, 0xb118, &[0xffff | 0x3f << 16, 0]);
        pose(m, 0xb120, &[(ps >> 8) as u32, (ps >> 40) as u32, 2 | registres, 2 << 1]);
        pose(m, 0xb130, &[sommets as u32, (sommets >> 32) as u32]);

        // Le dessin : une liste de triangles, sans index.
        pose(m, 0x3_0920, &[u32::MAX, 0, 0]);
        pose(m, 0x3_0a00, &[0, 0]);
        // Ces deux-la portent un rang dans le paquet (`SET_UCONFIG_REG_INDEX`).
        m(&[paquet(0x7a, 1), 0x908 / 4 | 1 << 28, 4]);
        m(&[paquet(0x7a, 1), 0x960 / 4 | 4 << 28, 127 | 1 << 20 | 3 << 21]);
        pose(m, 0x3_0968, &[0]);
        m(&[paquet(0x2f, 0), 1, paquet(0x2d, 1), nombre, 2]);
        Some(())
    }
}

/// Le triangle, sommets au 1/256 de pixel, couvre-t-il le centre du pixel ?
/// Regle du materiel : un bord partage appartient au triangle dont il est le
/// bord du haut ou de gauche.
pub fn couvre(t: &[(i32, i32); 3], x: i32, y: i32) -> bool {
    let (px, py) = (256 * x as i64 + 128, 256 * y as i64 + 128);
    let bord = |a: (i32, i32), b: (i32, i32), x: i64, y: i64| {
        (b.0 as i64 - a.0 as i64) * (y - a.1 as i64) - (b.1 as i64 - a.1 as i64) * (x - a.0 as i64)
    };
    let aire = bord(t[0], t[1], t[2].0 as i64, t[2].1 as i64);
    if aire == 0 {
        return false;
    }
    let t = if aire > 0 { *t } else { [t[0], t[2], t[1]] };
    (0..3).all(|i| {
        let (a, b) = (t[i], t[(i + 1) % 3]);
        let haut_ou_gauche = b.1 < a.1 || (b.1 == a.1 && b.0 > a.0);
        let e = bord(a, b, px, py);
        e > 0 || (e == 0 && haut_ou_gauche)
    })
}

#[cfg(not(test))]
pub(super) use materiel::{arrete, essaie, etat, prepare, Anneau, SAUTS, SAUTS_OCTETS};
#[cfg(not(test))]
mod materiel {
    use super::*;
    use super::super::acces::{jusqua, pause, Gpu};
    use super::super::calcul::{borne, ecrit, place};
    use super::super::espace::{Espace, Tables, ECRIT as INSCRIT, EXECUTE, LIT, PAGE};
    use super::super::memoire::{decode_faute, HUB_GFX, MC, ZONE};
    use alloc::vec::Vec;
    use crate::kernel::timer::monotonic_ns;

    const G0: usize = 0x2000;
    const G1: usize = 0xa000;
    /// CP_ME_CNTL. Pour CE, PFP et ME : arret, remise a zero des deux fils et
    /// cache d'instructions a relire. Sans les deux derniers (Linux v6.14,
    /// `cp_gfx_enable`), PFP et ME ne repartent pas apres le chargement.
    const CHOIX: usize = G0 + 0x22;
    const ME: usize = G0 + 0x1b6;
    pub(in super::super) const ARRETS: u32 = 1 << 24 | 1 << 26 | 1 << 28 | 0x3f << 16 | 1 << 4 | 1 << 6 | 1 << 8;
    /// Les commandes se completent au bloc de lecture, de mots vides.
    const BLOC: usize = 256;
    const VIDE: u32 = 0xffff_1000;
    const ANNEAU: u64 = 4096;
    // Dans la zone du pilote, apres la file de calcul.
    const BASE: u64 = (30 << 20) + 0x1_0000;
    const LU: u64 = BASE + 0x4000;
    const ECRIT: u64 = BASE + 0x4020;
    const BORNE: u64 = BASE + 0x4040;
    const CIBLE: u64 = BASE + 0x4080;
    const PROGRAMMES: [u64; 2] = [BASE + 0x5000, BASE + 0x5100];
    const INITIAL: u64 = BASE + 0x6000;
    /// Les commandes d'un client, puis les tables de son espace.
    const TAMPON: u64 = BASE + 0x1_0000;
    const TAMPON_OCTETS: u64 = 0x4000;
    const TABLES: core::ops::Range<u64> = BASE + 0x2_0000..BASE + 0x6_0000;
    const _: () = assert!(SAUTS + SAUTS_OCTETS <= TAMPON && TAMPON + TAMPON_OCTETS <= TABLES.start && TABLES.end <= 31 << 20);
    const IMAGE: u64 = 26 << 20;
    const POINTS: u64 = 27 << 20;
    const PROFONDEUR: u64 = 28 << 20;
    const _: () = assert!(PROFONDEUR + octets_profondeur(L, H) <= BASE);
    /// Rang de notre sonnette dans la page, celui de Linux.
    const SONNETTE: u32 = 0x116;
    const L: u32 = 512;
    const H: u32 = 256;

    /// L'anneau, tant que l'essai dure.
    pub(in super::super) struct Anneau {
        g: Gpu,
        /// Pour qui sont les dessins, et d'ou il voit la zone du pilote.
        vmid: u32,
        vue: u64,
        position: u64,
        numero: u32,
    }

    /// Fige les processeurs graphiques. Sans danger s'ils le sont deja.
    pub(in super::super) fn arrete(g: Gpu) { fige(g, ARRETS); }
    fn fige(g: Gpu, bits: u32) {
        g.maj(ME, bits, bits);
        g.lit(ME);
        pause(1);
    }

    pub(in super::super) fn etat(g: Gpu, quand: &str) {
        let l = |r: usize| g.lit(G0 + r);
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ETAT {} lu={:#x} ecrit={:#x} me={:#x} arrets={:#x}/{:#x}/{:#x} occupe={:#x} cpf={:#x} grbm={:#x}/{:#x}/{:#x}",
            quand, l(0x1c0), l(0x1054), l(0x1b6), l(0x19d), l(0x19e), l(0x19c), l(0x19f), l(0x87), l(4), l(2), l(5));
        // Ou en est chaque processeur, et le dernier paquet qu'il a lu.
        for (nom, compteur, entete) in [("ce", 0x1a7, 0x1a4), ("pfp", 0x1a5, 0x1a2), ("me", 0x1a6, 0x1a1)] {
            let pcs: [u32; 6] = core::array::from_fn(|_| { pause(1); l(compteur) });
            // Chaque lecture depile un des huit derniers en-tetes.
            let paquets: [u32; 8] = core::array::from_fn(|_| l(entete));
            crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ETAT {} pc={:x?} paquets={:x?}", nom, pcs, paquets);
        }
        // Depart des trois processeurs, seuils, contexte, traducteur, file.
        let bas = [0x10a3, 0x10a4, 0x10a5, 0x1d9, 0x1dd, 0x1e6, 0x1b8, 0x1069, 0x1078, 0x1079, 0x103c, 0x11b4,
            0x105e, 0x11a3, 0x1050, 0x1038, 0x10ae, 0x104b, 0x10b3, 0x10b8, 0x106a, 0x88, 0x89, 0x22];
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ETAT registres={:x?}", bas.map(l));
        let haut = [0x4c00, 0x4c04, 0x4c05, 0x4c43, 0x4c48, 0x4c49, 0x4cc5, 0x208d, 0x208e, 0x20ec, 0x20ed, 0x2200];
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ETAT hauts={:x?}", haut.map(|r| g.lit(G1 + r)));
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ETAT cp={:#x} erreur={:#x} files={:#x}/{:#x}/{:#x}/{:#x}",
            l(0x1a0), l(0x103b), l(0x1e0), l(0x1e3), l(0x1e5), l(0x1da));
    }

    /// Les paquets de l'etat que CLEAR_STATE rend.
    fn etat_initial() -> Vec<u32> {
        let mut m = Vec::with_capacity(1024);
        m.extend_from_slice(&[paquet(0x4a, 0), 2 << 28, paquet(0x28, 1), 1 << 31, 1 << 31]);
        m.extend(ETAT_INITIAL.chunks_exact(4).map(|o| u32::from_le_bytes([o[0], o[1], o[2], o[3]])));
        m.extend_from_slice(&[paquet(0x4a, 0), 3 << 28, paquet(0x12, 0), 0]);
        m
    }

    /// Ou le RLC trouve les tables de saut des processeurs (`cp_table`).
    pub(in super::super) const SAUTS: u64 = BASE + 0x8000;
    pub(in super::super) const SAUTS_OCTETS: u64 = 0x8000;

    /// Ce que Linux ecrit entre les microcodes et le depart du RLC, dans son
    /// ordre, releve sur cette puce : `gfx_v9_0_constants_init`, puis
    /// `gfx_v9_0_init_csb` et `gfx_v9_0_init_pg`. Le RLC est arrete.
    pub(in super::super) fn prepare(g: Gpu) {
        g.ecrit(G0, 0xff);
        for vmid in 0..16 {
            g.ecrit(CHOIX, vmid << 4);
            g.ecrit(G0 + 0x30d, 3 << 3);
            g.ecrit(G0 + 0x30a, match vmid { 0 => 0, 1..=7 => 0x2000_1000, _ => 0x6000_6000 });
        }
        g.ecrit(CHOIX, 0);
        // Memoires partagees (GDS, GWS, OA) : rien pour personne.
        for vmid in 1..16 {
            for reg in [0x1300 + 2 * vmid, 0x1301 + 2 * vmid, 0x1320 + vmid, 0x1330 + vmid] {
                g.ecrit(G0 + reg, 0);
            }
        }
        g.ecrit(G0 + 0x106a, 0);
        g.ecrit(G1 + 0x4c49, 0);
        let m = etat_initial();
        for (i, v) in m.iter().enumerate() {
            g.pose(INITIAL + 4 * i as u64, *v);
        }
        g.relit(INITIAL);
        g.vidange();
        let mc = MC + ZONE + INITIAL;
        g.ecrit(G1 + 0x4ca3, (mc >> 32) as u32);
        g.ecrit(G1 + 0x4ca2, mc as u32);
        g.ecrit(G1 + 0x4ca4, m.len() as u32);
        g.maj(G1 + 0x4c80, 3, 3);
        g.ecrit(G1 + 0x4c1e, ((MC + ZONE + SAUTS) >> 8) as u32);
        g.maj(G0 + 0x1c2, 0xffff_0000, 0x60 << 16);
        g.ecrit(G1 + 0x4c4d, 0x4010_1010);
        g.maj(G1 + 0x4c1f, 0xff00, 4 << 8);
        g.maj(G1 + 0x4c78, 0xff, 0xff);
        g.maj(G1 + 0x4c55, 0x7_fff8, 0x55f0 << 3);
    }

    impl Anneau {
        /// `gfx_v9_0_cp_gfx_resume`. La position s'annonce par la sonnette : par le
        /// registre, comme le permet la documentation, l'anneau ne part pas.
        pub(in super::super) fn ouvre(g: Gpu) -> Result<Anneau, &'static str> {
            for o in (0..0x6000).step_by(4) {
                g.pose(BASE + o, 0);
            }
            g.relit(BASE);
            g.vidange();
            let mc = MC + ZONE;
            for (reg, v) in [
                (0x1c1, 0), (0x1051, 0),
                // 2^(11+1) mots, position rendue tous les 2^(9+1).
                (0x1041, 11 | 9 << 8), (0x1054, 0), (0x1055, 0),
                (0x1043, (mc + LU) as u32), (0x1044, ((mc + LU) >> 32) as u32 & 0xffff),
                (0x1046, (mc + ECRIT) as u32), (0x1047, ((mc + ECRIT) >> 32) as u32),
            ] {
                g.ecrit(G0 + reg, v);
            }
            pause(1);
            g.ecrit(G0 + 0x1041, 11 | 9 << 8);
            g.ecrit(G0 + 0x1040, ((mc + BASE) >> 8) as u32);
            g.ecrit(G0 + 0x10b1, ((mc + BASE) >> 40) as u32);
            g.maj(G0 + 0x1059, 1 << 30 | 0x0fff_fffc, 1 << 30 | SONNETTE << 2);
            g.ecrit(G0 + 0x105a, SONNETTE << 2);
            g.ecrit(G0 + 0x105b, 0x0fff_fffc);
            g.ecrit(G0 + 0x10ae, 7);
            g.ecrit(G0 + 0x104b, 1);
            // Les trois processeurs partent ensemble.
            g.ecrit(ME, 0);
            g.ecrit(super::super::calcul::MEC, 0);
            let mut a = Anneau { g, vmid: 0, vue: MC + ZONE, position: 0, numero: 0 };
            // L'etat que CLEAR_STATE rendra, puis le partage du moteur constant :
            // la premiere commande de Linux.
            let mut m = etat_initial();
            m.extend_from_slice(&[paquet(0x11, 2), 3, 0x8000, 0x8000]);
            m.extend_from_slice(&[paquet(0x79, 1), 0x90c / 4 | 2 << 28, 0]);
            m.resize(m.len().next_multiple_of(BLOC), VIDE);
            a.pousse(&m);
            if !jusqua(100, || g.lit(G0 + 0x1c0) as u64 == a.position) {
                etat(g, "etat-initial");
                return Err("anneau-non-lu");
            }
            let mut mot = ecrit(mc + CIBLE, 0xcafe_f00d);
            mot[1] |= 1 << 30;
            let mut bloc = [VIDE; BLOC];
            bloc[..mot.len()].copy_from_slice(&mot);
            a.pousse(&bloc);
            if !jusqua(100, || { g.relecture(); g.relit(CIBLE) == 0xcafe_f00d }) {
                etat(g, "pfp");
                return Err("pfp-muet");
            }
            // Un mot par le chemin entier, puis sa borne.
            a.soumet(&ecrit(mc + CIBLE, 0xdead_beef), 500)?;
            if g.relit(CIBLE) != 0xdead_beef {
                return Err("mot-faux");
            }
            crate::serial_println!("BOUCHAUD_AMD_ANNEAU ouvert=1 mot=juste");
            Ok(a)
        }

        /// Avance l'anneau de `mots`, un nombre entier de blocs.
        fn pousse(&mut self, mots: &[u32]) {
            let g = self.g;
            for v in mots {
                g.pose(BASE + 4 * (self.position % ANNEAU), *v);
                self.position += 1;
            }
            g.relit(BASE);
            g.vidange();
            g.pose(ECRIT, self.position as u32);
            g.pose(ECRIT + 4, (self.position >> 32) as u32);
            g.relit(ECRIT);
            g.vidange();
            super::super::calcul::sonne(SONNETTE, self.position);
        }

        /// Confie des commandes et attend leur borne ; rend l'attente en ns.
        pub(in super::super) fn numero(&self) -> u32 { self.numero }
        /// Numero du dernier travail fini.
        pub(in super::super) fn fini(&self) -> u32 {
            self.g.relecture();
            self.g.relit(BORNE)
        }
        /// Confie des commandes et rend leur numero, sans les attendre. A
        /// l'appelant de ne pas depasser l'anneau : seize blocs.
        pub(in super::super) fn confie(&mut self, commandes: &[u32]) -> Result<u32, &'static str> {
            let fin = borne(MC + ZONE + BORNE, self.numero.wrapping_add(1));
            let utiles = commandes.len() + fin.len();
            let total = utiles.next_multiple_of(BLOC);
            if total > ANNEAU as usize / 2 {
                return Err("trop-long");
            }
            let mut mots = Vec::with_capacity(total);
            mots.extend(commandes.iter().chain(&fin));
            mots.resize(total, VIDE);
            self.numero = self.numero.wrapping_add(1);
            self.pousse(&mots);
            Ok(self.numero)
        }
        fn soumet(&mut self, commandes: &[u32], delai_ms: u64) -> Result<u64, &'static str> {
            let g = self.g;
            let t = monotonic_ns();
            let numero = self.confie(commandes)?;
            if jusqua(delai_ms, || self.fini() == numero) {
                return Ok(monotonic_ns() - t);
            }
            // Avant toute relance, qui l'effacerait.
            crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ETAT vmid={} faute={:x?}", self.vmid, HUB_GFX.faute(g).map(|(s, a)| (decode_faute(s), a)));
            etat(g, "muet");
            Err("anneau-muet")
        }

        /// Dessine `sommets` sur un fond connu.
        fn dessine(&mut self, sommets: &[Sommet]) -> Result<u64, &'static str> {
            for i in 0..(L * H) as u64 {
                self.g.pose(IMAGE + 4 * i, FOND);
            }
            self.ajoute(sommets, None)
        }

        /// Dessine `sommets` par-dessus l'image.
        fn ajoute(&mut self, sommets: &[Sommet], profondeur: Option<Profondeur>) -> Result<u64, &'static str> {
            let g = self.g;
            for (i, v) in sommets.iter().flatten().enumerate() {
                g.pose(POINTS + 4 * i as u64, v.to_bits());
            }
            g.relit(POINTS);
            g.vidange();
            let vue = self.vue;
            let d = Dessin {
                image: vue + IMAGE, largeur: L, hauteur: H, sommets: vue + POINTS, nombre: sommets.len() as u32,
                programme_sommets: vue + PROGRAMMES[0], programme_pixels: vue + PROGRAMMES[1], profondeur,
            };
            let mut m = Vec::with_capacity(512);
            d.commandes(|v| m.extend_from_slice(v)).ok_or("dessin")?;
            let ns = self.execute(m)?;
            g.relecture();
            Ok(ns)
        }

        /// Execute des commandes pour leur proprietaire. Celles d'un client
        /// restent dans sa memoire : l'anneau ne fait que les designer.
        fn execute(&mut self, mut m: Vec<u32>) -> Result<u64, &'static str> {
            if self.vmid == 0 {
                return self.soumet(&m, 500);
            }
            m.resize(m.len().next_multiple_of(8), VIDE);
            if 4 * m.len() as u64 > TAMPON_OCTETS {
                return Err("trop-long");
            }
            for (i, v) in m.iter().enumerate() {
                self.g.pose(TAMPON + 4 * i as u64, *v);
            }
            self.g.relit(TAMPON);
            self.g.vidange();
            let ou = self.vue + TAMPON;
            self.soumet(&[paquet(0x3f, 2), ou as u32, (ou >> 32) as u32, m.len() as u32 | self.vmid << 24], 500)
        }
    }

    const FOND: u32 = 0x0012_3456;

    /// Un sommet pose au 1/256 de pixel, exactement.
    fn sommet((x, y): (i32, i32), couleur: [f32; 4]) -> Sommet {
        let place = |v: i32, taille: u32| v as f32 / (128 * taille) as f32 - 1.0;
        [place(x, L), place(y, H), 0.0, 1.0, couleur[0], couleur[1], couleur[2], couleur[3]]
    }

    /// Ouvre l'anneau, ecrit un mot, puis dessine et compare chaque point :
    /// un triangle, des triangles quelconques qui se recouvrent, un degrade.
    /// Rend `(triangles, points compares, duree du premier dessin en ns)`.
    pub(in super::super) fn essaie(g: Gpu) -> Result<(u32, u32, u64), &'static str> {
        let mut a = Anneau::ouvre(g)?;
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU etat_initial=accepte");
        programmes(g);

        let mut graine = 0x2545_f491u32;
        let mut hasard = |n: u32| {
            graine ^= graine << 13;
            graine ^= graine >> 17;
            graine ^= graine << 5;
            graine % n
        };
        let mut triangles = Vec::new();
        triangles.push(([(256 * 100, 256 * 20), (256 * 400, 256 * 128), (256 * 60, 256 * 230)], 0xffff_8000u32));
        let premier = triangles.clone();
        // Certains debordent de l'image, d'autres sont minuscules ; un sur deux
        // partage un bord avec le precedent.
        for i in 0..200u32 {
            let etendue = [1 << 17, 1 << 13, 1 << 10][i as usize % 3];
            let centre = (hasard(L * 256) as i32, hasard(H * 256) as i32);
            let mut point = || (centre.0 + hasard(etendue) as i32 - etendue as i32 / 2, centre.1 + hasard(etendue) as i32 - etendue as i32 / 2);
            let t = [point(), point(), point()];
            let quatrieme = point();
            triangles.push((t, 0xff00_0000 | hasard(1 << 24)));
            triangles.push(([t[2], t[1], quatrieme], 0xff00_0000 | hasard(1 << 24)));
        }
        let (mut points, mut duree) = (0, 0);
        for (rang, lot) in [&premier, &triangles].into_iter().enumerate() {
            let sommets: Vec<Sommet> = lot.iter().flat_map(|(t, c)| {
                let c = [16, 8, 0, 24].map(|b| (c >> b & 0xff) as f32 / 255.0);
                t.map(|p| sommet(p, c))
            }).collect();
            let ns = a.dessine(&sommets)?;
            if rang == 0 { duree = ns; }
            let mut attendu = alloc::vec![FOND; (L * H) as usize];
            for (t, c) in lot {
                let bornes = |k: fn(&(i32, i32)) -> i32, taille: u32| {
                    let (min, max) = t.iter().map(k).fold((i32::MAX, i32::MIN), |b, v| (b.0.min(v), b.1.max(v)));
                    ((min >> 8).clamp(0, taille as i32), ((max >> 8) + 1).clamp(0, taille as i32))
                };
                let ((x0, x1), (y0, y1)) = (bornes(|p| p.0, L), bornes(|p| p.1, H));
                for y in y0..y1 {
                    for x in x0..x1 {
                        if couvre(t, x, y) {
                            attendu[y as usize * L as usize + x as usize] = *c;
                        }
                    }
                }
            }
            let mut faux = 0;
            for (i, v) in attendu.iter().enumerate() {
                let lu = g.relit(IMAGE + 4 * i as u64);
                points += 1;
                if lu != *v {
                    if faux < 8 {
                        crate::serial_println!("BOUCHAUD_AMD_TRIANGLE lot={} faux x={} y={} lu={:#x} attendu={:#x}", rang, i as u32 % L, i as u32 / L, lu, v);
                    }
                    faux += 1;
                }
            }
            crate::serial_println!("BOUCHAUD_AMD_TRIANGLE lot={} triangles={} faux={} ns={}", rang, lot.len(), faux, ns);
            if faux != 0 {
                return Err("triangle-faux");
            }
        }
        // Un degrade : rouge, vert et bleu purs aux trois coins. Le materiel
        // arrondit ses propres coordonnees : une unite d'ecart au plus.
        let t = premier[0].0;
        let coins = [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
        a.dessine(&[sommet(t[0], coins[0]), sommet(t[1], coins[1]), sommet(t[2], coins[2])])?;
        let aire = |a: (i32, i32), b: (i32, i32), c: (i32, i32)| (b.0 - a.0) as i64 * (c.1 - a.1) as i64 - (b.1 - a.1) as i64 * (c.0 - a.0) as i64;
        let total = aire(t[0], t[1], t[2]);
        let mut pire = 0;
        for y in 0..H as i32 {
            for x in 0..L as i32 {
                let lu = g.relit(IMAGE + 4 * (y as u64 * L as u64 + x as u64));
                points += 1;
                if !couvre(&t, x, y) {
                    if lu != FOND { return Err("degrade-deborde"); }
                    continue;
                }
                let p = (256 * x + 128, 256 * y + 128);
                for (k, decalage) in [(aire(p, t[1], t[2]), 16), (aire(p, t[2], t[0]), 8), (aire(p, t[0], t[1]), 0)] {
                    let voulu = ((k * 510 + total) / (2 * total)) as i32;
                    pire = pire.max(((lu >> decalage & 0xff) as i32 - voulu).abs());
                }
            }
        }
        crate::serial_println!("BOUCHAUD_AMD_TRIANGLE degrade ecart_max={}", pire);
        if pire > 1 { return Err("degrade-faux"); }
        points += profondeur(&mut a, &triangles[1..])?;
        points += client(&mut a, &triangles[1..])?;
        arrete(g);
        Ok((3 * triangles.len() as u32 + 4, points, duree))
    }

    /// Les tables d'un espace, dans la zone du pilote.
    struct Pages { g: Gpu, base: u64, libre: u64 }
    impl Tables for Pages {
        fn lit(&self, a: u64) -> u64 {
            let o = a - self.base;
            self.g.relit(o) as u64 | (self.g.relit(o + 4) as u64) << 32
        }
        fn ecrit(&mut self, a: u64, v: u64) {
            let o = a - self.base;
            self.g.pose(o, v as u32);
            self.g.pose(o + 4, (v >> 32) as u32);
        }
        fn prend(&mut self) -> Option<u64> {
            let o = self.libre;
            if o >= TABLES.end { return None; }
            self.libre += PAGE;
            for i in (0..PAGE).step_by(4) { self.g.pose(o + i, 0); }
            Some(self.base + o)
        }
    }

    fn programmes(g: Gpu) {
        place(g, PROGRAMMES[0], SOMMETS);
        place(g, PROGRAMMES[1], PIXELS);
    }

    /// Le meme dessin, par un client qui n'a que son espace d'adresses. Puis il
    /// sort de chez lui de trois facons : chacune doit fauter sous son nom, ne
    /// rien changer, et laisser une carte que l'on releve.
    fn client(a: &mut Anneau, triangles: &[([(i32, i32); 3], u32)]) -> Result<u32, &'static str> {
        const VMID: u32 = 1;
        // Sa vue de la zone, loin de toute adresse du noyau.
        const VUE: u64 = 0x12_3400_0000;
        let g = a.g;
        let mut t = Pages { g, base: HUB_GFX.base(g) + ZONE, libre: TABLES.start };
        let mut e = Espace::neuf(&mut t).ok_or("plus-de-tables")?;
        let image = 4 * (L * H) as u64;
        for (o, octets, droits) in [
            (IMAGE, image, LIT | INSCRIT), (PROFONDEUR, octets_profondeur(L, H), LIT | INSCRIT),
            (POINTS, 1 << 20, LIT), (PROGRAMMES[0], PAGE, LIT | EXECUTE), (TAMPON, TAMPON_OCTETS, LIT | EXECUTE),
        ] {
            let cible = t.base + o;
            e.projette(&mut t, VUE + o, octets, |d| cible + d, droits)?;
        }
        g.relit(TABLES.start);
        g.vidange();
        HUB_GFX.efface_faute(g);
        HUB_GFX.installe(g, VMID, e.racine())?;
        (a.vmid, a.vue) = (VMID, VUE);
        let points = profondeur(a, triangles)?;
        if let Some((statut, adresse)) = HUB_GFX.faute(g) {
            crate::serial_println!("BOUCHAUD_AMD_CLIENT faute_imprevue={:?} adresse={:#x}", decode_faute(statut), adresse);
            return Err("faute-imprevue");
        }
        g.pose(CIBLE, 0x5afe_5afe);
        let temoin = g.relit(POINTS);
        g.vidange();
        let mut relances = 0;
        for (nom, ou, cause) in [
            ("page-fermee", VUE + CIBLE, "page-absente"),
            ("adresse-du-noyau", MC + ZONE + CIBLE, "table"),
            ("lecture-seule", VUE + POINTS, "ecriture-interdite"),
        ] {
            HUB_GFX.efface_faute(g);
            // L'ecriture attend sa confirmation, qui ne viendra pas : le processeur
            // de commandes reste arrete, et le bloc entier doit repartir.
            let muet = match a.execute(ecrit(ou, 0xbad0_bad0).to_vec()) {
                Ok(_) => false,
                Err("anneau-muet") => true,
                Err(e) => return Err(e),
            };
            g.relecture();
            let faute = HUB_GFX.faute(g).map(|(s, p)| (decode_faute(s), p));
            crate::serial_println!("BOUCHAUD_AMD_CLIENT essai={} muet={} faute={:x?}", nom, muet, faute);
            if g.relit(CIBLE) != 0x5afe_5afe || g.relit(POINTS) != temoin {
                return Err("client-sorti");
            }
            if !faute.is_some_and(|(f, p)| f.vmid == VMID && f.ecriture && f.cause == cause && p == ou & !0xfff) {
                return Err("faute-mal-nommee");
            }
            if muet {
                super::super::gfx::rallume_anneau(g)?;
                *a = Anneau::ouvre(g)?;
                programmes(g);
                HUB_GFX.installe(g, VMID, e.racine())?;
                (a.vmid, a.vue) = (VMID, VUE);
                g.pose(CIBLE, 0x5afe_5afe);
                g.vidange();
                relances += 1;
            }
        }
        HUB_GFX.efface_faute(g);
        // Il dessine encore, puis son espace se ferme.
        let points = points + profondeur(a, &triangles[..40])?;
        (a.vmid, a.vue) = (0, MC + ZONE);
        HUB_GFX.ferme(g, VMID)?;
        crate::serial_println!("BOUCHAUD_AMD_CLIENT vmid={} tables={} refus=3 relances={}", VMID, e.tables().len(), relances);
        Ok(points)
    }

    /// Les memes triangles, inclines : le plus proche gagne en chaque point,
    /// quel que soit l'ordre du dessin. Rend le nombre de points compares.
    fn profondeur(a: &mut Anneau, triangles: &[([(i32, i32); 3], u32)]) -> Result<u32, &'static str> {
        let g = a.g;
        const LOIN: f64 = 1.0;
        let tampon = a.vue + PROFONDEUR;
        // Deux triangles couvrent l'image : fond connu, profondeur la plus lointaine.
        let (l, h) = (256 * L as i32, 256 * H as i32);
        let couleur = |c: u32| [16, 8, 0, 24].map(|b| (c >> b & 0xff) as f32 / 255.0);
        let fond: Vec<Sommet> = [(0, 0), (l, 0), (0, h), (l, 0), (l, h), (0, h)].map(|p| {
            let mut s = sommet(p, couleur(FOND));
            s[2] = LOIN as f32;
            s
        }).to_vec();
        // La profondeur d'un coin ne depend que de sa place : 3 a 15 seiziemes.
        let z = |i: usize, k: usize| (3 + (7 * i + 5 * k) % 13) as f64 / 16.0;
        let sommets: Vec<Sommet> = triangles.iter().enumerate().flat_map(|(i, (t, c))| {
            core::array::from_fn::<_, 3, _>(|k| {
                let mut s = sommet(t[k], couleur(*c));
                s[2] = z(i, k) as f32;
                s
            })
        }).collect();
        a.ajoute(&fond, Some(Profondeur { tampon, compare: false }))?;
        let ns = a.ajoute(&sommets, Some(Profondeur { tampon, compare: true }))?;
        let (mut faux, mut indecis, mut couverts) = (0u32, 0u32, 0u32);
        for y in 0..H as i32 {
            for x in 0..L as i32 {
                // Les deux profondeurs les plus proches : trop voisines, le
                // materiel et le calcul peuvent departager autrement.
                let (mut premier, mut second) = ((LOIN, FOND), LOIN);
                for (i, (t, c)) in triangles.iter().enumerate() {
                    if !couvre(t, x, y) { continue; }
                    let p = (256 * x + 128, 256 * y + 128);
                    let aire = |a: (i32, i32), b: (i32, i32), c: (i32, i32)| (b.0 - a.0) as i64 * (c.1 - a.1) as i64 - (b.1 - a.1) as i64 * (c.0 - a.0) as i64;
                    let poids = [aire(p, t[1], t[2]), aire(p, t[2], t[0]), aire(p, t[0], t[1])];
                    let v = (0..3).map(|k| poids[k] as f64 * z(i, k)).sum::<f64>() / aire(t[0], t[1], t[2]) as f64;
                    if v < premier.0 {
                        second = premier.0;
                        premier = (v, *c);
                    } else if v < second {
                        second = v;
                    }
                }
                if premier.1 != FOND { couverts += 1; }
                if second - premier.0 < 1e-4 && premier.1 != FOND {
                    indecis += 1;
                    continue;
                }
                let lu = g.relit(IMAGE + 4 * (y as u64 * L as u64 + x as u64));
                if lu != premier.1 {
                    if faux < 8 {
                        crate::serial_println!("BOUCHAUD_AMD_PROFONDEUR faux x={} y={} lu={:#x} attendu={:#x} z={}/{}", x, y, lu, premier.1, (premier.0 * 1e6) as u32, (second * 1e6) as u32);
                    }
                    faux += 1;
                }
            }
        }
        crate::serial_println!("BOUCHAUD_AMD_PROFONDEUR triangles={} couverts={} indecis={} faux={} ns={}", triangles.len(), couverts, indecis, faux, ns);
        if faux != 0 { return Err("profondeur-fausse"); }
        // Une preuve qui ecarte trop de points n'en est pas une.
        if indecis > L * H / 100 { return Err("profondeur-indecise"); }
        Ok(L * H - indecis)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: Dessin = Dessin {
        image: 0xf4_0000_0000, largeur: 512, hauteur: 256, sommets: 0xf4_0010_0000, nombre: 3,
        programme_sommets: 0xf4_0020_0000, programme_pixels: 0xf4_0020_0100, profondeur: None,
    };

    fn mots(d: Dessin) -> Option<Vec<u32>> {
        let mut m = Vec::new();
        d.commandes(|v| m.extend_from_slice(v)).map(|()| m)
    }

    /// Les paquets se suivent sans trou, et aucun registre ne sort de sa famille.
    fn parcourt(m: &[u32]) -> Vec<(u32, u32)> {
        let (mut i, mut registres) = (0, Vec::new());
        while i < m.len() {
            assert_eq!(m[i] >> 30, 3, "mot {}", i);
            let n = (m[i] >> 16 & 0x3fff) as usize + 1;
            let base = match m[i] >> 8 & 0xff { 0x69 => 0x2_8000, 0x76 => 0xb000, 0x79 | 0x7a => 0x3_0000, _ => 0 };
            if base != 0 {
                for k in 0..n - 1 {
                    let r = base + 4 * ((m[i + 1] & 0xffff) + k as u32);
                    assert!(r < base + 0x1000);
                    registres.push((r, m[i + 2 + k]));
                }
            }
            i += 1 + n;
        }
        assert_eq!(i, m.len());
        registres
    }

    #[test]
    fn dessin_de_reference() {
        let m = mots(D).unwrap();
        let r = parcourt(&m);
        let lit = |a: u32| r.iter().rev().find(|x| x.0 == a).unwrap().1;
        assert_eq!((lit(0x2_8c60), lit(0x2_8c64), lit(0x2_87a0)), (0xf400_0000, 0, 511));
        assert_eq!((lit(0xb020), lit(0xb120), lit(0xb130), lit(0xb134)), (0xf400_2001, 0xf400_2000, 0x10_0000, 0xf4));
        assert_eq!((lit(0x2_8be4), lit(0x2_8c44), lit(0x2_8c4c)), (0x2d, 0x4_0003, 1 << 20));
        assert_eq!((lit(0x3_0908), lit(0x3_0960)), (4, 0x70_007f));
        assert_eq!(m[m.len() - 3..], [0xc001_2d00, 3, 2]);
        // L'essai tient dans une moitie d'anneau, borne comprise.
        assert!(m.len() + 8 <= 2048);
    }

    #[test]
    fn profondeur_de_reference() {
        let z = |compare| Dessin { profondeur: Some(Profondeur { tampon: 0xf4_0120_0000, compare }), ..D };
        let m = mots(z(true)).unwrap();
        let r = parcourt(&m);
        let lit = |a: u32| r.iter().rev().find(|x| x.0 == a).unwrap().1;
        assert_eq!((lit(0x2_8038), lit(0x2_8040), lit(0x2_8044), lit(0x2_8050)), (0x83, 0xf401_2000, 0, 0xf401_2000));
        assert_eq!((lit(0x2_801c), lit(0x2_8068), lit(0x2_8800)), (0xff_01ff, 511, 0x16));
        assert_eq!(parcourt(&mots(z(false)).unwrap()).iter().rev().find(|x| x.0 == 0x2_8800).unwrap().1, 0x76);
        assert!(m.len() + 8 <= 2048);
        assert_eq!(octets_profondeur(512, 256), 512 * 1024);
    }

    #[test]
    fn dessins_refuses() {
        for d in [Dessin { image: D.image + 128, ..D }, Dessin { largeur: 500, ..D }, Dessin { hauteur: 0, ..D },
                  Dessin { nombre: 4, ..D }, Dessin { nombre: 0, ..D }, Dessin { programme_pixels: 0x80, ..D },
                  Dessin { profondeur: Some(Profondeur { tampon: 0x100, compare: true }), ..D },
                  Dessin { largeur: 192, profondeur: Some(Profondeur { tampon: 0, compare: true }), ..D }] {
            assert!(mots(d).is_none());
        }
    }

    #[test]
    fn etat_initial_entier() {
        let m: Vec<u32> = ETAT_INITIAL.chunks_exact(4).map(|o| u32::from_le_bytes(o.try_into().unwrap())).collect();
        assert_eq!(parcourt(&m).len(), 879);
    }

    #[test]
    fn un_bord_partage_n_a_qu_un_proprietaire() {
        // Un carre en deux triangles, dans les deux sens : chaque pixel une fois.
        let (a, b, c, d) = ((130, 200), (2690, 130), (2700, 2690), (128, 2600));
        for (t, u) in [([a, b, c], [a, c, d]), ([c, b, a], [d, c, a])] {
            for y in 1..9 {
                for x in 1..9 {
                    assert_eq!(couvre(&t, x, y) as u32 + couvre(&u, x, y) as u32, 1, "{} {}", x, y);
                }
            }
        }
        // Un bord exactement sur les centres : haut et gauche seulement.
        let t = [(128, 128), (128 + 1024, 128), (128, 128 + 1024)];
        assert!(couvre(&t, 0, 0) && couvre(&t, 3, 0) && !couvre(&t, 4, 0) && couvre(&t, 0, 3) && !couvre(&t, 0, 4) && !couvre(&t, 2, 2));
        assert!(!couvre(&[(0, 0), (512, 512), (1024, 1024)], 1, 1));
    }
}
