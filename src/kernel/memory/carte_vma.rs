//! BOUCHAUD_CARTE_VMA_TRIEE_V1 -- la carte des VMA d'un espace, triee.
//!
//! Avant : un `Vec<Vma>` dans l'ordre d'insertion. Chaque faute de page le
//! parcourait EN ENTIER (region effective, puis regions recouvrant la page),
//! deux fois (jeton, puis revalidation), sous le verrou mm ; chaque `mmap`,
//! `munmap` ou `mprotect` le reconstruisait (allocation + copie), et la
//! recherche d'un trou etait quadratique. Un WebContent Ladybird porte ~4 000
//! VMA : plusieurs microsecondes par faute, pour des millions de fautes.
//!
//! Ici, la carte est triee par `debut` (stable : a debut egal, l'ordre
//! d'insertion), et `fin_max[i]` garde la plus grande fin du prefixe `0..=i`.
//! Toute recherche est en O(log n + k), k = regions recouvrant la cible,
//! EXACTE meme quand des regions se recouvrent (overlays ELF : deux PT_LOAD
//! qui partagent une page de bordure) :
//!
//!   * les regions qui recouvrent `[d, f)` ont toutes `debut < f` (un prefixe)
//!     et sont a un indice `i` tel que `fin_max[i] > d` (un suffixe, puisque
//!     `fin_max` est croissante) ;
//!   * la region EFFECTIVE en `addr` est, parmi celles qui la contiennent,
//!     celle de plus grand `debut`, et a debut egal la plus tardive. Pour des
//!     PT_LOAD croissants (exiges par la specification ELF), c'est exactement
//!     l'ancienne regle « la derniere inseree fait foi ».
//!
//! Module pur (aucune dependance du noyau) : teste sur l'hote contre la
//! recherche lineaire de reference (`tools/perf/test_carte_vma.rs`).

use alloc::vec::Vec;
use core::ops::Deref;

/// Un intervalle `[debut, fin)` de la carte.
pub trait Intervalle: Copy {
    fn debut(&self) -> u64;
    fn fin(&self) -> u64;
}

#[derive(Clone, Debug, Default)]
pub struct Carte<T> {
    regions: Vec<T>,
    fin_max: Vec<u64>,
}

impl<T> Deref for Carte<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.regions
    }
}

impl<T: Intervalle> Carte<T> {
    pub const fn new() -> Self {
        Self { regions: Vec::new(), fin_max: Vec::new() }
    }

    /// Une carte construite d'un bloc (exec, fork) : triee ici.
    pub fn depuis(regions: Vec<T>) -> Self {
        let mut carte = Self { regions, fin_max: Vec::new() };
        carte.regions.sort_by_key(|r| r.debut());
        carte.recalcule_depuis(0);
        carte
    }

    fn recalcule_depuis(&mut self, depuis: usize) {
        self.fin_max.truncate(depuis);
        let mut max = if depuis == 0 { 0 } else { self.fin_max[depuis - 1] };
        for region in &self.regions[depuis..] {
            max = max.max(region.fin());
            self.fin_max.push(max);
        }
    }

    /// Fenetre `[lo, hi)` qui contient TOUTES les regions recouvrant `[d, f)`
    /// (et, avec des overlays, possiblement quelques autres).
    fn fenetre(&self, d: u64, f: u64) -> (usize, usize) {
        let hi = self.regions.partition_point(|r| r.debut() < f);
        let lo = self.fin_max[..hi].partition_point(|&m| m <= d);
        (lo, hi)
    }

    /// Ajoute une region a sa place (apres celles de meme debut) : O(log n)
    /// pour la trouver, un decalage memoire, aucune reallocation de la carte.
    pub fn insere(&mut self, region: T) {
        let i = self.regions.partition_point(|r| r.debut() <= region.debut());
        self.regions.insert(i, region);
        self.recalcule_depuis(i);
    }

    /// Remplace les regions qui recouvrent `[d, f)` : `transforme` recoit
    /// chaque region de la fenetre et pousse ce qui en reste. Seule la
    /// fenetre est reecrite, la carte reste triee.
    pub fn reecrit(&mut self, d: u64, f: u64, mut transforme: impl FnMut(T, &mut Vec<T>)) {
        if d >= f || self.regions.is_empty() {
            return;
        }
        let (lo, hi) = self.fenetre(d, f);
        if lo >= hi {
            return;
        }
        let mut nouvelles = Vec::with_capacity(hi - lo + 2);
        for region in self.regions[lo..hi].iter().copied() {
            transforme(region, &mut nouvelles);
        }
        // Les fragments gardent ou augmentent leur debut, sans depasser `f` :
        // un tri STABLE de la seule fenetre suffit, et il ne permute jamais
        // deux regions qui se recouvrent (voir les tests hote).
        nouvelles.sort_by_key(|r| r.debut());
        self.regions.splice(lo..hi, nouvelles);
        self.recalcule_depuis(lo);
    }

    /// La region effective en `addr`.
    pub fn effective(&self, addr: u64) -> Option<T> {
        let hi = self.regions.partition_point(|r| r.debut() <= addr);
        for i in (0..hi).rev() {
            if self.fin_max[i] <= addr {
                return None;
            }
            if self.regions[i].fin() > addr {
                return Some(self.regions[i]);
            }
        }
        None
    }

    /// Les regions qui recouvrent `[d, f)`, dans l'ordre de la carte.
    pub fn recouvrantes(&self, d: u64, f: u64) -> impl Iterator<Item = T> + '_ {
        let (lo, hi) = if d < f && !self.regions.is_empty() { self.fenetre(d, f) } else { (0, 0) };
        self.regions[lo..hi.max(lo)]
            .iter()
            .copied()
            .filter(move |r| r.debut() < f && d < r.fin())
    }

    pub fn chevauche(&self, d: u64, f: u64) -> bool {
        self.recouvrantes(d, f).next().is_some()
    }

    /// La plus grande fin parmi les regions qui recouvrent `[d, f)`.
    pub fn fin_des_recouvrantes(&self, d: u64, f: u64) -> Option<u64> {
        self.recouvrantes(d, f).map(|r| r.fin()).max()
    }

    /// Derniere region finissant avant ou en `addr` (plus grande fin) et
    /// premiere region commencant apres `addr` (plus petit debut).
    pub fn voisines(&self, addr: u64) -> (Option<T>, Option<T>) {
        let apres_i = self.regions.partition_point(|r| r.debut() <= addr);
        let apres = self.regions.get(apres_i).copied();
        let mut avant: Option<T> = None;
        for i in (0..apres_i).rev() {
            let region = self.regions[i];
            if region.fin() <= addr && avant.is_none_or(|a| region.fin() > a.fin()) {
                avant = Some(region);
            }
            // Plus rien avant `i` ne peut finir plus tard que la meilleure.
            if let Some(a) = avant {
                if i == 0 || self.fin_max[i - 1] <= a.fin() {
                    break;
                }
            }
        }
        (avant, apres)
    }
}
