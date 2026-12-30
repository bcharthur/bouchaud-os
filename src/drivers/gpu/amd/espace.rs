//! Un espace d'adresses du GPU par application (etape 8 de `PILOTE_AMD_3D.md`) :
//! un VMID non nul et ses tables de pages, quatre niveaux de 512 entrees comme
//! celles du processeur. Une commande fausse y faute, elle ne sort pas.
//!
//! Sources, MIT : Linux v6.12, gfxhub_v1_0.c (`setup_vmid_config`),
//! gmc_v9_0.c, amdgpu_vm.h.

#[cfg(not(test))]
use alloc::vec::Vec;

pub const PAGE: u64 = 4096;
pub const LIT: u64 = 1 << 5;
pub const ECRIT: u64 = 1 << 6;
pub const EXECUTE: u64 = 1 << 4;
const VALIDE: u64 = 1;
/// Page de memoire ordinaire, coherente avec les caches du processeur.
pub const ORDINAIRE: u64 = 1 << 1 | 1 << 2;
const ADRESSE: u64 = 0x0000_ffff_ffff_f000;
/// Comment la page passe par le cache L2 de la carte (MTYPE, bits 57 et 58).
const CACHE: u64 = 3 << 57;
/// BOUCHAUD_AMD_HORS_CACHE_V1 : le mode de cache demande a la projection
/// (`AMDGPU_VM_MTYPE_*`), tel que `gmc_v9_0.c` le range dans la page. `None` :
/// inconnu. Mesa met ses listes de commandes hors du cache ; ignorer sa demande
/// laissait la carte relire celles d'avant, et s'arreter sans faute.
pub const fn mode_de_cache(drapeaux: u32) -> Option<u64> {
    Some(match drapeaux >> 5 & 0xf { 0 | 1 => 0, 2 | 5 => 1 << 57, 3 => 2 << 57, 4 => 3 << 57, _ => return None })
}
/// Quatre niveaux de neuf bits, et la page.
const LIMITE: u64 = 1 << 48;

/// Le reglage d'un contexte : ouvert, quatre niveaux, toute faute rend la page
/// de secours au lieu d'etre rejouee sans fin.
pub const CONTEXTE: u32 = 1 | 3 << 1 | 1 << 10 | 1 << 12 | 1 << 14 | 1 << 16 | 1 << 18 | 1 << 20 | 1 << 22;

/// Ou vivent les tables. Les adresses sont celles que le traducteur emploie.
pub trait Tables {
    fn lit(&self, adresse: u64) -> u64;
    fn ecrit(&mut self, adresse: u64, valeur: u64);
    /// Une page de table, remplie de zeros.
    fn prend(&mut self) -> Option<u64>;
}

pub struct Espace {
    racine: u64,
    tables: Vec<u64>,
}

impl Espace {
    pub fn neuf(t: &mut impl Tables) -> Option<Espace> {
        let racine = t.prend()?;
        Some(Espace { racine, tables: Vec::from([racine]) })
    }
    pub fn racine(&self) -> u64 { self.racine }
    /// Les pages de table prises, a rendre avec l'espace.
    pub fn tables(&self) -> &[u64] { &self.tables }

    /// Montre `octets` a l'adresse `ou`, avec `droits` ; `cible` donne la page a
    /// chaque decalage, avec `ORDINAIRE` hors de la carte. Rien
    /// n'est remplace : une adresse deja prise est refusee, avant toute ecriture.
    pub fn projette(&mut self, t: &mut impl Tables, ou: u64, octets: u64, cible: impl Fn(u64) -> u64, droits: u64) -> Result<(), &'static str> {
        let fin = ou.checked_add(octets).filter(|f| *f <= LIMITE).ok_or("hors-espace")?;
        if (ou | octets) % PAGE != 0 || octets == 0 || droits & !(LIT | ECRIT | EXECUTE | CACHE) != 0
            || droits & LIT == 0 || (0..octets).step_by(PAGE as usize).any(|d| cible(d) & !(ADRESSE | ORDINAIRE) != 0)
        {
            return Err("projection-invalide");
        }
        if (ou..fin).step_by(PAGE as usize).any(|a| self.traduit(t, a).is_some()) {
            return Err("deja-pris");
        }
        for a in (ou..fin).step_by(PAGE as usize) {
            let mut table = self.racine;
            for niveau in (1..4).rev() {
                let entree = table + 8 * rang(a, niveau);
                let v = t.lit(entree);
                table = if v & VALIDE != 0 { v & ADRESSE } else {
                    let Some(neuve) = t.prend() else {
                        // Ce qui est deja pose ne serait note nulle part : la page
                        // resterait lisible apres avoir ete rendue a une autre.
                        self.retire(t, ou, a - ou);
                        return Err("plus-de-tables");
                    };
                    self.tables.push(neuve);
                    t.ecrit(entree, neuve | VALIDE);
                    neuve
                };
            }
            t.ecrit(table + 8 * rang(a, 0), cible(a - ou) | droits | VALIDE);
        }
        Ok(())
    }

    /// Retire des pages ; les tables restent a l'espace.
    pub fn retire(&mut self, t: &mut impl Tables, ou: u64, octets: u64) {
        for a in (ou..ou.saturating_add(octets).min(LIMITE)).step_by(PAGE as usize) {
            if let Some(entree) = self.entree(t, a) {
                t.ecrit(entree, 0);
            }
        }
    }

    fn entree(&self, t: &impl Tables, a: u64) -> Option<u64> {
        let mut table = self.racine;
        for niveau in (1..4).rev() {
            let v = t.lit(table + 8 * rang(a, niveau));
            if v & VALIDE == 0 { return None; }
            table = v & ADRESSE;
        }
        Some(table + 8 * rang(a, 0))
    }

    /// L'adresse visee et ses droits, comme le materiel la lirait.
    pub fn traduit(&self, t: &impl Tables, a: u64) -> Option<(u64, u64)> {
        let v = t.lit(self.entree(t, a)?);
        (v & VALIDE != 0).then_some((v & ADRESSE | a % PAGE, v & (LIT | ECRIT | EXECUTE)))
    }
}

fn rang(adresse: u64, niveau: u32) -> u64 { adresse >> (12 + 9 * niveau) & 511 }

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Faux { mots: HashMap<u64, u64>, suivante: u64, reste: u32 }
    impl Faux {
        fn neuf(reste: u32) -> Faux { Faux { mots: HashMap::new(), suivante: 0x3_7600_0000, reste } }
    }
    impl Tables for Faux {
        fn lit(&self, a: u64) -> u64 { *self.mots.get(&a).unwrap_or(&0) }
        fn ecrit(&mut self, a: u64, v: u64) { assert_eq!(a % 8, 0); self.mots.insert(a, v); }
        fn prend(&mut self) -> Option<u64> {
            self.reste = self.reste.checked_sub(1)?;
            self.suivante += PAGE;
            Some(self.suivante)
        }
    }

    #[test]
    fn traduit_ce_qui_est_projete_et_rien_d_autre() {
        let mut t = Faux::neuf(64);
        let mut e = Espace::neuf(&mut t).unwrap();
        // A cheval sur deux tables du dernier niveau.
        let ou = (1 << 36) + (511 << 12);
        e.projette(&mut t, ou, 3 * PAGE, |d| 0x3_7700_0000 + d, LIT | ECRIT).unwrap();
        assert_eq!(e.traduit(&t, ou + 0x1234), Some((0x3_7700_1234, LIT | ECRIT)));
        assert_eq!(e.traduit(&t, ou + 2 * PAGE), Some((0x3_7700_2000, LIT | ECRIT)));
        assert_eq!((e.traduit(&t, ou - 1), e.traduit(&t, ou + 3 * PAGE), e.traduit(&t, 0)), (None, None, None));
        // Racine, deux niveaux partages, deux tables de pages.
        assert_eq!(e.tables().len(), 5);
        e.retire(&mut t, ou, PAGE);
        assert_eq!((e.traduit(&t, ou), e.traduit(&t, ou + PAGE).is_some()), (None, true));
    }

    #[test]
    fn les_commandes_hors_du_cache() {
        // Lire, ecrire, executer, hors cache : ce que Mesa demande pour elles.
        assert_eq!(mode_de_cache(0x8e), Some(3 << 57));
        assert_eq!(mode_de_cache(0x0e), Some(0));
        assert_eq!(mode_de_cache(6 << 5), None);
        let mut t = Faux::neuf(8);
        let mut e = Espace::neuf(&mut t).unwrap();
        e.projette(&mut t, 1 << 32, PAGE, |_| 0x5000, LIT | 3 << 57).unwrap();
        assert_eq!(t.lit(e.entree(&t, 1 << 32).unwrap()), 0x5000 | LIT | VALIDE | 3 << 57);
        assert_eq!(e.traduit(&t, 1 << 32), Some((0x5000, LIT)));
    }

    #[test]
    fn deux_espaces_ne_se_voient_pas() {
        let mut t = Faux::neuf(64);
        let (mut a, mut b) = (Espace::neuf(&mut t).unwrap(), Espace::neuf(&mut t).unwrap());
        a.projette(&mut t, 1 << 32, PAGE, |_| 0x1000, LIT).unwrap();
        assert_eq!(b.traduit(&t, 1 << 32), None);
        b.projette(&mut t, 1 << 32, PAGE, |_| 0x2000, LIT | EXECUTE).unwrap();
        b.projette(&mut t, 1 << 33, PAGE, |_| 0x7000 | ORDINAIRE, LIT).unwrap();
        assert_eq!(b.traduit(&t, 1 << 33), Some((0x7000, LIT)));
        assert_eq!((a.traduit(&t, 1 << 32), b.traduit(&t, 1 << 32)), (Some((0x1000, LIT)), Some((0x2000, LIT | EXECUTE))));
        assert!(a.tables().iter().all(|x| !b.tables().contains(x)));
    }

    #[test]
    fn refus() {
        let mut t = Faux::neuf(64);
        let mut e = Espace::neuf(&mut t).unwrap();
        for (ou, octets, cible, droits) in [(1, PAGE, 0, LIT), (0, 0, 0, LIT), (0, 100, 0, LIT), (0, PAGE, 8, LIT), (0, PAGE, 0, ECRIT),
            (0, PAGE, 0, LIT | 2), (LIMITE, PAGE, 0, LIT), (LIMITE - PAGE, 2 * PAGE, 0, LIT), (u64::MAX - 4095, PAGE, 0, LIT), (0, PAGE, LIMITE, LIT)]
        {
            assert!(e.projette(&mut t, ou, octets, |d| cible + d, droits).is_err(), "{:#x}", ou);
        }
        e.projette(&mut t, PAGE, PAGE, |_| 0x5000, LIT).unwrap();
        assert_eq!(e.projette(&mut t, 0, 3 * PAGE, |d| 0x9000 + d, LIT | ECRIT), Err("deja-pris"));
        assert_eq!((e.traduit(&t, 0), e.traduit(&t, PAGE)), (None, Some((0x5000, LIT))));
        // Plus de tables : refuse, sans rien montrer.
        let mut t = Faux::neuf(3);
        let mut e = Espace::neuf(&mut t).unwrap();
        assert_eq!(e.projette(&mut t, 0, PAGE, |_| 0, LIT), Err("plus-de-tables"));
        assert_eq!(e.traduit(&t, 0), None);
        // Plus de tables au milieu : ce qui etait deja pose est repris.
        let mut t = Faux::neuf(4);
        let mut e = Espace::neuf(&mut t).unwrap();
        let ou = 511 << 12;
        assert_eq!(e.projette(&mut t, ou, 2 * PAGE, |d| 0x9000 + d, LIT | ECRIT), Err("plus-de-tables"));
        assert_eq!((e.traduit(&t, ou), e.traduit(&t, ou + PAGE)), (None, None));
    }
}
