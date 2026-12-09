//! Les lignes qui n'ont pas obtenu le jeton serie, rangees entieres
//! (BOUCHAUD_SERIE_JAMAIS_SANS_JETON_V1).
//!
//! Un anneau par coeur. Un seul ECRIVAIN : le coeur proprietaire, interruptions
//! masquees (le repli se decide dans la course masquee de `sous_jeton`) --
//! rien ne peut l'interrompre au milieu d'une ligne. Un seul LECTEUR a la
//! fois : le detenteur du jeton, qui vide les anneaux AVANT sa propre ligne
//! (l'ordre d'un ecrivain est garde : sa ligne suivante ne peut pas doubler
//! celle qui attend). Chaque enregistrement : longueur (2 octets) puis la
//! ligne ; une ligne qui ne tient pas est refusee entiere.
//!
//! Module pur (atomiques et `UnsafeCell`) : `tools/serie/test_differees.rs`.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

pub struct Anneau<const N: usize> {
    /// Position de lecture (croissante), ecrite par le lecteur seul.
    tete: AtomicUsize,
    /// Position d'ecriture (croissante), ecrite par l'ecrivain seul.
    queue: AtomicUsize,
    octets: UnsafeCell<[u8; N]>,
}

// SAFETY : un ecrivain unique (coeur proprietaire, interruptions masquees)
// et un lecteur unique a la fois (detenteur du jeton) ; chacun ne touche que
// les octets que l'autre a publies (Release/Acquire sur `queue` et `tete`).
unsafe impl<const N: usize> Sync for Anneau<N> {}

impl<const N: usize> Anneau<N> {
    pub const fn neuf() -> Self {
        Self { tete: AtomicUsize::new(0), queue: AtomicUsize::new(0), octets: UnsafeCell::new([0; N]) }
    }

    /// Range une ligne ENTIERE. Rend `false` -- rien d'ecrit -- si elle ne
    /// tient pas. Ecrivain unique.
    pub fn range(&self, ligne: &[u8]) -> bool {
        if ligne.is_empty() {
            return true;
        }
        if ligne.len() > u16::MAX as usize {
            return false;
        }
        let q = self.queue.load(Ordering::Relaxed);
        let t = self.tete.load(Ordering::Acquire);
        let libre = N - (q - t);
        if libre < 2 + ligne.len() {
            return false;
        }
        let n = ligne.len() as u16;
        let base = self.octets.get() as *mut u8;
        let pose = |k: usize, b: u8| unsafe { *base.add((q + k) % N) = b };
        pose(0, n as u8);
        pose(1, (n >> 8) as u8);
        for (k, &b) in ligne.iter().enumerate() {
            pose(2 + k, b);
        }
        self.queue.store(q + 2 + ligne.len(), Ordering::Release);
        true
    }

    /// Vide les lignes rangees, dans l'ordre, chacune entiere : `emet` recoit
    /// une ligne en un ou deux morceaux (l'anneau qui tourne). Rend le nombre
    /// de lignes. Lecteur unique.
    pub fn vide(&self, mut emet: impl FnMut(&[u8])) -> usize {
        let mut t = self.tete.load(Ordering::Relaxed);
        let q = self.queue.load(Ordering::Acquire);
        let base = self.octets.get() as *const u8;
        let lis = |k: usize| unsafe { *base.add(k % N) };
        let mut lignes = 0;
        while t < q {
            let n = lis(t) as usize | (lis(t + 1) as usize) << 8;
            let debut = (t + 2) % N;
            let premier = n.min(N - debut);
            // SAFETY : [debut, debut + premier) et [0, n - premier) sont dans
            // l'anneau, publies par l'ecrivain avant `queue`.
            unsafe {
                emet(core::slice::from_raw_parts(base.add(debut), premier));
                if n > premier {
                    emet(core::slice::from_raw_parts(base, n - premier));
                }
            }
            t += 2 + n;
            lignes += 1;
        }
        self.tete.store(t, Ordering::Release);
        lignes
    }

    pub fn est_vide(&self) -> bool {
        self.tete.load(Ordering::Acquire) == self.queue.load(Ordering::Acquire)
    }

    /// BOUCHAUD_CONSOLE_ORDRE_DIFFEREES_V1 : octets ecrits depuis la
    /// creation (croissant) -- le repere d'ordre d'un enregistrement.
    pub fn ecrits(&self) -> usize {
        self.queue.load(Ordering::Acquire)
    }

    /// Octets retires depuis la creation (croissant) : tout enregistrement
    /// commence avant `lus()` est sorti en entier.
    pub fn lus(&self) -> usize {
        self.tete.load(Ordering::Acquire)
    }

    /// Octets occupes (enregistrements et leurs longueurs).
    pub fn occupation(&self) -> usize {
        self.queue.load(Ordering::Acquire) - self.tete.load(Ordering::Acquire)
    }

    /// BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : range UN enregistrement de `total`
    /// octets ecrit en plusieurs morceaux (prefixe, puis contenu...). `ecrit`
    /// recoit une fonction de pose a appeler dans l'ordre. L'enregistrement
    /// n'est PUBLIE que si exactement `total` octets ont ete poses : une ligne
    /// est entiere ou absente. Rend `false` -- rien de publie -- si elle ne
    /// tient pas ou si le compte ne tombe pas juste. Ecrivain unique.
    pub fn range_morceaux(&self, total: usize, ecrit: impl FnOnce(&mut dyn FnMut(&[u8]))) -> bool {
        if total == 0 {
            return true;
        }
        if total > u16::MAX as usize {
            return false;
        }
        let q = self.queue.load(Ordering::Relaxed);
        let t = self.tete.load(Ordering::Acquire);
        if N - (q - t) < 2 + total {
            return false;
        }
        let base = self.octets.get() as *mut u8;
        let n = total as u16;
        // SAFETY : ces positions sont libres (`q - t + 2 + total <= N`), le
        // lecteur ne les lit qu'apres la publication de `queue`.
        unsafe {
            *base.add(q % N) = n as u8;
            *base.add((q + 1) % N) = (n >> 8) as u8;
        }
        let mut pose = 0usize;
        ecrit(&mut |morceau: &[u8]| {
            // La reservation est toujours privee jusqu'au store Release de queue.
            // Une tranche depassant la longueur promise invalide tout le message.
            if morceau.len() > total.saturating_sub(pose) {
                pose = total + 1;
                return;
            }
            if morceau.is_empty() {
                return;
            }
            let debut = (q + 2 + pose) % N;
            let premier = morceau.len().min(N - debut);
            // SAFETY : les deux plages sont dans la reservation libre et
            // disjointes de la tranche source. Aucun lecteur ne les voit.
            unsafe {
                core::ptr::copy_nonoverlapping(morceau.as_ptr(), base.add(debut), premier);
                if premier < morceau.len() {
                    core::ptr::copy_nonoverlapping(morceau.as_ptr().add(premier), base, morceau.len() - premier);
                }
            }
            pose += morceau.len();
        });
        if pose != total {
            return false;
        }
        self.queue.store(q + 2 + total, Ordering::Release);
        true
    }

    /// BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : l'enregistrement de tete, SANS le
    /// retirer -- `(position, longueur)`. Avec `lis` et `retire`, un
    /// enregistrement se lit en plusieurs fois, par des lecteurs successifs
    /// (un seul a la fois). Lecteur unique.
    pub fn premier(&self) -> Option<(usize, usize)> {
        let t = self.tete.load(Ordering::Relaxed);
        let q = self.queue.load(Ordering::Acquire);
        if t >= q {
            return None;
        }
        let base = self.octets.get() as *const u8;
        // SAFETY : [t, t + 2) est publie (t < q).
        let n = unsafe { *base.add(t % N) as usize | (*base.add((t + 1) % N) as usize) << 8 };
        Some((t, n))
    }

    /// Les octets `[de, a)` de l'enregistrement en `t` (rendu par `premier`),
    /// en un ou deux morceaux. Lecteur unique.
    pub fn lis(&self, t: usize, de: usize, a: usize, mut emet: impl FnMut(&[u8])) {
        if de >= a {
            return;
        }
        let base = self.octets.get() as *const u8;
        let debut = (t + 2 + de) % N;
        let n = a - de;
        let premier = n.min(N - debut);
        // SAFETY : [t + 2 + de, t + 2 + a) est dans l'enregistrement publie.
        unsafe {
            emet(core::slice::from_raw_parts(base.add(debut), premier));
            if n > premier {
                emet(core::slice::from_raw_parts(base, n - premier));
            }
        }
    }

    /// Retire l'enregistrement en `t`, de `n` octets (rendu par `premier`).
    /// Lecteur unique.
    pub fn retire(&self, t: usize, n: usize) {
        self.tete.store(t + 2 + n, Ordering::Release);
    }

    /// Vide UN enregistrement, s'il y en a un : `emet` le recoit en un ou deux
    /// morceaux. Lecteur unique.
    pub fn vide_un(&self, mut emet: impl FnMut(&[u8])) -> bool {
        let t = self.tete.load(Ordering::Relaxed);
        let q = self.queue.load(Ordering::Acquire);
        if t >= q {
            return false;
        }
        let base = self.octets.get() as *const u8;
        let lis = |k: usize| unsafe { *base.add(k % N) };
        let n = lis(t) as usize | (lis(t + 1) as usize) << 8;
        let debut = (t + 2) % N;
        let premier = n.min(N - debut);
        // SAFETY : comme `vide`.
        unsafe {
            emet(core::slice::from_raw_parts(base.add(debut), premier));
            if n > premier {
                emet(core::slice::from_raw_parts(base, n - premier));
            }
        }
        self.tete.store(t + 2 + n, Ordering::Release);
        true
    }
}

/// BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : longueur de `octets` une fois un prefixe de
/// `prefixe` octets pose devant chaque debut de ligne non vide. `debut_ligne` :
/// le dernier octet range avant celui-ci etait-il un saut de ligne ?
pub fn longueur_prefixee(octets: &[u8], prefixe: usize, mut debut_ligne: bool) -> usize {
    let mut n = octets.len();
    for &b in octets {
        if debut_ligne && b != b'\n' {
            n += prefixe;
        }
        debut_ligne = b == b'\n';
    }
    n
}

/// Le nombre de lignes internes depend du message seul. Le producteur
/// l'etablit avant de masquer les interruptions et de reserver l'anneau.
pub struct Prefixes<'a> {
    octets: &'a [u8],
    internes: usize,
}

impl<'a> Prefixes<'a> {
    pub fn prepare(octets: &'a [u8]) -> Self {
        let internes = longueur_prefixee(octets, 1, false) - octets.len();
        Self { octets, internes }
    }

    fn premiere(&self, debut: bool) -> bool {
        debut && self.octets.first().is_some_and(|b| *b != b'\n')
    }

    pub fn longueur(&self, prefixe: usize, debut: bool) -> usize {
        self.octets.len() + (self.internes + usize::from(self.premiere(debut))) * prefixe
    }

    pub fn pose(&self, prefixe: &[u8], debut: bool, pose: &mut dyn FnMut(&[u8])) -> bool {
        if self.internes != 0 {
            return pose_prefixee(self.octets, prefixe, debut, pose);
        }
        if self.premiere(debut) {
            pose(prefixe);
        }
        pose(self.octets);
        self.octets.last().map_or(debut, |b| *b == b'\n')
    }
}

/// Pose `octets`, `prefixe` devant chaque debut de ligne non vide, dans
/// l'ordre ; rend le nouvel etat « debut de ligne ». Le meme parcours que
/// `longueur_prefixee` : `range_morceaux` recoit exactement ce qui a ete compte.
pub fn pose_prefixee(octets: &[u8], prefixe: &[u8], mut debut_ligne: bool, pose: &mut dyn FnMut(&[u8])) -> bool {
    let mut depuis = 0usize;
    for (i, &b) in octets.iter().enumerate() {
        if debut_ligne && b != b'\n' {
            pose(&octets[depuis..i]);
            pose(prefixe);
            depuis = i;
        }
        debut_ligne = b == b'\n';
    }
    pose(&octets[depuis..]);
    debut_ligne
}

/// BOUCHAUD_CONSOLE_ORDRE_DIFFEREES_V2 -- LA PLUS ANCIENNE LIGNE DIFFEREE MURE.
///
/// Chaque ligne differee porte un repere -- la position d'ecriture de
/// l'anneau de la console quand elle a ete differee -- et un numero d'ordre
/// GLOBAL, pris a l'arrivee. Une ligne est mure quand la lecture de l'anneau
/// a atteint son repere ; la plus ancienne sort d'abord : plus petit repere,
/// puis plus petit numero.
///
/// Le numero manquait. Console repliee (ou verrou de l'anneau suspendu), la
/// position d'ecriture n'avance plus : toutes les lignes differees portent le
/// MEME repere, et l'egalite se departageait par l'ordre des coeurs. Un
/// ecrivain qui changeait de coeur entre deux lignes differees les voyait
/// sortir inversees -- os-primitives 63b519a8 (KVM SMP4, jeton tenu 12 s,
/// repli) : « ecrivain 1, ligne 0052 apres 0053 », 12 lignes differees.
///
/// `candidats` : `(coeur, repere, numero)` de la tete de chaque anneau.
/// Rend le coeur dont la tete sort maintenant, ou `None`.
pub fn plus_ancienne_mure(candidats: impl Iterator<Item = (usize, u64, u64)>, lus: u64) -> Option<usize> {
    let mut choix: Option<(usize, (u64, u64))> = None;
    for (coeur, repere, numero) in candidats {
        if repere <= lus && choix.map_or(true, |(_, cle)| (repere, numero) < cle) {
            choix = Some((coeur, (repere, numero)));
        }
    }
    choix.map(|(coeur, _)| coeur)
}

/// BOUCHAUD_CONSOLE_PERTE_SIGNALEE_V1 : `[CONSOLE-PERTE] cpu=C lignes=L
/// octets=B\n` dans `tampon`, sans allocation (contextes masques). Rend la
/// longueur ecrite ; tronque proprement si `tampon` est trop court.
pub fn marqueur_perte(tampon: &mut [u8], cpu: usize, lignes: u64, octets: u64) -> usize {
    struct Pile<'a> { t: &'a mut [u8], n: usize }
    impl core::fmt::Write for Pile<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let place = self.t.len().saturating_sub(self.n + 1);
            let k = s.len().min(place);
            self.t[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
            self.n += k;
            Ok(())
        }
    }
    let mut p = Pile { t: tampon, n: 0 };
    let _ = core::fmt::write(&mut p, format_args!("[CONSOLE-PERTE] cpu={} lignes={} octets={}", cpu, lignes, octets));
    let n = p.n;
    if n < tampon.len() {
        tampon[n] = b'\n';
        n + 1
    } else {
        n
    }
}

/// Un seul producteur de pertes par coeur, interruptions masquees.
pub struct Pertes {
    sequence: AtomicU64,
    lignes: AtomicU64,
    octets: AtomicU64,
    signalees: AtomicU64,
    octets_signales: AtomicU64,
    publication: AtomicBool,
}

impl Pertes {
    pub const fn neuf() -> Self {
        Self {
            sequence: AtomicU64::new(0), lignes: AtomicU64::new(0), octets: AtomicU64::new(0),
            signalees: AtomicU64::new(0), octets_signales: AtomicU64::new(0),
            publication: AtomicBool::new(false),
        }
    }

    pub fn note(&self, octets: usize) {
        self.sequence.fetch_add(1, Ordering::SeqCst);
        self.octets.fetch_add(octets as u64, Ordering::SeqCst);
        self.lignes.fetch_add(1, Ordering::SeqCst);
        self.sequence.fetch_add(1, Ordering::SeqCst);
    }

    pub fn bilan(&self) -> (u64, u64) {
        let signalees = self.signalees.load(Ordering::Acquire);
        (signalees, self.lignes.load(Ordering::Acquire).wrapping_sub(signalees))
    }

    /// Une seule tentative, y compris si une IRQ interrompt le publieur.
    /// La dette reste visible jusqu'au commit dans l'anneau ou sur le port.
    /// Les pertes survenues pendant la copie appartiennent au prochain marqueur.
    pub fn publie(&self, range: impl FnOnce(u64, u64) -> bool) -> bool {
        if self.bilan().1 == 0 { return true; }
        if self.publication.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return false;
        }
        let seq = self.sequence.load(Ordering::SeqCst);
        let lignes = self.lignes.load(Ordering::SeqCst);
        let octets = self.octets.load(Ordering::SeqCst);
        let fait = if seq & 1 != 0 || seq != self.sequence.load(Ordering::SeqCst) {
            false
        } else {
            let n = lignes.wrapping_sub(self.signalees.load(Ordering::Relaxed));
            let taille = octets.wrapping_sub(self.octets_signales.load(Ordering::Relaxed));
            if n == 0 { true } else if range(n, taille) {
                self.octets_signales.store(octets, Ordering::Relaxed);
                self.signalees.store(lignes, Ordering::Release);
                true
            } else { false }
        };
        self.publication.store(false, Ordering::Release);
        fait
    }
}
