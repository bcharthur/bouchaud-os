//! La memoire vue par le GPU AMD : le plan de la memoire graphique, son
//! allocateur, et la table qui rend la memoire ordinaire lisible aux moteurs
//! de copie (GART de la MMHUB).
//!
//! Sources : Linux v6.12, amdgpu (MIT) -- mmhub_v1_0.c, gmc_v9_0.c.

/// La memoire graphique au-dela du pilote d'affichage, en morceaux libres
/// tries. Premier qui convient ; une page de 4 Kio au moins.
pub struct Vram {
    libres: [(u64, u64); MORCEAUX],
    n: usize,
}
const MORCEAUX: usize = 64;
const PAGE: u64 = 4096;

impl Vram {
    pub const fn neuve(debut: u64, fin: u64) -> Vram {
        let mut libres = [(0, 0); MORCEAUX];
        libres[0] = (debut, fin);
        Vram { libres, n: (debut < fin) as usize }
    }
    /// Octets libres.
    pub fn libre(&self) -> u64 {
        self.libres[..self.n].iter().map(|m| m.1 - m.0).sum()
    }
    /// `octets` arrondis a la page, a une adresse multiple de `aligne`
    /// (puissance de deux). `None` : pas de place, rien n'a change.
    pub fn prend(&mut self, octets: u64, aligne: u64) -> Option<u64> {
        let octets = octets.checked_next_multiple_of(PAGE).filter(|&o| o != 0)?;
        let aligne = aligne.max(PAGE);
        if !aligne.is_power_of_two() { return None; }
        for i in 0..self.n {
            let (d, f) = self.libres[i];
            let Some(a) = d.checked_next_multiple_of(aligne) else { continue };
            let Some(b) = a.checked_add(octets).filter(|&b| b <= f) else { continue };
            match (a > d, b < f) {
                (false, false) => self.retire(i),
                (false, true) => self.libres[i].0 = b,
                (true, false) => self.libres[i].1 = a,
                (true, true) => {
                    if self.n == MORCEAUX { return None; }
                    self.libres[i].1 = a;
                    self.insere(i + 1, (b, f));
                }
            }
            return Some(a);
        }
        None
    }
    /// Rend un morceau pris. Faux : il chevauche du libre, ou la table est
    /// pleine ; il reste alors pris (perdu, jamais donne deux fois).
    pub fn rend(&mut self, debut: u64, octets: u64) -> bool {
        let Some(octets) = octets.checked_next_multiple_of(PAGE).filter(|&o| o != 0) else { return false };
        let Some(fin) = debut.checked_add(octets) else { return false };
        let i = self.libres[..self.n].iter().position(|m| m.0 >= debut).unwrap_or(self.n);
        let avant = i.checked_sub(1).map(|k| self.libres[k]);
        if avant.is_some_and(|m| m.1 > debut) || (i < self.n && self.libres[i].0 < fin) { return false; }
        let colle = (avant.is_some_and(|m| m.1 == debut), i < self.n && self.libres[i].0 == fin);
        match colle {
            (true, true) => { self.libres[i - 1].1 = self.libres[i].1; self.retire(i); }
            (true, false) => self.libres[i - 1].1 = fin,
            (false, true) => self.libres[i].0 = debut,
            (false, false) if self.n == MORCEAUX => return false,
            (false, false) => self.insere(i, (debut, fin)),
        }
        true
    }
    fn insere(&mut self, i: usize, m: (u64, u64)) {
        self.libres.copy_within(i..self.n, i + 1);
        self.libres[i] = m;
        self.n += 1;
    }
    fn retire(&mut self, i: usize) {
        self.libres.copy_within(i + 1..self.n, i);
        self.n -= 1;
    }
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

// Plan de la memoire graphique (3 Gio reserves par le micrologiciel) :
// 0 a 64 Mio, surfaces de `dcn_echange` ; puis ce qui suit.
/// Debut de la memoire graphique, vue de la puce.
pub const MC: u64 = 0xf4_0000_0000;
/// Zone du pilote : anneaux, bornes, table GART, essais.
pub const ZONE: u64 = 96 << 20;
pub const ZONE_OCTETS: u64 = 32 << 20;
/// Memoire de confiance du PSP : 4 Mio, alignes sur 1 Mio.
pub const TMR: u64 = 128 << 20;
pub const TMR_OCTETS: u32 = 4 << 20;
/// Le reste est a l'allocateur, sauf les 64 derniers Mio, laisses par prudence au
/// micrologiciel.
pub const LIBRE: (u64, u64) = (256 << 20, (3072 - 64) << 20);

#[cfg(not(test))]
pub(super) use materiel::*;
#[cfg(not(test))]
mod materiel {
    use super::*;
    use super::super::acces::{jusqua, Gpu};
    use super::super::sdma::{PAGES_PAR_PLACE, PLACES};

    /// Base des registres de la MMHUB.
    pub(in super::super) const MMHUB: usize = 0x1a000;
    /// La table GART, dans la zone du pilote.
    const TABLE: u64 = 0x3_0000;
    /// Page de secours, visee par une faute.
    const SECOURS: u64 = 0x2_9000;
    /// Bureau (8 Mio), comparaison (8 Mio), puis les applications.
    pub(in super::super) const PAGES: u64 = 4096 + (PLACES * PAGES_PAR_PLACE) as u64;
    /// Adresse, vue du moteur, de la memoire ordinaire projetee.
    pub(in super::super) const GART: u64 = 1 << 32;

    /// Table GART a un niveau : `octets` de memoire ordinaire contigue, vus
    /// a `GART + decalage`.
    pub(in super::super) fn projette(g: Gpu, decalage: u64, phys: u64, octets: u64, page: fn(u64) -> u64) {
        ecrit_table(g, decalage, (0..octets.div_ceil(4096)).map(|i| page(phys + i * 4096)));
    }
    pub(in super::super) fn ecrit_table(g: Gpu, decalage: u64, entrees: impl Iterator<Item = u64>) {
        for (i, v) in entrees.enumerate() {
            let o = TABLE + 8 * (decalage / 4096 + i as u64);
            g.pose(o, v as u32);
            g.pose(o + 4, (v >> 32) as u32);
        }
        g.relit(TABLE);
        g.vidange();
    }
    pub(in super::super) fn ouvre_gart(g: Gpu) -> Result<(), &'static str> {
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
        let secours = ((g.lit(MMHUB + 0x817) as u64) << 24) + ZONE + SECOURS;
        g.ecrit(MMHUB + 0x818, (secours >> 12) as u32);
        g.ecrit(MMHUB + 0x819, (secours >> 44) as u32);
        // Celle-ci sert l'acces hors ouverture ; la suivante, la page fermee.
        // Sans elle, le moteur ecrit a l'adresse 0 de la memoire ordinaire.
        let avant = g.lit(MMHUB + 0x68e) as u64 | (g.lit(MMHUB + 0x68f) as u64) << 32;
        if avant != secours >> 12 {
            crate::serial_println!("BOUCHAUD_AMD_SECOURS base={:#x} avant={:#x} apres={:#x}", MMHUB, avant << 12, secours);
        }
        g.ecrit(MMHUB + 0x68e, (secours >> 12) as u32);
        g.ecrit(MMHUB + 0x68f, (secours >> 44) as u32);
        g.maj(MMHUB + 0x687, 0x1ffc, 0x1ffc);
        g.maj(MMHUB + 0x6c0, 0x87, 1);
        g.ecrit(MMHUB + 0x729, u32::MAX);
        g.ecrit(MMHUB + 0x72a, 0x1f);
        purge(g)
    }
    /// Oublie les traductions retenues (moteur d'invalidation 17, VMID 0).
    pub(in super::super) fn purge(g: Gpu) -> Result<(), &'static str> {
        if super::super::sdma::injectee(2) {
            return Err("purge-injectee");
        }
        g.ecrit(MMHUB + 0x6f4, 1 | 0x7c_0000);
        if jusqua(50, || g.lit(MMHUB + 0x706) & 1 != 0) { Ok(()) } else { Err("purge-muette") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entrees_de_page() {
        assert_eq!(entree(0x1_2345_6fff), 0x0600_0001_2345_6077);
        // Valide, systeme, espionnee, lisible ; ni inscriptible ni executable.
        assert_eq!(entree_lue(0x1_2345_6fff), 0x0600_0001_2345_6027);
    }

    #[test]
    fn plan_sans_chevauchement() {
        let zones = [(0, 64 << 20), (ZONE, ZONE_OCTETS), (TMR, TMR_OCTETS as u64), (LIBRE.0, LIBRE.1 - LIBRE.0)];
        assert!(zones.windows(2).all(|z| z[0].0 + z[0].1 <= z[1].0));
        assert_eq!(TMR % (1 << 20), 0);
    }

    /// Des milliers de prises et de rendus, contre une carte page par page.
    #[test]
    fn allocateur_contre_une_carte() {
        let mut v = Vram::neuve(16 * PAGE, 528 * PAGE);
        let mut carte = [false; 528];
        let mut pris: std::vec::Vec<(u64, u64)> = std::vec![];
        let mut a = 0x1234_5678u32;
        let mut alea = move || { a ^= a << 13; a ^= a >> 17; a ^= a << 5; a as u64 };
        for _ in 0..20_000 {
            if alea() % 3 != 0 {
                let (o, al) = (alea() % (24 * PAGE) + 1, PAGE << (alea() % 5));
                if let Some(d) = v.prend(o, al) {
                    let o = o.next_multiple_of(PAGE);
                    assert!(d % al == 0 && d >= 16 * PAGE && d + o <= 528 * PAGE);
                    for p in d / PAGE..(d + o) / PAGE {
                        assert!(!core::mem::replace(&mut carte[p as usize], true));
                    }
                    pris.push((d, o));
                }
            } else if !pris.is_empty() {
                let (d, o) = pris.swap_remove(alea() as usize % pris.len());
                if v.rend(d, o) {
                    for p in d / PAGE..(d + o) / PAGE { carte[p as usize] = false; }
                    // Rendu deux fois : refuse.
                    assert!(!v.rend(d, o));
                }
            }
            assert_eq!(v.libre() / PAGE, carte[16..].iter().filter(|p| !**p).count() as u64);
        }
        for (d, o) in pris { assert!(v.rend(d, o)); }
        assert_eq!((v.n, v.libre()), (1, 512 * PAGE));
        assert!(v.prend(0, PAGE).is_none() && v.prend(u64::MAX, PAGE).is_none() && v.prend(PAGE, 3 * PAGE).is_none());
        assert!(!v.rend(20 * PAGE, PAGE));
    }
}
