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

/// Une faute de traduction, en clair : qui, quoi, pourquoi.
/// `VM_L2_PROTECTION_FAULT_STATUS`, `gc_9_1_sh_mask.h`.
#[derive(Debug, PartialEq)]
pub struct Faute {
    pub vmid: u32,
    pub client: u32,
    pub ecriture: bool,
    pub cause: &'static str,
}
pub fn decode_faute(s: u32) -> Faute {
    Faute {
        vmid: s >> 20 & 15,
        client: s >> 9 & 0x1ff,
        ecriture: s >> 18 & 1 != 0,
        cause: match (s >> 1 & 7, s >> 4 & 15) {
            (0, 0) if s >> 8 & 1 != 0 => "projection",
            (0, 0) => "inconnue",
            (0, p) if p & 1 != 0 => "page-absente",
            (0, p) if p & 2 != 0 => "lecture-interdite",
            (0, p) if p & 4 != 0 => "ecriture-interdite",
            (0, _) => "execution-interdite",
            _ => "table",
        },
    }
}

// Plan de la memoire graphique (3 Gio reserves par le micrologiciel) :
// 0 a 64 Mio, surfaces de `dcn_echange` ; puis ce qui suit.
/// Debut de la memoire graphique, vue de la puce.
pub const MC: u64 = 0xf4_0000_0000;
/// Ce que le bureau garde en permanence : son fond et la table du champ. A part
/// de la zone du pilote, dont les essais du moteur de copie reecrivent les 21
/// premiers Mio, y compris quand il redemarre tout seul en plein service.
pub const BUREAU: u64 = 64 << 20;
pub const BUREAU_OCTETS: u64 = 32 << 20;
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
    /// Un des deux traducteurs d'adresses. Memes registres, dans le meme ordre,
    /// a des bases differentes : on ne regle jamais l'un pour servir l'autre.
    #[derive(Clone, Copy)]
    pub(in super::super) struct Hub {
        /// Base des registres `VM_*`, puis des `MC_VM_*`.
        vm: usize,
        mc: usize,
        /// Table (dans la zone du pilote) et adresses qu'elle couvre.
        table: u64,
        pub(in super::super) debut: u64,
        pages: u64,
    }
    /// Affichage et moteur de copie.
    pub(in super::super) const HUB_COPIE: Hub = Hub { vm: MMHUB, mc: MMHUB, table: TABLE, debut: GART, pages: PAGES };
    /// Moteur graphique et de calcul (GC, segment 0 : 0x2000).
    pub(in super::super) const HUB_GFX: Hub = Hub {
        vm: 0x2000 + 0x1c0, mc: 0x2000 + 0x154, table: 0x8_0000, debut: 2 << 32, pages: 16384,
    };
    // Les deux tables ne se touchent pas, et restent avant la zone d'essais.
    const _: () = assert!(HUB_COPIE.table + 8 * HUB_COPIE.pages <= HUB_GFX.table && HUB_GFX.table + 8 * HUB_GFX.pages <= 0x10_0000);
    impl Hub {
        /// La VRAM entiere, adressee directement par les moteurs.
        pub(in super::super) fn ouvre_vram(self, g: Gpu) {
            let (bas, haut) = (g.lit(self.mc + 0x82c) & 0xffffff, g.lit(self.mc + 0x82d) & 0xffffff);
            g.ecrit(self.mc + 0x831, bas << 6);
            g.ecrit(self.mc + 0x832, (haut + 1) << 6);
            g.maj(self.mc + 0x833, 0x3879, 1 | 3 << 3 | 1 << 6 | 3 << 11 | 1 << 13);
        }
        /// La table a un niveau du VMID 0.
        pub(in super::super) fn ouvre_table(self, g: Gpu) -> Result<(), &'static str> {
            let base = (g.lit(self.mc + 0x817) as u64) << 24;
            let table = (base + ZONE + self.table) | 1;
            g.maj(self.vm + 0x680, 0x03fc_0103, 3 | 1 << 19);
            g.maj(self.vm + 0x681, 3, 3);
            g.ecrit(self.vm + 0x682, 0x8010_0007 & !0x000f_803f | 9 | 6 << 15);
            g.ecrit(self.vm + 0x697, 0xc1 & !0xc0);
            for (o, v) in [(0x72b, table), (0x74b, self.debut >> 12), (0x76b, (self.debut >> 12) + self.pages - 1)] {
                g.ecrit(self.vm + o, v as u32);
                g.ecrit(self.vm + o + 1, (v >> 32) as u32);
            }
            // Une faute rend une page connue au lieu d'aller n'importe ou.
            let secours = base + ZONE + SECOURS;
            g.ecrit(self.mc + 0x818, (secours >> 12) as u32);
            g.ecrit(self.mc + 0x819, (secours >> 44) as u32);
            // Celle-ci sert l'acces hors ouverture ; la suivante, la page fermee.
            // Sans elle, le moteur ecrit a l'adresse 0 de la memoire ordinaire.
            let avant = g.lit(self.vm + 0x68e) as u64 | (g.lit(self.vm + 0x68f) as u64) << 32;
            if avant != secours >> 12 {
                crate::serial_println!("BOUCHAUD_AMD_SECOURS base={:#x} avant={:#x} apres={:#x}", self.vm, avant << 12, secours);
            }
            g.ecrit(self.vm + 0x68e, (secours >> 12) as u32);
            g.ecrit(self.vm + 0x68f, (secours >> 44) as u32);
            g.maj(self.vm + 0x687, 0x1ffc, 0x1ffc);
            g.maj(self.vm + 0x6c0, 0x87, 1);
            g.ecrit(self.vm + 0x729, u32::MAX);
            g.ecrit(self.vm + 0x72a, 0x1f);
            self.purge(g)
        }
        /// Oublie les traductions retenues du VMID 0.
        pub(in super::super) fn purge(self, g: Gpu) -> Result<(), &'static str> { self.oublie(g, 0) }
        /// Moteur d'invalidation 17.
        pub(in super::super) fn oublie(self, g: Gpu, vmid: u32) -> Result<(), &'static str> {
            g.ecrit(self.vm + 0x6f4, 1 << vmid | 0x7c_0000);
            if jusqua(50, || g.lit(self.vm + 0x706) >> vmid & 1 != 0) { Ok(()) } else { Err("purge-muette") }
        }
        /// L'adresse qu'une table emploie pour la memoire graphique.
        pub(in super::super) fn base(self, g: Gpu) -> u64 { (g.lit(self.mc + 0x817) as u64) << 24 }
        /// Donne au VMID l'espace de tables `racine`. Il ne doit rien executer.
        pub(in super::super) fn installe(self, g: Gpu, vmid: u32, racine: u64) -> Result<(), &'static str> {
            let n = vmid as usize;
            // Les VMID non nuls ont une fenetre d'adresses identiques : fermee,
            // debut apres la fin (`gfxhub_v1_0_disable_identity_aperture`).
            for (o, v) in [(0x691, u32::MAX), (0x692, 0xf), (0x693, 0), (0x694, 0), (0x695, 0), (0x696, 0)] {
                g.ecrit(self.vm + o, v);
            }
            for (o, v) in [(0x72b, racine | 1), (0x74b, 0), (0x76b, (1 << 36) - 1)] {
                g.ecrit(self.vm + o + 2 * n, v as u32);
                g.ecrit(self.vm + o + 2 * n + 1, (v >> 32) as u32);
            }
            g.ecrit(self.vm + 0x6c0 + n, super::super::espace::CONTEXTE);
            self.oublie(g, vmid)
        }
        /// Ferme le VMID : toute adresse y faute.
        pub(in super::super) fn ferme(self, g: Gpu, vmid: u32) -> Result<(), &'static str> {
            g.ecrit(self.vm + 0x6c0 + vmid as usize, 0);
            self.oublie(g, vmid)
        }
        /// Premiere faute retenue : `(statut, adresse)`.
        pub(in super::super) fn faute(self, g: Gpu) -> Option<(u32, u64)> {
            let statut = g.lit(self.vm + 0x68b);
            let page = g.lit(self.vm + 0x68c) as u64 | (g.lit(self.vm + 0x68d) as u64 & 0xf) << 32;
            (statut != 0).then_some((statut, page << 12))
        }
        /// Oublie la faute, pour retenir la suivante.
        pub(in super::super) fn efface_faute(self, g: Gpu) {
            g.maj(self.vm + 0x687, 1, 1);
            g.maj(self.vm + 0x687, 1, 0);
        }
        /// Ferme toutes les pages de la table.
        pub(in super::super) fn vide(self, g: Gpu) {
            for i in 0..self.pages * 2 {
                g.pose(self.table + 4 * i, 0);
            }
            g.relit(self.table);
            g.vidange();
        }
    }
    /// Purge du traducteur de la copie.
    pub(in super::super) fn purge(g: Gpu) -> Result<(), &'static str> {
        if super::super::sdma::injectee(2) {
            return Err("purge-injectee");
        }
        HUB_COPIE.purge(g)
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
    fn fautes_nommees() {
        let f = |s| { let f = decode_faute(s); (f.vmid, f.client, f.ecriture, f.cause) };
        assert_eq!(f(1 | 1 << 4 | 5 << 9 | 1 << 18 | 3 << 20), (3, 5, true, "page-absente"));
        assert_eq!(f(2 << 4), (0, 0, false, "lecture-interdite"));
        assert_eq!(f(4 << 4 | 1 << 18), (0, 0, true, "ecriture-interdite"));
        assert_eq!(f(1 << 1 | 1 << 4), (0, 0, false, "table"));
        assert_eq!(f(1 << 8), (0, 0, false, "projection"));
    }

    #[test]
    fn plan_sans_chevauchement() {
        let zones = [(0, 64 << 20), (BUREAU, BUREAU_OCTETS), (ZONE, ZONE_OCTETS), (TMR, TMR_OCTETS as u64), (LIBRE.0, LIBRE.1 - LIBRE.0)];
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
