//! BOUCHAUD_CARTE_VMA_TRIEE_V1 -- la carte des VMA d'un espace, triee.
//!
//! Avant : un `Vec<Vma>` dans l'ordre d'insertion. Chaque faute de page le
//! parcourait EN ENTIER (region effective, puis regions recouvrant la page),
//! deux fois (jeton, puis revalidation), sous le verrou mm ; chaque `mmap`,
//! `munmap` ou `mprotect` le reconstruisait (allocation + copie), et la
//! recherche d'un trou etait quadratique. Un WebContent Ladybird porte ~4 000
//! VMA : plusieurs microsecondes par faute, pour des millions de fautes.
//!
//! Ici, la carte est triee par `debut`, et `fin_max[i]` garde la plus grande
//! fin du prefixe `0..=i`. Toute recherche est en O(log n + k), k = regions
//! de la fenetre, EXACTE meme quand des regions se recouvrent (overlays ELF :
//! deux PT_LOAD qui partagent une page de bordure) : les regions qui
//! recouvrent `[d, f)` ont toutes `debut < f` (un prefixe) et un indice `i`
//! tel que `fin_max[i] > d` (un suffixe, `fin_max` etant croissante).
//!
//! # La priorite d'insertion est EXPLICITE (BOUCHAUD_CARTE_VMA_RANG_V1)
//!
//! L'ancien modele etait un `Vec` dans l'ordre d'insertion ou « la derniere
//! region qui contient l'adresse fait foi » ; un decoupage (munmap, mprotect)
//! remettait ses fragments A LA PLACE de la region d'origine, un ajout
//! (MAP_FIXED, overlay) allait a la fin. Chaque region porte donc ici un
//! RANG : un ajout recoit un rang neuf, plus grand que tous les autres ; un
//! fragment herite du rang de sa region. La region effective est celle de
//! plus grand rang parmi celles qui contiennent l'adresse, et la composition
//! des octets d'une page partagee suit l'ordre des rangs : exactement
//! l'ancienne regle, pour TOUT recouvrement (inclusion, ordre d'insertion
//! decroissant, chevauchements multiples), sans hypothese sur le chargeur
//! ELF. Deux regions de meme rang sont des fragments d'une meme region :
//! elles ne se recouvrent jamais.
//!
//! Module pur (aucune dependance du noyau) : teste sur l'hote contre le
//! modele lineaire de reference (`tools/perf/test_carte_vma.rs`).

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
    /// Rang d'insertion de chaque region (herite par ses fragments).
    rangs: Vec<u64>,
    fin_max: Vec<u64>,
    suivant: u64,
}

impl<T> Deref for Carte<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.regions
    }
}

impl<T: Intervalle> Carte<T> {
    pub const fn new() -> Self {
        Self { regions: Vec::new(), rangs: Vec::new(), fin_max: Vec::new(), suivant: 0 }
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

    /// Ajoute une region, la plus recente de la carte : O(log n) pour la
    /// trouver, un decalage memoire, aucune reallocation de la carte.
    pub fn insere(&mut self, region: T) {
        let i = self.regions.partition_point(|r| r.debut() <= region.debut());
        self.regions.insert(i, region);
        self.rangs.insert(i, self.suivant);
        self.suivant += 1;
        self.recalcule_depuis(i);
    }

    /// Remplace les regions qui recouvrent `[d, f)` : `transforme` recoit
    /// chaque region de la fenetre et pousse ce qui en reste ; chaque
    /// fragment garde le rang de sa region. Seule la fenetre est reecrite.
    pub fn reecrit(&mut self, d: u64, f: u64, mut transforme: impl FnMut(T, &mut Vec<T>)) {
        if d >= f || self.regions.is_empty() {
            return;
        }
        let (lo, hi) = self.fenetre(d, f);
        if lo >= hi {
            return;
        }
        let mut nouvelles: Vec<(T, u64)> = Vec::with_capacity(hi - lo + 2);
        let mut fragments = Vec::with_capacity(3);
        for i in lo..hi {
            transforme(self.regions[i], &mut fragments);
            nouvelles.extend(fragments.drain(..).map(|r| (r, self.rangs[i])));
        }
        // Les fragments ne commencent jamais avant la fenetre (ils gardent
        // ou augmentent leur debut) : trier la seule fenetre suffit. L'ordre
        // entre debuts egaux n'a aucun sens ici, la priorite est le rang.
        nouvelles.sort_by_key(|(r, _)| r.debut());
        self.rangs.splice(lo..hi, nouvelles.iter().map(|&(_, rang)| rang));
        self.regions.splice(lo..hi, nouvelles.into_iter().map(|(r, _)| r));
        self.recalcule_depuis(lo);
    }

    /// La region effective en `addr` : la plus recente qui la contient.
    pub fn effective(&self, addr: u64) -> Option<T> {
        if self.regions.is_empty() {
            return None;
        }
        let (lo, hi) = self.fenetre(addr, addr.saturating_add(1));
        let mut meilleure: Option<(u64, T)> = None;
        for i in lo..hi {
            let region = self.regions[i];
            if region.debut() <= addr && addr < region.fin()
                && meilleure.is_none_or(|(rang, _)| self.rangs[i] > rang)
            {
                meilleure = Some((self.rangs[i], region));
            }
        }
        meilleure.map(|(_, region)| region)
    }

    fn indices(&self, d: u64, f: u64) -> impl Iterator<Item = usize> + '_ {
        let (lo, hi) = if d < f && !self.regions.is_empty() { self.fenetre(d, f) } else { (0, 0) };
        (lo..hi.max(lo)).filter(move |&i| self.regions[i].debut() < f && d < self.regions[i].fin())
    }

    /// Les regions qui recouvrent `[d, f)`, par debut croissant.
    pub fn recouvrantes(&self, d: u64, f: u64) -> impl Iterator<Item = T> + '_ {
        self.indices(d, f).map(move |i| self.regions[i])
    }

    /// Les regions qui recouvrent `[d, f)`, de la plus ancienne a la plus
    /// recente : l'ordre ou leurs octets se composent (la plus recente
    /// ecrit en dernier).
    pub fn recouvrantes_par_rang(&self, d: u64, f: u64) -> Vec<T> {
        let mut v: Vec<(u64, T)> = self.indices(d, f).map(|i| (self.rangs[i], self.regions[i])).collect();
        v.sort_by_key(|&(rang, _)| rang);
        v.into_iter().map(|(_, region)| region).collect()
    }

    /// La sous-carte des regions qui recouvrent `[d, f)`, rangs compris : ses
    /// reponses sur `[d, f)` sont celles de la carte entiere.
    pub fn extrait(&self, d: u64, f: u64) -> Self {
        let mut carte = Self::new();
        for i in self.indices(d, f) {
            carte.regions.push(self.regions[i]);
            carte.rangs.push(self.rangs[i]);
        }
        carte.suivant = self.suivant;
        carte.recalcule_depuis(0);
        carte
    }

    /// Invariants de la representation (tests hote et autotest) : triee par
    /// debut, `fin_max` exacte, deux regions de meme rang disjointes, rangs
    /// tous inferieurs a `suivant`.
    pub fn coherente(&self) -> bool {
        let n = self.regions.len();
        if self.rangs.len() != n || self.fin_max.len() != n {
            return false;
        }
        let mut max = 0;
        for i in 0..n {
            max = max.max(self.regions[i].fin());
            if self.fin_max[i] != max || self.rangs[i] >= self.suivant
                || (i > 0 && self.regions[i - 1].debut() > self.regions[i].debut())
            {
                return false;
            }
        }
        let mut par_rang: Vec<(u64, u64, u64)> =
            (0..n).map(|i| (self.rangs[i], self.regions[i].debut(), self.regions[i].fin())).collect();
        par_rang.sort_unstable();
        par_rang.windows(2).all(|w| w[0].0 != w[1].0 || w[0].2 <= w[1].1)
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
