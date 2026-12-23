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
        let Dessin { image, largeur: l, hauteur: h, sommets, nombre, programme_sommets: ps, programme_pixels: pp } = *self;
        if (image | ps | pp) & 0xff != 0 || sommets & 3 != 0 || l % 64 != 0 || !(1..=8192).contains(&l)
            || !(1..=8192).contains(&h) || nombre == 0 || nombre % 3 != 0 || nombre > 1 << 20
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

        // Profondeur : aucune.
        pose(m, 0x2_8000, &[0, 0, 0, 2 | 2 << 2 | 2 << 4, 0]);
        pose(m, 0x2_8038, &[0, 0]);
        pose(m, 0x2_8800, &[0]);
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
pub(super) use materiel::{annonce_etat_initial, arrete, essaie, ARRETS, SEULS_ARRETS};
#[cfg(not(test))]
mod materiel {
    use super::*;
    use super::super::acces::{jusqua, pause, Gpu};
    use super::super::calcul::{borne, ecrit, place};
    use super::super::memoire::{MC, ZONE};
    use alloc::vec::Vec;
    use crate::kernel::timer::monotonic_ns;

    const G0: usize = 0x2000;
    const G1: usize = 0xa000;
    /// CP_ME_CNTL. Pour CE, PFP et ME : arret, remise a zero des deux fils et
    /// cache d'instructions a relire. Sans les deux derniers (Linux v6.14,
    /// `cp_gfx_enable`), PFP et ME ne repartent pas apres le chargement.
    const ME: usize = G0 + 0x1b6;
    /// Les trois arrets seuls (Linux jusqu'a v6.13) : bloc sortant d'une remise.
    pub(in super::super) const SEULS_ARRETS: u32 = 1 << 24 | 1 << 26 | 1 << 28;
    pub(in super::super) const ARRETS: u32 = 1 << 24 | 1 << 26 | 1 << 28 | 0x3f << 16 | 1 << 4 | 1 << 6 | 1 << 8;
    /// Les commandes se completent au bloc de lecture, de mots vides.
    const BLOC: usize = 256;
    const VIDE: u32 = 0xffff_1000;
    const ANNEAU: u64 = 4096;
    // Dans la zone du pilote, apres la file de calcul.
    const BASE: u64 = (30 << 20) + 0x1_0000;
    const LU: u64 = BASE + 0x4000;
    const BORNE: u64 = BASE + 0x4040;
    const CIBLE: u64 = BASE + 0x4080;
    const PROGRAMMES: [u64; 2] = [BASE + 0x5000, BASE + 0x5100];
    const INITIAL: u64 = BASE + 0x6000;
    const IMAGE: u64 = 26 << 20;
    const POINTS: u64 = 27 << 20;
    const L: u32 = 512;
    const H: u32 = 256;

    /// Registres de commande et leur valeur de depart documentee
    /// (`gc_9_0_default.h`), sans ceux dont la lecture a un effet.
    const DEPARTS: [(u16, u32); 109] = [
    (0x0, 0x18), (0x1, 0x20), (0x3, 0x0), (0x8, 0x0), (0xb, 0x100), (0xc, 0x1008), (0xd, 0x30), (0x16, 0x0),
    (0x17, 0x0), (0x18, 0x0), (0x19, 0x0), (0x1a, 0x0), (0x1b, 0x3ffff), (0x1c, 0x0), (0x1d, 0xffffffff), (0x1e, 0x0),
    (0x1f, 0x0), (0x19c, 0x0), (0x19d, 0x0), (0x19e, 0x0), (0x1b6, 0x15000000), (0x1b9, 0x0), (0x1bd, 0x10),
    (0x1d5, 0x30101010), (0x1d6, 0x40403030), (0x1d7, 0x804000), (0x1d9, 0x8040), (0x1de, 0x0), (0x1034, 0x0), (0x1035, 0x52c),
    (0x1036, 0x1020), (0x1037, 0x0), (0x1039, 0x0), (0x103a, 0x0), (0x103b, 0x0), (0x103c, 0x80), (0x103d, 0x80), (0x103e, 0x80),
    (0x1041, 0x400000), (0x1045, 0x0), (0x1049, 0x0), (0x104b, 0x0), (0x104c, 0x8081020), (0x104d, 0x2), (0x104e, 0x2), (0x104f, 0x2),
    (0x1050, 0x0), (0x1051, 0x0), (0x1052, 0x0), (0x1053, 0x0), (0x105e, 0x0), (0x105f, 0x0), (0x1061, 0x400000), (0x1066, 0x400000),
    (0x1069, 0x1), (0x106a, 0x0), (0x106b, 0x0), (0x106c, 0x0), (0x1078, 0x0), (0x1079, 0x20200), (0x107a, 0x0), (0x107b, 0x0),
    (0x107c, 0x0), (0x107d, 0x0), (0x1085, 0x0), (0x1086, 0x0), (0x1087, 0x0), (0x1088, 0x0), (0x1089, 0x0), (0x108a, 0x0),
    (0x108b, 0x0), (0x108c, 0x0), (0x1099, 0x8081020), (0x109a, 0x2), (0x109b, 0x2), (0x109c, 0x2), (0x109d, 0x2), (0x109e, 0x8081020),
    (0x109f, 0x2), (0x10a0, 0x2), (0x10a1, 0x2), (0x10a2, 0x2), (0x10a3, 0x0), (0x10a4, 0x0), (0x10a5, 0x0), (0x10a6, 0x0),
    (0x10a7, 0x0), (0x10a8, 0x2), (0x10a9, 0x2), (0x10aa, 0x2), (0x10ab, 0x2), (0x10ac, 0x2), (0x10ad, 0x750075), (0x10ae, 0x7),
    (0x10af, 0x40404040), (0x10b0, 0x40404040), (0x10b3, 0x0), (0x10b4, 0x0), (0x10b6, 0x0), (0x10b7, 0x0), (0x10b9, 0x0), (0x10ba, 0x0),
    (0x10bb, 0x0), (0x10bc, 0x0), (0x10bd, 0x0), (0x10be, 0x0), (0x11b7, 0x1f), (0x11b9, 0x0), (0x11ba, 0x0),
    ];

    /// De meme pour le microcontroleur du bloc (RLC), second segment.
    const DEPARTS_RLC: [(u16, u32); 129] = [
        (0x4c00, 0x1), (0x4c04, 0x0), (0x4c05, 0x0), (0x4c06, 0x20200), (0x4c08, 0x0), (0x4c09, 0x0), (0x4c0a, 0x0), (0x4c0e, 0x0),
        (0x4c0f, 0x0), (0x4c10, 0x0), (0x4c11, 0x0), (0x4c12, 0xffffffff), (0x4c13, 0x0), (0x4c15, 0x0), (0x4c16, 0x0), (0x4c17, 0x0),
        (0x4c18, 0x0), (0x4c19, 0x10), (0x4c1a, 0x18800), (0x4c1b, 0x0), (0x4c1c, 0x0), (0x4c1e, 0x0), (0x4c1f, 0x4), (0x4c28, 0xf),
        (0x4c29, 0x0), (0x4c2a, 0x0), (0x4c2b, 0x0), (0x4c40, 0x100016), (0x4c43, 0x0), (0x4c44, 0x8080808), (0x4c45, 0x1), (0x4c49, 0x1003c),
        (0x4c4a, 0x21711), (0x4c4b, 0xffffffff), (0x4c4c, 0xffffffff), (0x4c4d, 0x101010), (0x4c4e, 0x0), (0x4c4f, 0xffffffff), (0x4c50, 0x1), (0x4c51, 0x601008),
        (0x4c52, 0x400401), (0x4c53, 0x3), (0x4c54, 0x10), (0x4c55, 0x0), (0x4c56, 0x0), (0x4c5d, 0x0), (0x4c5e, 0x0), (0x4c5f, 0x0),
        (0x4c61, 0x0), (0x4c62, 0x0), (0x4c63, 0x0), (0x4c64, 0x0), (0x4c65, 0x0), (0x4c66, 0x0), (0x4c67, 0x0), (0x4c68, 0x0),
        (0x4c69, 0x0), (0x4c6a, 0x0), (0x4c76, 0x0), (0x4c77, 0x0), (0x4c78, 0x0), (0x4c79, 0x0), (0x4c7a, 0x0), (0x4c7b, 0x0),
        (0x4c7c, 0x0), (0x4c7d, 0x0), (0x4c7e, 0x0), (0x4c7f, 0x0), (0x4c80, 0x2), (0x4c87, 0x0), (0x4c88, 0x0), (0x4c89, 0x0),
        (0x4c8a, 0x0), (0x4c8b, 0x0), (0x4c8c, 0x0), (0x4c8d, 0x0), (0x4c8e, 0x0), (0x4c8f, 0x0), (0x4c90, 0x0), (0x4c91, 0x0),
        (0x4c92, 0x0), (0x4c9b, 0x0), (0x4c9c, 0x0), (0x4ca2, 0x0), (0x4ca3, 0x0), (0x4ca4, 0x0), (0x4ca9, 0x0), (0x4caa, 0x58504840),
        (0x4cab, 0x0), (0x4cac, 0x0), (0x4cad, 0x0), (0x4cae, 0x0), (0x4caf, 0x0), (0x4cb0, 0x0), (0x4cb1, 0x0), (0x4cb2, 0x80),
        (0x4cb3, 0x80), (0x4cb4, 0x80), (0x4cb6, 0x0), (0x4cb8, 0x0), (0x4cb9, 0x0), (0x4cba, 0x0), (0x4cbe, 0x0), (0x4cbf, 0x0),
        (0x4cc0, 0x0), (0x4cc1, 0x0), (0x4cc2, 0x0), (0x4cc3, 0x0), (0x4cc4, 0x0), (0x4cc5, 0x1003c), (0x4cc6, 0x21711), (0x4cca, 0x0),
        (0x4ccb, 0x0), (0x4ccc, 0x0), (0x4ccd, 0x80), (0x4cce, 0x0), (0x4ccf, 0x0), (0x4cd0, 0x0), (0x4cd1, 0x0), (0x4cd2, 0x0),
        (0x4cd3, 0x0), (0x4cd4, 0x0), (0x4cd5, 0x0), (0x4cd6, 0x0), (0x4cd7, 0x0), (0x4cd8, 0x0), (0x4cd9, 0x0), (0x4cda, 0x0),
        (0x4cdb, 0x30003),
    ];

    /// Nomme les registres de commande qui ne sont pas a leur valeur de depart.
    pub(in super::super) fn ecarts(g: Gpu, quand: &str) {
        let lit = |liste: &[(u16, u32)], base: usize| -> Vec<(u16, u32, u32)> {
            liste.iter().map(|&(r, d)| (r, g.lit(base + r as usize), d)).filter(|e| e.1 != e.2).collect()
        };
        let mut ecarts = lit(&DEPARTS, G0);
        ecarts.extend(lit(&DEPARTS_RLC, G1));
        for lot in ecarts.chunks(12) {
            crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ECARTS {} {:x?}", quand, lot);
        }
    }

    /// L'anneau, tant que l'essai dure.
    struct Anneau {
        g: Gpu,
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

    fn etat(g: Gpu, quand: &str) {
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

    /// `gfx_v9_0_init_csb` : le RLC, arrete, apprend ou est l'etat initial.
    pub(in super::super) fn annonce_etat_initial(g: Gpu) {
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
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU etat_annonce={:x?}", [0x4ca2, 0x4ca3, 0x4ca4].map(|r| g.lit(G1 + r)));
    }

    /// Le premier processeur tourne dans une petite boucle d'attente. Releve
    /// ses adresses, puis change un a un les registres de commande, remis
    /// aussitot, et nomme celui qui l'en fait SORTIR. Hors de portee : anneaux,
    /// adresses, arrets et remises a zero, erreur du traducteur (l'ecrire arrete
    /// le bloc). Le bloc entier est remis a zero ensuite.
    fn cherche_l_attente(g: Gpu) {
        const HORS: [core::ops::RangeInclusive<u16>; 7] =
            [0..=0x1b8, 0x1040..=0x1048, 0x1054..=0x1058, 0x105e..=0x105f, 0x1060..=0x1068, 0x10b1..=0x10b2, 0x10b9..=0x10bb];
        let ou = || g.lit(G0 + 0x1a5);
        let mut boucle: Vec<u32> = Vec::new();
        let t = monotonic_ns();
        while monotonic_ns() - t < 20_000_000 {
            let la = ou();
            if !boucle.contains(&la) { boucle.push(la); }
        }
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU_BOUCLE pfp={:x?}", boucle);
        let mut essais = 0;
        let mut trouves = 0;
        for (r, defaut) in DEPARTS {
            if HORS.iter().any(|h| h.contains(&r)) { continue; }
            let reg = G0 + r as usize;
            let avant = g.lit(reg);
            for v in [0, !0, defaut, 1, avant ^ 1] {
                if v == avant { continue; }
                g.ecrit(reg, v);
                let t = monotonic_ns();
                let mut dehors = None;
                while dehors.is_none() && monotonic_ns() - t < 100_000 {
                    let la = ou();
                    if !boucle.contains(&la) { dehors = Some(la); }
                }
                g.ecrit(reg, avant);
                essais += 1;
                if let Some(la) = dehors {
                    crate::serial_println!("BOUCHAUD_AMD_ANNEAU_DEBLOQUE registre={:x} avant={:x} valeur={:x} pfp={:x} me={:x}",
                        r, avant, v, la, g.lit(G0 + 0x1a6));
                    boucle.push(la);
                    trouves += 1;
                    if trouves == 12 { return; }
                }
            }
        }
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU_DEBLOQUE total={} essais={} pfp={:x}", trouves, essais, ou());
    }

    /// Nomme les registres que les processeurs relisent sans fin : avec un delai
    /// de lecture tres court, le bloc note l'adresse et le demandeur de la
    /// lecture en retard (GRBM_READ_ERROR et GRBM_READ_ERROR2).
    fn lectures_en_retard(g: Gpu) {
        const DELAI: u32 = 0xff;
        const LA_DERNIERE: u32 = 1 << 31;
        let depart = g.lit(G0);
        let mut vues: Vec<(u32, u32, u32)> = Vec::new();
        for delai in [1, 2, 3, 4, 6, 8, 12, 16] {
            for _ in 0..40 {
                g.ecrit(G0, depart & !DELAI | LA_DERNIERE | delai);
                let t = monotonic_ns();
                while monotonic_ns() - t < 20_000 { core::hint::spin_loop(); }
                g.ecrit(G0, depart & !LA_DERNIERE | DELAI);
                let (erreur, demandeur) = (g.lit(G0 + 0x16), g.lit(G0 + 0x17));
                // Adresse en mots ; nos propres lectures portent le bit 17.
                let vue = ((erreur & 0x3_fffc) >> 2, erreur >> 20, demandeur);
                if erreur != 0 && !vues.contains(&vue) && vues.len() < 48 {
                    vues.push(vue);
                }
            }
        }
        g.ecrit(G0, depart);
        for lot in vues.chunks(8) {
            crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ATTENDU registre,origine,demandeur={:x?}", lot);
        }
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU_ATTENDU total={} pfp={:x}", vues.len(), g.lit(G0 + 0x1a5));
    }

    impl Anneau {
        /// `gfx_v9_0_cp_gfx_resume`, sans sonnette : la position s'ecrit dans
        /// le registre.
        fn ouvre(g: Gpu, ordre: &[u32], attentes: bool, avant: impl FnOnce() -> Result<(), &'static str>) -> Result<Anneau, &'static str> {
            // Les memes bits que ceux qu'on relachera, et eux seuls.
            fige(g, ordre.iter().fold(0, |b, o| b | o));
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
                (0x1046, 0), (0x1047, 0),
            ] {
                g.ecrit(G0 + reg, v);
            }
            pause(1);
            g.ecrit(G0 + 0x1041, 11 | 9 << 8);
            g.ecrit(G0 + 0x1040, ((mc + BASE) >> 8) as u32);
            g.ecrit(G0 + 0x10b1, ((mc + BASE) >> 40) as u32);
            g.maj(G0 + 0x1059, 1 << 30, 0);
            g.ecrit(G0 + 0x10ae, 7);
            g.ecrit(G0 + 0x104b, 1);
            // Les trois processeurs sont figes et remis a zero.
            avant()?;
            // L'erreur de lecture du bloc AVANT tout autre acces : apres, c'est
            // la notre qu'on lirait.
            let erreur = || [g.lit(G0 + 0x16), g.lit(G0 + 0x17), g.lit(G0 + 0x19e)];
            let repos = erreur();
            for bits in ordre {
                g.maj(ME, *bits, 0);
                for _ in 0..3 {
                    pause(1);
                    crate::serial_println!("BOUCHAUD_AMD_ANNEAU_LECTURE libere={:#x} repos={:x?} erreur={:x?} pfp={:x} me={:x} ce={:x}",
                        bits, repos, erreur(), g.lit(G0 + 0x1a5), g.lit(G0 + 0x1a6), g.lit(G0 + 0x1a7));
                }
            }
            let mut a = Anneau { g, position: 0, numero: 0 };
            // Par ordre de besoin : rien, des mots vides, une ecriture par le
            // premier processeur seul. Le premier echec nomme le maillon.
            etat(g, "a-vide");
            ecarts(g, "a-vide");
            a.pousse(&[VIDE; BLOC]);
            if !jusqua(100, || g.lit(G0 + 0x1c0) as u64 == a.position) {
                etat(g, "vides");
                // Anneau plein : a vide, sa boucle d'attente serait normale et
                // aucun registre ne l'en sortirait.
                if attentes {
                    lectures_en_retard(g);
                    cherche_l_attente(g);
                }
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
            // Un mot d'abord : l'anneau tourne-t-il, avant tout etat graphique ?
            a.soumet(&ecrit(mc + CIBLE, 0xdead_beef), 500)?;
            if g.relit(CIBLE) != 0xdead_beef {
                return Err("mot-faux");
            }
            crate::serial_println!("BOUCHAUD_AMD_ANNEAU ouvert=1 mot=juste");
            // L'etat que CLEAR_STATE rendra, puis le partage du moteur constant.
            let mut m = etat_initial();
            m.extend_from_slice(&[paquet(0x11, 2), 3, 0x8000, 0x8000]);
            m.extend_from_slice(&[paquet(0x79, 1), 0x90c / 4 | 2 << 28, 0]);
            a.soumet(&m, 500)?;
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
            g.ecrit(G0 + 0x1054, self.position as u32);
            g.ecrit(G0 + 0x1055, (self.position >> 32) as u32);
        }

        /// Confie des commandes et attend leur borne ; rend l'attente en ns.
        fn soumet(&mut self, commandes: &[u32], delai_ms: u64) -> Result<u64, &'static str> {
            let g = self.g;
            self.numero += 1;
            let fin = borne(MC + ZONE + BORNE, self.numero);
            let utiles = commandes.len() + fin.len();
            let total = utiles.next_multiple_of(BLOC);
            if total > ANNEAU as usize / 2 {
                return Err("trop-long");
            }
            let mut mots = Vec::with_capacity(total);
            mots.extend(commandes.iter().chain(&fin));
            mots.resize(total, VIDE);
            let t = monotonic_ns();
            self.pousse(&mots);
            if jusqua(delai_ms, || { g.relecture(); g.relit(BORNE) == self.numero }) {
                return Ok(monotonic_ns() - t);
            }
            etat(g, "muet");
            Err("anneau-muet")
        }

        /// Dessine `sommets` sur un fond connu.
        fn dessine(&mut self, sommets: &[Sommet]) -> Result<u64, &'static str> {
            let g = self.g;
            for i in 0..(L * H) as u64 {
                g.pose(IMAGE + 4 * i, FOND);
            }
            for (i, v) in sommets.iter().flatten().enumerate() {
                g.pose(POINTS + 4 * i as u64, v.to_bits());
            }
            g.relit(POINTS);
            g.vidange();
            let mc = MC + ZONE;
            let d = Dessin {
                image: mc + IMAGE, largeur: L, hauteur: H, sommets: mc + POINTS, nombre: sommets.len() as u32,
                programme_sommets: mc + PROGRAMMES[0], programme_pixels: mc + PROGRAMMES[1],
            };
            let mut m = Vec::with_capacity(512);
            d.commandes(|v| m.extend_from_slice(v)).ok_or("dessin")?;
            let ns = self.soumet(&m, 500)?;
            g.relecture();
            Ok(ns)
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
    pub(in super::super) fn essaie(g: Gpu, ordre: &[u32], attentes: bool, avant: impl FnOnce() -> Result<(), &'static str>) -> Result<(u32, u32, u64), &'static str> {
        let mut a = Anneau::ouvre(g, ordre, attentes, avant)?;
        crate::serial_println!("BOUCHAUD_AMD_ANNEAU etat_initial=accepte");
        place(g, PROGRAMMES[0], SOMMETS);
        place(g, PROGRAMMES[1], PIXELS);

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
        arrete(g);
        Ok((triangles.len() as u32 + 2, points, duree))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: Dessin = Dessin {
        image: 0xf4_0000_0000, largeur: 512, hauteur: 256, sommets: 0xf4_0010_0000, nombre: 3,
        programme_sommets: 0xf4_0020_0000, programme_pixels: 0xf4_0020_0100,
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
    fn dessins_refuses() {
        for d in [Dessin { image: D.image + 128, ..D }, Dessin { largeur: 500, ..D }, Dessin { hauteur: 0, ..D },
                  Dessin { nombre: 4, ..D }, Dessin { nombre: 0, ..D }, Dessin { programme_pixels: 0x80, ..D }] {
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
