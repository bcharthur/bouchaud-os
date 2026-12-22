//! Programmes de calcul du GPU AMD : le moteur dessine lui-meme.
//!
//! Etape 6 de `PILOTE_AMD_3D.md`. Les programmes sont dans `programmes/*.s`,
//! assembles hors de la machine par `tools/gpu/assemble.sh`.
//!
//! Sources : Linux v6.12, amdgpu (MIT) -- gfx_v9_0.c
//! (`do_edc_gpr_workarounds`, `emit_mem_sync`), soc15d.h, gc_9_1_sh_mask.h.

/// `programmes/fondu.s` : remplit ou melange un rectangle.
pub const FONDU: &[u8] = include_bytes!("programmes/fondu.bin");

/// Un rectangle a melanger dans une surface.
#[derive(Clone, Copy, Debug)]
pub struct Fondu {
    /// Adresse, vue du moteur, du premier pixel ; octets d'une ligne a l'autre.
    pub adresse: u64,
    pub ligne: u32,
    pub largeur: u32,
    pub hauteur: u32,
    pub rgb: u32,
    /// 0 a 255 ; 255 remplit.
    pub opacite: u32,
}

use super::calcul::paquet;

/// Mots de [`Fondu::commandes`].
pub const MOTS: usize = 7 + 5 + 4 + 4 + 4 + 5 + 9 + 5 + 2;

impl Fondu {
    /// Les commandes qui lancent le programme place en `programme` (aligne sur
    /// 256). `None` si le rectangle n'a pas de sens pour le moteur.
    pub fn commandes(&self, programme: u64) -> Option<[u32; MOTS]> {
        if programme & 0xff != 0 || self.adresse & 3 != 0 || self.ligne & 3 != 0 || self.opacite > 255
            || self.largeur == 0 || self.hauteur == 0 || self.largeur > 16384 || self.hauteur > 16384
            || self.ligne < self.largeur * 4 || self.ligne > 65536
        {
            return None;
        }
        let a = self.opacite;
        let donnees = [
            self.adresse as u32, (self.adresse >> 32) as u32, self.ligne, self.largeur,
            (self.rgb & 0x00ff_00ff) * a, (self.rgb >> 8 & 0xff) * a, 255 - a,
        ];
        let groupes = self.largeur.div_ceil(64);
        let mut s = [0; MOTS];
        let mut n = 0;
        let mut met = |mots: &[u32]| {
            s[n..n + mots.len()].copy_from_slice(mots);
            n += mots.len();
        };
        // Caches de programme, de constantes et de donnees relus de la memoire.
        met(&[paquet(0x58, 5), 1 << 29 | 1 << 27 | 1 << 23 | 1 << 22 | 1 << 18, u32::MAX, 0xff_ffff, 0, 0, 10]);
        // Registres de `COMPUTE_*`, comptes depuis 0x2c00.
        met(&[paquet(0x76, 3), 0x207, 64, 1, 1]);
        met(&[paquet(0x76, 2), 0x20c, (programme >> 8) as u32, (programme >> 40) as u32]);
        // 8 registres vectoriels, 32 scalaires, nombres denormaux gardes ;
        // 7 mots de donnees, puis le rang du groupe en x et en y.
        met(&[paquet(0x76, 2), 0x212, 1 | 2 << 6 | 0xc0 << 12 | 1 << 21, 7 << 1 | 1 << 7 | 1 << 8]);
        // Aucune limite, toutes les unites du seul groupe de la puce.
        met(&[paquet(0x76, 2), 0x215, 0, u32::MAX]);
        met(&[paquet(0x76, 3), 0x204, 0, 0, 0]);
        met(&[paquet(0x76, 7), 0x240]);
        met(&donnees);
        met(&[paquet(0x15, 3), groupes, self.hauteur, 1, 1]);
        // Attend la fin du programme.
        met(&[paquet(0x46, 0), 7 | 4 << 8]);
        debug_assert_eq!(n, MOTS);
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Fondu = Fondu { adresse: 0xf4_0060_0010, ligne: 4096, largeur: 65, hauteur: 3, rgb: 0x0012_3456, opacite: 128 };

    #[test]
    fn commandes_de_reference() {
        let c = R.commandes(0xf4_07e0_4000).unwrap();
        assert_eq!(&c[7..12], &[0xc003_7600, 0x207, 64, 1, 1]);
        assert_eq!(&c[12..16], &[0xc002_7600, 0x20c, 0xf407_e040, 0]);
        assert_eq!(&c[29..38], &[0xc007_7600, 0x240, 0x0060_0010, 0xf4, 4096, 65, 0x0012_0056 * 128, 0x34 * 128, 127]);
        assert_eq!(&c[38..], &[0xc003_1500, 2, 3, 1, 1, 0xc000_4600, 0x407]);
    }

    #[test]
    fn rectangles_refuses() {
        assert!(R.commandes(0x10).is_none());
        for r in [Fondu { largeur: 0, ..R }, Fondu { hauteur: 0, ..R }, Fondu { opacite: 256, ..R },
                  Fondu { adresse: 2, ..R }, Fondu { largeur: 1025, ..R }, Fondu { ligne: 4098, ..R }] {
            assert!(r.commandes(0).is_none(), "{:?}", r);
        }
    }

    #[test]
    fn programme_entier() {
        // Mots de 32 bits, et la derniere instruction est la fin (`s_endpgm`).
        assert_eq!(FONDU.len() % 4, 0);
        assert_eq!(&FONDU[FONDU.len() - 4..], &[0, 0, 0x81, 0xbf]);
    }
}
