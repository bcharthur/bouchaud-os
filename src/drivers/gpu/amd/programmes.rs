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

/// Mots d'un lancement, quel que soit le programme.
pub const MOTS: usize = 7 + 5 + 4 + 4 + 4 + 5 + 2 + DONNEES + 5 + 2;
/// Mots de donnees donnes a chaque programme, zeros compris.
const DONNEES: usize = 10;

/// Lance `groupes` x `rangees` groupes de 64 pixels du programme place en
/// `programme` (aligne sur 256), et attend sa fin.
fn lance(programme: u64, donnees: &[u32], groupes: u32, rangees: u32) -> Option<[u32; MOTS]> {
    if programme & 0xff != 0 || donnees.len() > DONNEES {
        return None;
    }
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
    // 16 registres vectoriels, tous les scalaires, nombres denormaux gardes ; les
    // donnees, puis le rang du groupe en x et en y.
    met(&[paquet(0x76, 2), 0x212, 3 | 12 << 6 | 0xc0 << 12 | 1 << 21, (donnees.len() as u32) << 1 | 1 << 7 | 1 << 8]);
    // Aucune limite, toutes les unites du seul groupe de la puce.
    met(&[paquet(0x76, 2), 0x215, 0, u32::MAX]);
    met(&[paquet(0x76, 3), 0x204, 0, 0, 0]);
    let mut d = [0; DONNEES];
    d[..donnees.len()].copy_from_slice(donnees);
    met(&[paquet(0x76, DONNEES as u32), 0x240]);
    met(&d);
    met(&[paquet(0x15, 3), groupes, rangees, 1, 1]);
    // Attend la fin du programme.
    met(&[paquet(0x46, 0), 7 | 4 << 8]);
    (n == MOTS).then_some(s)
}

/// Un rectangle que le moteur peut parcourir.
fn sain(adresse: u64, ligne: u32, largeur: u32, hauteur: u32) -> bool {
    adresse & 3 == 0 && ligne & 3 == 0 && (1..=16384).contains(&largeur) && (1..=16384).contains(&hauteur)
        && ligne >= largeur * 4 && ligne <= 65536
}

impl Fondu {
    /// Les commandes du melange ; `None` si le rectangle n'a pas de sens.
    pub fn commandes(&self, programme: u64) -> Option<[u32; MOTS]> {
        if !sain(self.adresse, self.ligne, self.largeur, self.hauteur) || self.opacite > 255 {
            return None;
        }
        let a = self.opacite;
        lance(programme, &[
            self.adresse as u32, (self.adresse >> 32) as u32, self.ligne, self.largeur,
            (self.rgb & 0x00ff_00ff) * a, (self.rgb >> 8 & 0xff) * a, 255 - a,
        ], self.largeur.div_ceil(64), self.hauteur)
    }
}

/// Une passe de flou de boite, le long des lignes ou des colonnes.
pub const BOITE_LIGNE: &[u8] = include_bytes!("programmes/boite_ligne.bin");
pub const BOITE_COLONNE: &[u8] = include_bytes!("programmes/boite_colonne.bin");

/// Une passe de flou (`atelier::flou::boite_1d`), pour `BOITE_LIGNE` comme pour
/// `BOITE_COLONNE`. Les deux surfaces ont la meme forme et ne se recouvrent pas.
#[derive(Clone, Copy, Debug)]
pub struct Boite {
    pub source: u64,
    pub vers: u64,
    pub ligne: u32,
    pub largeur: u32,
    pub hauteur: u32,
    pub rayon: u32,
}

impl Boite {
    pub fn commandes(&self, programme: u64) -> Option<[u32; MOTS]> {
        let octets = self.ligne as u64 * self.hauteur as u64;
        if !sain(self.source, self.ligne, self.largeur, self.hauteur) || self.vers & 3 != 0
            || !(1..=127).contains(&self.rayon) || self.source.abs_diff(self.vers) < octets
        {
            return None;
        }
        let d = 2 * self.rayon + 1;
        lance(programme, &[
            self.source as u32, (self.source >> 32) as u32, self.vers as u32, (self.vers >> 32) as u32,
            self.ligne, self.largeur, self.hauteur, self.rayon, inverse(d), d / 2,
        ], self.largeur.div_ceil(64), self.hauteur)
    }
}

/// `programmes/reduit.s` et `programmes/agrandit.s` : `atelier::flou::reduit`
/// et `agrandit`.
pub const REDUIT: &[u8] = include_bytes!("programmes/reduit.bin");
pub const AGRANDIT: &[u8] = include_bytes!("programmes/agrandit.bin");

/// Une surface et sa version reduite `f` fois (2, 4, 8 ou 16), dont les lignes
/// se suivent sans vide.
#[derive(Clone, Copy, Debug)]
pub struct Echelle {
    pub grande: u64,
    pub ligne: u32,
    pub largeur: u32,
    pub hauteur: u32,
    pub petite: u64,
    pub f: u32,
}

impl Echelle {
    /// Largeur et hauteur de la version reduite.
    pub fn reduite(&self) -> (u32, u32) {
        (self.largeur.div_ceil(self.f), self.hauteur.div_ceil(self.f))
    }

    fn saine(&self) -> bool {
        if !sain(self.grande, self.ligne, self.largeur, self.hauteur) || self.petite & 3 != 0 || !matches!(self.f, 2 | 4 | 8 | 16) {
            return false;
        }
        let (l, h) = self.reduite();
        self.petite >= self.grande + self.ligne as u64 * self.hauteur as u64 || self.petite + 4 * l as u64 * h as u64 <= self.grande
    }

    pub fn reduit(&self, programme: u64) -> Option<[u32; MOTS]> {
        let (l, h) = self.saine().then(|| self.reduite())?;
        lance(programme, &[
            self.grande as u32, (self.grande >> 32) as u32, self.petite as u32, (self.petite >> 32) as u32,
            self.ligne, self.largeur, self.hauteur, l, self.f,
        ], l.div_ceil(64), h)
    }

    pub fn agrandit(&self, programme: u64) -> Option<[u32; MOTS]> {
        let (l, h) = self.saine().then(|| self.reduite())?;
        lance(programme, &[
            self.petite as u32, (self.petite >> 32) as u32, self.grande as u32, (self.grande >> 32) as u32,
            self.ligne, self.largeur, l, h, self.f, 128 / self.f,
        ], self.largeur.div_ceil(64), self.hauteur)
    }
}

/// `programmes/fond.s` : le fond vivant (`atelier::fond_anime::Champ::ligne`).
pub const FOND: &[u8] = include_bytes!("programmes/fond.bin");
/// `programmes/verre.s` : le meme, floute sous les widgets, eux par-dessus.
pub const VERRE: &[u8] = include_bytes!("programmes/verre.bin");
/// Pixels d'une ligne du calque des widgets, huit octets chacun.
pub const CALQUE_LIGNE: u32 = 512;
/// Lignes que ce calque peut avoir.
pub const CALQUE_HAUTEUR: u32 = 640;

/// Le fond vivant d'un ecran ; image et surface ont la meme forme, leurs lignes
/// se suivent sans vide.
#[derive(Clone, Copy, Debug)]
pub struct Fond {
    pub image: u64,
    pub vers: u64,
    /// `Champ::table`.
    pub table: u64,
    pub largeur: u32,
    pub hauteur: u32,
    pub colonnes: u32,
}

/// Le calque des widgets : sa place apres `Fond::image`, et le rectangle
/// `(x, y, largeur, hauteur)` de l'ecran qu'il couvre.
#[derive(Clone, Copy, Debug)]
pub struct Calque {
    pub ecart: u32,
    pub ou: (u32, u32, u32, u32),
}

impl Fond {
    /// Peint le rectangle `(x0, y0, x1, y1)`, bornes hautes exclues. Avec un
    /// `calque`, le programme est `VERRE`, et le rectangle tient dans le calque.
    pub fn commandes(&self, programme: u64, (x0, y0, x1, y1): (u32, u32, u32, u32), calque: Option<Calque>) -> Option<[u32; MOTS]> {
        let octets = 4 * self.largeur as u64 * self.hauteur as u64;
        if !sain(self.image, 4 * self.largeur, self.largeur, self.hauteur) || self.vers & 3 != 0 || self.table & 3 != 0
            || self.image.abs_diff(self.vers) < octets || self.colonnes != self.largeur / 32 + 2
            || x0 >= x1 || y0 >= y1 || x1 > self.largeur || y1 > self.hauteur
        {
            return None;
        }
        let mut donnees = [
            self.image as u32, (self.image >> 32) as u32, self.vers as u32, (self.vers >> 32) as u32,
            self.table as u32, (self.table >> 32) as u32, self.largeur | self.hauteur << 16,
            x0 | x1 << 16, y0 | self.colonnes << 16, 0,
        ];
        if let Some(Calque { ecart, ou: (x, y, l, h) }) = calque {
            if l > CALQUE_LIGNE || x0 < x || y0 < y || x1 > x + l || y1 > y + h || ecart & 7 != 0 {
                return None;
            }
            donnees[9] = ecart.checked_sub(8 * (y * CALQUE_LIGNE + x))?;
        }
        lance(programme, &donnees[..9 + calque.is_some() as usize], x1.div_ceil(64) - x0 / 64, y1 - y0)
    }
}

/// `x * inverse(d) >> 32 == x / d` pour toute somme de `d` canaux de 8 bits.
const fn inverse(d: u32) -> u32 {
    ((1u64 << 32) / d as u64) as u32 + 1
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
        assert_eq!(&c[29..41], &[0xc00a_7600, 0x240, 0x0060_0010, 0xf4, 4096, 65, 0x0012_0056 * 128, 0x34 * 128, 127, 0, 0, 0]);
        assert_eq!(&c[41..], &[0xc003_1500, 2, 3, 1, 1, 0xc000_4600, 0x407]);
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
    fn passe_de_flou() {
        let b = Boite { source: 0xf4_0000_0000, vers: 0xf4_0010_0000, ligne: 2048, largeur: 300, hauteur: 90, rayon: 2 };
        let c = b.commandes(0).unwrap();
        assert_eq!(&c[31..41], &[0, 0xf4, 0x10_0000, 0xf4, 2048, 300, 90, 2, 0x3333_3334, 2]);
        assert_eq!(&c[42..44], &[5, 90]);
        assert!(Boite { vers: b.source + 2048, ..b }.commandes(0).is_none());
        assert!(Boite { rayon: 0, ..b }.commandes(0).is_none() && Boite { rayon: 128, ..b }.commandes(0).is_none());
        for r in 1..=127 {
            let d = 2 * r + 1;
            for x in 0..=255 * d + d / 2 {
                assert_eq!((x as u64 * inverse(d) as u64 >> 32) as u32, x / d);
            }
        }
    }

    #[test]
    fn reduction_et_agrandissement() {
        let e = Echelle { grande: 0xf4_0000_0000, ligne: 1024, largeur: 201, hauteur: 97, petite: 0xf4_0010_0000, f: 4 };
        assert_eq!(e.reduite(), (51, 25));
        let c = e.reduit(0).unwrap();
        assert_eq!((&c[31..41], &c[42..44]), (&[0, 0xf4, 0x10_0000, 0xf4, 1024, 201, 97, 51, 4, 0][..], &[1, 25][..]));
        let c = e.agrandit(0).unwrap();
        assert_eq!((&c[31..41], &c[42..44]), (&[0x10_0000, 0xf4, 0, 0xf4, 1024, 201, 51, 25, 4, 32][..], &[4, 97][..]));
        for m in [Echelle { f: 3, ..e }, Echelle { f: 0, ..e }, Echelle { petite: e.grande + 1024, ..e }] {
            assert!(m.reduit(0).is_none() && m.agrandit(0).is_none());
        }
    }

    #[test]
    fn fond_borne_a_l_ecran() {
        let f = Fond { image: 0xf4_0000_0000, vers: 0xf4_0100_0000, table: 0xf4_0200_0000, largeur: 1920, hauteur: 1080, colonnes: 62 };
        let c = f.commandes(0, (70, 48, 1920, 976), None).unwrap();
        assert_eq!(&c[31..41], &[0, 0xf4, 0x100_0000, 0xf4, 0x200_0000, 0xf4, 1920 | 1080 << 16, 70 | 1920 << 16, 48 | 62 << 16, 0]);
        assert_eq!(&c[42..44], &[29, 928]);
        for z in [(0, 0, 1921, 1), (0, 0, 1, 1081), (5, 0, 5, 1), (0, 9, 4, 8)] {
            assert!(f.commandes(0, z, None).is_none());
        }
        assert!(Fond { colonnes: 61, ..f }.commandes(0, (0, 0, 1, 1), None).is_none());
        assert!(Fond { vers: f.image + 4096, ..f }.commandes(0, (0, 0, 1, 1), None).is_none());
    }

    #[test]
    fn calque_des_widgets() {
        let f = Fond { image: 0xf4_0000_0000, vers: 0xf4_0100_0000, table: 0xf4_0200_0000, largeur: 1920, hauteur: 1080, colonnes: 62 };
        let k = Calque { ecart: 9 << 20, ou: (1540, 54, 356, 356) };
        let c = f.commandes(0, (1600, 60, 1896, 410), Some(k)).unwrap();
        // Dix donnees : l'ecart du pixel (0, 0) de l'ecran, puis groupe et rangee.
        assert_eq!(c[19] >> 1 & 31, 10);
        assert_eq!(c[40], (9 << 20) - 8 * (54 * 512 + 1540));
        for z in [(1539, 60, 1600, 61), (1540, 53, 1600, 61), (1600, 60, 1897, 61), (1600, 60, 1601, 411)] {
            assert!(f.commandes(0, z, Some(k)).is_none());
        }
        assert!(f.commandes(0, (1600, 60, 1601, 61), Some(Calque { ecart: 4096, ..k })).is_none());
    }

    #[test]
    fn programme_entier() {
        // Mots de 32 bits, et la derniere instruction est la fin (`s_endpgm`).
        for p in [FONDU, BOITE_LIGNE, BOITE_COLONNE, REDUIT, AGRANDIT, FOND, VERRE] {
            assert_eq!(p.len() % 4, 0);
            assert_eq!(&p[p.len() - 4..], &[0, 0, 0x81, 0xbf]);
        }
    }
}
