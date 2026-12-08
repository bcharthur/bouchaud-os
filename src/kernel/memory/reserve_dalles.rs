//! BOUCHAUD_DALLES_RENDUES_V1 -- la reserve d'une classe, rangee PAR DALLE.
//!
//! Avant, la reserve d'une classe etait UNE pile de blocs : une dalle dont tous
//! les blocs y dormaient ne pouvait pas etre reconnue, donc jamais rendue au
//! compagnon (`heap.rs`, « Ce que les dalles ne rendent pas »). Ici chaque
//! dalle garde SA liste de blocs libres et son compte ; la classe chaine les
//! dalles qui ont au moins un bloc en reserve. Une dalle dont le compte atteint
//! son total est entierement libre : au-dela de `garder` dalles libres
//! conservees par classe, elle est detachee en O(1) et son adresse rendue a
//! l'appelant, qui la retire du registre et la rend au compagnon.
//!
//! Modele repris de vibeOS (`kernel/src/heap.rs`, listes libres par dalle et
//! retour des dalles vides ; MIT), reecrit pour la reserve existante : les
//! listes par CPU et le depot ne changent pas.
//!
//! # Invariants (sous le verrou de la reserve de la classe)
//! * un bloc en reserve est dans la liste de SA dalle et dans aucune autre ;
//! * `libres(d)` = longueur de la liste de `d`, `0 < libres(d) <= total(d)`
//!   pour toute dalle chainee, et une dalle non chainee a `libres(d) == 0` ;
//! * une dalle entierement libre conservee est en QUEUE de chaine (servie en
//!   dernier, pour que les dalles presque vides aient le temps de se vider) ;
//! * une dalle n'est rendue que si `libres == total` ET que l'appelant atteste
//!   qu'aucun bloc n'est vivant (double controle contre une double liberation).
//!
//! Le module n'alloue rien et ne connait ni le registre ni le compagnon : il
//! se teste seul (`tools/perf/test_reserve_dalles.rs`).

use core::sync::atomic::{AtomicUsize, Ordering};

/// Lecture et ecriture du lien d'un bloc libre (son premier mot).
pub trait Liens {
    /// # Securite
    /// `bloc` est un bloc libre de la reserve.
    unsafe fn lit(&self, bloc: usize) -> usize;
    /// # Securite
    /// Voir [`Liens::lit`].
    unsafe fn ecrit(&self, bloc: usize, suivant: usize);
}

/// La forme d'une dalle, telle que le registre la connait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forme {
    pub base: usize,
    pub octets: usize,
    pub taille: usize,
}

impl Forme {
    #[inline]
    pub fn total(&self) -> usize {
        if self.taille == 0 { 0 } else { self.octets / self.taille }
    }
    /// Un lien suivable : nul, ou un bloc aligne de CETTE dalle.
    #[inline]
    fn contient(&self, bloc: usize) -> bool {
        bloc >= self.base
            && bloc < self.base + self.octets
            && (bloc - self.base) % self.taille == 0
    }
}

/// L'etat d'une dalle dans la reserve de sa classe. Les champs ne changent
/// que sous le verrou de cette reserve ; les atomiques ne servent qu'a les
/// placer dans un tableau statique.
pub struct Fiche {
    tete: AtomicUsize,
    libres: AtomicUsize,
    /// Indice + 1 de la dalle suivante (0 : aucune).
    suivante: AtomicUsize,
    precedente: AtomicUsize,
    /// 1 si la dalle est une des dalles entierement libres conservees.
    gardee: AtomicUsize,
}

impl Fiche {
    pub const fn neuve() -> Self {
        Self {
            tete: AtomicUsize::new(0),
            libres: AtomicUsize::new(0),
            suivante: AtomicUsize::new(0),
            precedente: AtomicUsize::new(0),
            gardee: AtomicUsize::new(0),
        }
    }
    #[inline]
    pub fn libres(&self) -> usize { self.libres.load(Ordering::Relaxed) }
    /// Remet la fiche a zero : a l'enregistrement d'une dalle neuve.
    pub fn efface(&self) {
        self.tete.store(0, Ordering::Relaxed);
        self.libres.store(0, Ordering::Relaxed);
        self.suivante.store(0, Ordering::Relaxed);
        self.precedente.store(0, Ordering::Relaxed);
        self.gardee.store(0, Ordering::Relaxed);
    }
}

/// La chaine des dalles d'une classe qui ont des blocs en reserve.
pub struct Chaine {
    tete: AtomicUsize,
    queue: AtomicUsize,
    blocs: AtomicUsize,
    dalles: AtomicUsize,
    libres_gardees: AtomicUsize,
}

/// Ce que `depose` a fait du bloc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depot {
    Range,
    /// La dalle est entierement libre et au-dela de la reserve gardee : elle
    /// est detachee, ses blocs oublies. L'appelant la rend au compagnon.
    DalleARendre(usize),
    /// Entierement libre mais des blocs sont declares vivants : incoherence
    /// (double liberation ?). La dalle reste en reserve, jamais rendue.
    RefusVivants,
}

impl Chaine {
    pub const fn neuve() -> Self {
        Self {
            tete: AtomicUsize::new(0),
            queue: AtomicUsize::new(0),
            blocs: AtomicUsize::new(0),
            dalles: AtomicUsize::new(0),
            libres_gardees: AtomicUsize::new(0),
        }
    }
    #[inline]
    pub fn blocs(&self) -> usize { self.blocs.load(Ordering::Relaxed) }
    #[inline]
    pub fn dalles(&self) -> usize { self.dalles.load(Ordering::Relaxed) }
    #[inline]
    pub fn libres_gardees(&self) -> usize { self.libres_gardees.load(Ordering::Relaxed) }

    /// Oublie tout (abandon des caches au basculement d'arene).
    pub fn vide(&self, fiches: &[Fiche]) {
        let mut i = self.tete.load(Ordering::Relaxed);
        let mut pas = 0;
        while i != 0 && pas < fiches.len() {
            let f = &fiches[i - 1];
            i = f.suivante.load(Ordering::Relaxed);
            f.efface();
            pas += 1;
        }
        self.tete.store(0, Ordering::Relaxed);
        self.queue.store(0, Ordering::Relaxed);
        self.blocs.store(0, Ordering::Relaxed);
        self.dalles.store(0, Ordering::Relaxed);
        self.libres_gardees.store(0, Ordering::Relaxed);
    }

    fn detache(&self, fiches: &[Fiche], i: usize) {
        let f = &fiches[i];
        let p = f.precedente.load(Ordering::Relaxed);
        let s = f.suivante.load(Ordering::Relaxed);
        if p == 0 { self.tete.store(s, Ordering::Relaxed); } else { fiches[p - 1].suivante.store(s, Ordering::Relaxed); }
        if s == 0 { self.queue.store(p, Ordering::Relaxed); } else { fiches[s - 1].precedente.store(p, Ordering::Relaxed); }
        f.suivante.store(0, Ordering::Relaxed);
        f.precedente.store(0, Ordering::Relaxed);
        self.dalles.fetch_sub(1, Ordering::Relaxed);
    }

    fn en_tete(&self, fiches: &[Fiche], i: usize) {
        let t = self.tete.load(Ordering::Relaxed);
        fiches[i].precedente.store(0, Ordering::Relaxed);
        fiches[i].suivante.store(t, Ordering::Relaxed);
        if t == 0 { self.queue.store(i + 1, Ordering::Relaxed); } else { fiches[t - 1].precedente.store(i + 1, Ordering::Relaxed); }
        self.tete.store(i + 1, Ordering::Relaxed);
        self.dalles.fetch_add(1, Ordering::Relaxed);
    }

    fn en_queue(&self, fiches: &[Fiche], i: usize) {
        let q = self.queue.load(Ordering::Relaxed);
        fiches[i].suivante.store(0, Ordering::Relaxed);
        fiches[i].precedente.store(q, Ordering::Relaxed);
        if q == 0 { self.tete.store(i + 1, Ordering::Relaxed); } else { fiches[q - 1].suivante.store(i + 1, Ordering::Relaxed); }
        self.queue.store(i + 1, Ordering::Relaxed);
        self.dalles.fetch_add(1, Ordering::Relaxed);
    }

    /// Range `bloc` dans la liste de sa dalle `i` de forme `forme`.
    /// `vivants` est le compte de blocs vivants que le registre tient pour
    /// cette dalle ; `garder` le nombre de dalles entierement libres que la
    /// classe conserve.
    ///
    /// # Securite
    /// Sous le verrou de la reserve ; `bloc` est un bloc libre de la dalle `i`.
    pub unsafe fn depose(
        &self, fiches: &[Fiche], i: usize, forme: Forme, bloc: usize,
        vivants: usize, garder: usize, liens: &impl Liens,
    ) -> Depot {
        let f = &fiches[i];
        let avant = f.libres.load(Ordering::Relaxed);
        liens.ecrit(bloc, f.tete.load(Ordering::Relaxed));
        f.tete.store(bloc, Ordering::Relaxed);
        let libres = avant + 1;
        f.libres.store(libres, Ordering::Relaxed);
        self.blocs.fetch_add(1, Ordering::Relaxed);
        if avant == 0 {
            self.en_tete(fiches, i);
        }
        if libres < forme.total() {
            return Depot::Range;
        }
        if vivants != 0 {
            return Depot::RefusVivants;
        }
        if self.libres_gardees.load(Ordering::Relaxed) < garder {
            self.libres_gardees.fetch_add(1, Ordering::Relaxed);
            f.gardee.store(1, Ordering::Relaxed);
            self.detache(fiches, i);
            self.en_queue(fiches, i);
            return Depot::Range;
        }
        self.detache(fiches, i);
        self.blocs.fetch_sub(libres, Ordering::Relaxed);
        f.efface();
        Depot::DalleARendre(forme.base)
    }

    /// Detache au plus `lot` blocs, chaines, de la dalle de tete. Rend
    /// `(tete, compte, liens_refuses)`, ou `None` si la reserve est vide.
    /// `forme_de(i)` donne la forme de la dalle `i` (le registre).
    ///
    /// # Securite
    /// Sous le verrou de la reserve.
    pub unsafe fn retire(
        &self, fiches: &[Fiche], lot: usize, forme_de: impl Fn(usize) -> Forme, liens: &impl Liens,
    ) -> Option<(usize, usize, usize)> {
        let t = self.tete.load(Ordering::Relaxed);
        if t == 0 || lot == 0 {
            return None;
        }
        let i = t - 1;
        let f = &fiches[i];
        let forme = forme_de(i);
        let libres = f.libres.load(Ordering::Relaxed);
        if f.gardee.swap(0, Ordering::Relaxed) != 0 {
            self.libres_gardees.fetch_sub(1, Ordering::Relaxed);
        }
        let tete = f.tete.load(Ordering::Relaxed);
        let mut refuses = 0;
        if tete == 0 || !forme.contient(tete) {
            // Liste corrompue : la dalle est abandonnee a la reserve (jamais
            // rendue, puisque son compte n'atteindra plus son total).
            refuses += 1;
            self.blocs.fetch_sub(libres, Ordering::Relaxed);
            f.tete.store(0, Ordering::Relaxed);
            f.libres.store(0, Ordering::Relaxed);
            self.detache(fiches, i);
            return if self.tete.load(Ordering::Relaxed) != 0 {
                self.retire(fiches, lot, forme_de, liens).map(|(a, b, c)| (a, b, c + refuses))
            } else {
                None
            };
        }
        let mut dernier = tete;
        let mut compte = 1;
        while compte < lot && compte < libres {
            let s = liens.lit(dernier);
            if s == 0 || !forme.contient(s) {
                if s != 0 { refuses += 1; }
                break;
            }
            dernier = s;
            compte += 1;
        }
        let reste = liens.lit(dernier);
        liens.ecrit(dernier, 0);
        let reste_valide = reste != 0 && forme.contient(reste) && compte < libres;
        let restants = if reste_valide { libres - compte } else { 0 };
        if !reste_valide && libres > compte {
            refuses += 1;
        }
        f.tete.store(if reste_valide { reste } else { 0 }, Ordering::Relaxed);
        f.libres.store(restants, Ordering::Relaxed);
        self.blocs.fetch_sub(libres - restants, Ordering::Relaxed);
        if restants == 0 {
            self.detache(fiches, i);
        }
        Some((tete, compte, refuses))
    }
}
