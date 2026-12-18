//! La file d'execution par CPU : deux bandes, des bitmaps, aucune allocation.
//!
//! # Ce qui etait la, et ce que cela coutait
//!
//! La file etait un `SpinLockIrq<Vec<u64>>`, et les quatre operations du
//! chemin chaud etaient exactement les quatre plus mauvaises que ce type
//! offre :
//!
//!   * `contains()` -- lineaire, a chaque mise en file, pour dedupliquer ;
//!   * `remove(0)` -- lineaire, et il DEPLACE tout le vecteur, a chaque
//!     election ;
//!   * `push()` -- peut REALLOUER, donc allouer, interruptions masquees, sous
//!     un verrou, depuis un gestionnaire d'interruption ;
//!   * `len()` -- prend le verrou, alors que le choix du CPU d'accueil
//!     (`choose_runq_cpu`) l'appelle une fois PAR CPU a chaque reveil.
//!
//! Et la priorite `Interactive` n'existait nulle part dans la structure : le
//! commentaire promettait un tourniquet a deux etages, la file etait une seule
//! FIFO. Une tache interactive attendait derriere le rendu.
//!
//! # La structure
//!
//! Deux BANDES par CPU -- interactive, normale --, chacune un BITMAP
//! d'emplacements du registre des taches. Un emplacement est un numero borne
//! (`EMPLACEMENTS`), donc un bit ; l'appartenance est un test de bit, la mise
//! en file un `fetch_or`, le retrait un `fetch_and`.
//!
//!   * mise en file    : O(1), un `fetch_or`, jamais d'allocation ;
//!   * retrait         : O(1), un mot de resume puis un `trailing_zeros` ;
//!   * appartenance    : O(1), un test de bit ;
//!   * longueur        : O(1), un compteur atomique, SANS VERROU.
//!
//! Il n'y a plus de verrou du tout. C'est ce qui ferme, par construction, la
//! reentrance par interruption que `SpinLockIrq` ne faisait que masquer : un
//! gestionnaire d'interruption qui met une tache en file execute un `fetch_or`
//! sur un mot, pas une section critique.
//!
//! # L'exactement-une-fois
//!
//! Deux CPU peuvent viser le meme bit. Le protocole est celui de l'echange
//! atomique, pas celui de l'exclusion :
//!
//!   * mise en file : `fetch_or` ; celui qui observe le bit A ZERO avant lui
//!     est le seul a compter une entree. Les autres sont des DOUBLONS, comptes
//!     comme tels, et ne creent pas de seconde entree ;
//!   * retrait : `fetch_and` ; celui qui observe le bit A UN avant lui est le
//!     seul a servir la tache. Les autres recommencent.
//!
//! Une tache ne peut donc etre ni perdue ni servie deux fois, y compris quand
//! deux coeurs elisent en meme temps.
//!
//! # La generation, et pourquoi elle ne tient pas dans le bit
//!
//! Un emplacement se recycle. Un bit seul designerait alors la tache SUIVANTE,
//! qui n'a rien demande -- c'est le probleme ABA, et c'est pour lui que la file
//! portait des identites empaquetees et non des indices.
//!
//! L'identite complete reste donc portee, mais dans une table PAR EMPLACEMENT
//! et non par file : un emplacement n'est en file que dans une seule bande d'un
//! seul CPU a la fois, une seule case suffit donc pour toute la machine. Elle
//! est ecrite AVANT le bit et relue APRES son retrait ; le consommateur refuse
//! ce que le registre ne reconnait plus.
//!
//! # Le mot de resume, et pourquoi il ne peut pas mentir dangereusement
//!
//! `resume` dit quels mots du bitmap sont non vides, pour que le retrait soit
//! un `trailing_zeros` et non un balayage. Un bit de resume peut etre en retard
//! -- deux coeurs qui vident et remplissent le meme mot --, et un bit de resume
//! en retard PERDRAIT une tache prete, ce qui fige une machine.
//!
//! Deux protections, et la seconde suffit seule :
//!
//!   1. qui vide un mot efface son bit de resume PUIS RELIT le mot ; s'il n'est
//!      plus vide, il remet le bit. En ordre `SeqCst`, l'ordre total place la
//!      relecture apres toute pose de bit deja publiee ;
//!   2. `longueur` est l'autorite. Si elle est non nulle et que le resume ne
//!      donne rien, le retrait BALAYE les mots. Le balayage est borne par
//!      `MOTS` -- seize, quel que soit le nombre de taches --, et la
//!      correction ne depend donc jamais du protocole du resume.

use core::sync::atomic::{AtomicBool, AtomicI8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// Nombre d'emplacements du registre des taches couverts par les bitmaps.
///
/// Doit valoir exactement `kernel::task::MAX_TACHES` : le noyau le verifie a la
/// compilation (voir `cpu_local.rs`).
pub const EMPLACEMENTS: usize = 1024;

/// Mots de 64 bits necessaires pour couvrir tous les emplacements.
pub const MOTS: usize = EMPLACEMENTS / 64;

const _: () = assert!(EMPLACEMENTS % 64 == 0);
const _: () = assert!(MOTS <= 64, "le mot de resume ne couvre plus tous les mots");

/// Nombre de tours interactifs consecutifs avant qu'un tour soit rendu a la
/// bande normale.
///
/// C'est la SEULE chose qui separe une priorite d'une famine. Une tache
/// interactive qui ne se bloque jamais laisse malgre tout passer une tache
/// normale un tour sur `TOURS_INTERACTIFS_MAX + 1`.
pub const TOURS_INTERACTIFS_MAX: u32 = 8;

/// Retraits infructueux consecutifs tolerees avant d'abandonner le tour.
///
/// Perdre la course sur un bit signifie qu'un autre coeur a servi la tache :
/// il y a donc du progres global. Abandonner apres quelques tentatives ne perd
/// rien -- les bits restants sont toujours la -- et borne le temps passe dans
/// l'election.
const TENTATIVES_MAX: usize = 8;

/// BOUCHAUD_EQUITE_PONDEREE_V1 : partage proportionnel du processeur dans la bande
/// NORMALE (idee de CFS/EEVDF de Linux : temps virtuel `vruntime`, poids selon la
/// gentillesse). La tache de plus petit temps virtuel passe en premier ; chaque
/// tranche consommee avance son temps virtuel de `duree * 1024 / poids`. Une tache
/// de poids double avance deux fois moins vite, donc recoit deux fois plus de CPU.
pub mod equite {
    /// Poids de la gentillesse 0.
    pub const POIDS_NEUTRE: u32 = 1024;
    /// Gentillesse -20..=19 -> poids (rapport 1,25 par cran, table de Linux).
    pub const POIDS_NICE: [u32; 40] = [
        88761, 71755, 56483, 46273, 36291, 29154, 23254, 18705, 14949, 11916,
        9548, 7620, 6100, 4904, 3906, 3121, 2501, 1991, 1586, 1277,
        1024, 820, 655, 526, 423, 335, 272, 215, 172, 137,
        110, 87, 70, 56, 45, 36, 29, 23, 18, 15,
    ];
    /// Credit maximal accorde a une tache qui se reveille : elle repasse un peu devant,
    /// jamais assez pour affamer les autres.
    pub const CREDIT_SOMMEIL_NS: u64 = 3_000_000;
    /// Avance maximale conservee par une tache qui migre depuis une file au temps
    /// virtuel plus avance.
    pub const AVANCE_MAX_NS: u64 = 400_000_000;
    /// Elections de cette file survenues pendant l'absence d'une tache, a partir
    /// desquelles elle est un DORMEUR (elle a laisse d'autres courir pendant son
    /// sommeil). Une tache preemptee qui rentre aussitot en voit 2 (sa propre election et celle de
    /// la tache qui l'a remplacee) : le seuil doit les depasser, sinon tous les calculs
    /// passeraient pour des dormeurs.
    pub const ELECTIONS_DORMEUR_MIN: u64 = 4;
    /// Dormeurs servis d'affilee au plus, a poids egaux, avant de rendre un tour au
    /// tourniquet : l'avantage de reveil est borne en nombre comme en temps virtuel
    /// (`CREDIT_SOMMEIL_NS`), il ne peut ni affamer ni creer de dette.
    pub const DORMEURS_CONSECUTIFS_MAX: u32 = 4;

    #[inline]
    pub const fn poids(gentillesse: i8) -> u32 {
        let g = if gentillesse < -20 { -20 } else if gentillesse > 19 { 19 } else { gentillesse };
        POIDS_NICE[(g + 20) as usize]
    }

    /// Avance du temps virtuel pour `ns` nanosecondes de CPU a ce poids.
    #[inline]
    pub fn delta_vr(ns: u64, poids: u32) -> u64 {
        let v = (ns as u128 * POIDS_NEUTRE as u128) / poids.max(1) as u128;
        if v > u64::MAX as u128 { u64::MAX } else { v as u64 }
    }

    /// `a` est strictement plus ancien que `b` (comparaison circulaire).
    #[inline]
    pub fn plus_ancien(a: u64, b: u64) -> bool {
        (a.wrapping_sub(b) as i64) < 0
    }

    /// Rentree dans la MEME file : seul le credit de sommeil borne (un dormeur ne revient pas
    /// avec un retard infini) ; l'avance est conservee EXACTEMENT, sinon une tache de grand
    /// poids -- dont chaque tranche avance beaucoup le temps virtuel -- serait rapprochee et
    /// recevrait plus que sa part (mesure : parts 58/32/10 au lieu de 70/23/7 avec une borne de 60 ms).
    #[inline]
    pub fn place_meme_file(vr: u64, min: u64) -> u64 {
        let plancher = min.wrapping_sub(CREDIT_SOMMEIL_NS);
        if plus_ancien(vr, plancher) { plancher } else { vr }
    }

    /// Temps virtuel a l'entree dans une file de minimum `min` : jamais plus ancien que
    /// `min - credit`, jamais plus avance que `min + avance`.
    #[inline]
    pub fn place(vr: u64, min: u64) -> u64 {
        let plancher = min.wrapping_sub(CREDIT_SOMMEIL_NS);
        let plafond = min.wrapping_add(AVANCE_MAX_NS);
        if plus_ancien(vr, plancher) { plancher } else if plus_ancien(plafond, vr) { plafond } else { vr }
    }
}

/// Temps virtuel, gentillesse et proprietaire (identite) de chaque emplacement.
static VR: [AtomicU64; EMPLACEMENTS] = [const { AtomicU64::new(0) }; EMPLACEMENTS];
static GENTILLESSE: [AtomicI8; EMPLACEMENTS] = [const { AtomicI8::new(0) }; EMPLACEMENTS];
/// Gentillesse a donner a la prochaine incarnation de l'emplacement (heritage a la creation).
static HERITEE: [AtomicI8; EMPLACEMENTS] = [const { AtomicI8::new(0) }; EMPLACEMENTS];
/// File (adresse) ou l'emplacement a ete elu en dernier, et son retard sur le minimum de cette file.
static DERNIERE_FILE: [AtomicUsize; EMPLACEMENTS] = [const { AtomicUsize::new(0) }; EMPLACEMENTS];
static RETARD: [AtomicU64; EMPLACEMENTS] = [const { AtomicU64::new(0) }; EMPLACEMENTS];
/// Poids compte dans la file au moment de la mise en file (pour le retrancher exactement).
static POIDS_COMPTE: [AtomicU32; EMPLACEMENTS] = [const { AtomicU32::new(0) }; EMPLACEMENTS];
static PROPRIETAIRE: [AtomicU64; EMPLACEMENTS] = [const { AtomicU64::new(0) }; EMPLACEMENTS];
/// L'emplacement vient de se reveiller avec un credit de sommeil : il a droit a UN tour
/// prioritaire (a poids egaux). Efface a l'election.
static DORMEUR: [AtomicBool; EMPLACEMENTS] = [const { AtomicBool::new(false) }; EMPLACEMENTS];
/// Compteur d'elections de la file a l'election de l'emplacement : sa difference avec le compteur
/// a la rentree dit combien de taches ont couru pendant son absence.
static SORTIE_ELECTIONS: [AtomicU64; EMPLACEMENTS] = [const { AtomicU64::new(0) }; EMPLACEMENTS];

/// Facture `ns` de CPU a l'emplacement : avance son temps virtuel selon son poids.
#[inline]
pub fn facture(emplacement: usize, ns: u64) {
    if emplacement >= EMPLACEMENTS || ns == 0 {
        return;
    }
    let poids = equite::poids(GENTILLESSE[emplacement].load(Ordering::Relaxed));
    VR[emplacement].fetch_add(equite::delta_vr(ns, poids), Ordering::Relaxed);
}

/// Un nouveau fil herite de la gentillesse de son createur (fork, clone, spawn) : elle
/// s'applique des sa premiere mise en file.
pub fn pose_heritage(emplacement: usize, gentillesse: i8) {
    if emplacement < EMPLACEMENTS {
        HERITEE[emplacement].store(gentillesse.clamp(-20, 19), Ordering::Relaxed);
    }
}

/// Fixe la gentillesse (-20..=19) d'un emplacement.
pub fn pose_gentillesse(emplacement: usize, gentillesse: i8) {
    if emplacement < EMPLACEMENTS {
        GENTILLESSE[emplacement].store(gentillesse.clamp(-20, 19), Ordering::Relaxed);
    }
}

/// Efface l'etat d'equite d'un emplacement (bancs hote : les statiques sont communs).
pub fn oublie(emplacement: usize) {
    if emplacement < EMPLACEMENTS {
        VR[emplacement].store(0, Ordering::Relaxed);
        GENTILLESSE[emplacement].store(0, Ordering::Relaxed);
        PROPRIETAIRE[emplacement].store(0, Ordering::Relaxed);
        HERITEE[emplacement].store(0, Ordering::Relaxed);
        DERNIERE_FILE[emplacement].store(0, Ordering::Relaxed);
        DORMEUR[emplacement].store(false, Ordering::Relaxed);
    }
}

/// Poids actuel (gentillesse) d'un emplacement.
pub fn poids_de(emplacement: usize) -> u32 {
    equite::poids(gentillesse(emplacement))
}

pub fn gentillesse(emplacement: usize) -> i8 {
    if emplacement < EMPLACEMENTS { GENTILLESSE[emplacement].load(Ordering::Relaxed) } else { 0 }
}

pub fn temps_virtuel(emplacement: usize) -> u64 {
    if emplacement < EMPLACEMENTS { VR[emplacement].load(Ordering::Relaxed) } else { 0 }
}

/// Les deux bandes d'une file. L'ordre est la priorite.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bande {
    Interactive = 0,
    Normale = 1,
}

pub const NB_BANDES: usize = 2;

impl Bande {
    #[inline]
    pub const fn indice(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn depuis_indice(indice: usize) -> Self {
        match indice {
            0 => Self::Interactive,
            _ => Self::Normale,
        }
    }

    #[inline]
    pub const fn nom(self) -> &'static str {
        match self {
            Self::Interactive => "interactive",
            Self::Normale => "normale",
        }
    }
}

/// Une bande : un bitmap d'emplacements, son resume, sa longueur, son curseur.
pub struct BandeFile {
    mots: [AtomicU64; MOTS],
    /// Bit `i` : `mots[i]` est (peut-etre) non nul. Accelerateur, jamais
    /// autorite -- voir l'en-tete du module.
    resume: AtomicU64,
    longueur: AtomicUsize,
    /// EMPLACEMENT par lequel commencer la prochaine ELECTION, et par lequel
    /// commencer le prochain VOL. Deux curseurs, parce que les deux services
    /// partent de bouts opposes : un curseur commun ferait deplacer l'election
    /// par un vol venu d'un autre coeur.
    ///
    /// Le curseur AVANCE apres chaque service, jusqu'a l'emplacement qui suit
    /// celui qu'on vient de servir. Sans cela, une tache qui se remet prete
    /// aussitot servie retiendrait le service et affamerait tout ce qui la
    /// suit. Avec, une tache prete est servie en au plus autant d'elections
    /// qu'il y a de taches pretes dans sa bande.
    ///
    /// BOUCHAUD_TOURNIQUET_AU_BIT_V1 : le curseur designait un MOT, et dans un
    /// mot le service prenait toujours le plus petit bit. Moins de 64 taches
    /// -- toute la machine -- vivent dans le mot 0 : le tourniquet etait une
    /// priorite stricte par numero d'emplacement. Mesure (endurance SMP1) :
    /// quatre enfants forkes a 24,3 s servis un par un a la sortie de leur
    /// aine, 26,5 s d'attente prete pour le dernier.
    curseur_bas: AtomicUsize,
    curseur_haut: AtomicUsize,
}

impl BandeFile {
    pub const fn neuve() -> Self {
        Self {
            mots: [const { AtomicU64::new(0) }; MOTS],
            resume: AtomicU64::new(0),
            longueur: AtomicUsize::new(0),
            curseur_bas: AtomicUsize::new(0),
            curseur_haut: AtomicUsize::new(0),
        }
    }

    #[inline]
    pub fn longueur(&self) -> usize {
        self.longueur.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn est_vide(&self) -> bool {
        self.longueur() == 0
    }

    #[inline]
    pub fn contient(&self, emplacement: usize) -> bool {
        if emplacement >= EMPLACEMENTS {
            return false;
        }
        let (mot, bit) = position(emplacement);
        self.mots[mot].load(Ordering::Acquire) & bit != 0
    }

    /// Pose le bit. Rend `true` si l'entree est NOUVELLE.
    ///
    /// `false` n'est pas un echec : c'est un doublon, et la deduplication est
    /// precisement ce que ce chemin doit garantir sans parcourir la file.
    #[inline]
    pub fn insere(&self, emplacement: usize) -> bool {
        if emplacement >= EMPLACEMENTS {
            return false;
        }
        let (mot, bit) = position(emplacement);
        let avant = self.mots[mot].fetch_or(bit, Ordering::SeqCst);
        // Toujours poser le bit de resume, doublon ou non : un resume en trop
        // ne coute qu'un mot relu, un resume manquant perd une tache.
        self.resume.fetch_or(1u64 << mot, Ordering::SeqCst);
        if avant & bit != 0 {
            return false;
        }
        self.longueur.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Retire un emplacement precis. Rend `true` si c'est nous qui l'avons
    /// retire.
    #[inline]
    pub fn retire(&self, emplacement: usize) -> bool {
        if emplacement >= EMPLACEMENTS {
            return false;
        }
        let (mot, bit) = position(emplacement);
        let avant = self.mots[mot].fetch_and(!bit, Ordering::SeqCst);
        if avant & bit == 0 {
            return false;
        }
        self.longueur.fetch_sub(1, Ordering::Relaxed);
        self.rafraichit_resume(mot);
        true
    }

    /// Sert le plus petit emplacement a partir du curseur (tourniquet).
    pub fn retire_bas(&self) -> Option<usize> {
        self.sert(false)
    }

    /// Elit dans la bande normale. `None` seulement si la bande est vide ou apres
    /// `TENTATIVES_MAX` courses perdues.
    ///
    /// * Poids DIFFERENTS en attente : le plus petit temps virtuel gagne (partage
    ///   proportionnel exact des gentillesses).
    /// * Poids EGAUX : le tourniquet EST le partage proportionnel, et le tri strict par
    ///   temps virtuel n'y ajoutait que les ecarts de facturation -- un tic en retard
    ///   facture en entier a une tache la faisait ensuite attendre N tranches. Mesure
    ///   (endurance SMP1, TCG, 16 calculs) : attente maximale ~110 ms au tourniquet,
    ///   340-830 ms au tri strict. Seul avantage conserve : un DORMEUR (reveille avec
    ///   un credit de sommeil, `DORMEUR`) passe d'abord, `DORMEURS_CONSECUTIFS_MAX`
    ///   tours de suite au plus (`dormeur_autorise`), et sans aucune dette : son
    ///   temps virtuel n'est pas touche, le credit est deja borne a `CREDIT_SOMMEIL_NS`.
    pub fn retire_min_vr(&self, dormeur_autorise: bool) -> Option<usize> {
        for _ in 0..TENTATIVES_MAX {
            if self.est_vide() {
                return None;
            }
            let curseur = self.curseur_bas.load(Ordering::Relaxed) % EMPLACEMENTS;
            let distance = |e: usize| (e + EMPLACEMENTS - curseur) % EMPLACEMENTS;
            // Balayage integral : MOTS lectures, independant du resume.
            let mut strict: Option<(usize, u64)> = None;
            let mut tourniquet: Option<usize> = None;
            let mut dormeur: Option<(usize, u64)> = None;
            let mut poids_commun: Option<u32> = None;
            let mut poids_egaux = true;
            for mot in 0..MOTS {
                let mut v = self.mots[mot].load(Ordering::Acquire);
                while v != 0 {
                    let emplacement = mot * 64 + v.trailing_zeros() as usize;
                    v &= v - 1;
                    let vr = VR[emplacement].load(Ordering::Relaxed);
                    let poids = equite::poids(GENTILLESSE[emplacement].load(Ordering::Relaxed));
                    match poids_commun {
                        None => poids_commun = Some(poids),
                        Some(p) if p != poids => poids_egaux = false,
                        _ => {}
                    }
                    // Le plus petit temps virtuel gagne ; a egalite, le tourniquet :
                    // le premier emplacement apres le dernier servi.
                    match strict {
                        Some((e, m)) if equite::plus_ancien(m, vr) || (m == vr && distance(e) <= distance(emplacement)) => {}
                        _ => strict = Some((emplacement, vr)),
                    }
                    match tourniquet {
                        Some(e) if distance(e) <= distance(emplacement) => {}
                        _ => tourniquet = Some(emplacement),
                    }
                    if DORMEUR[emplacement].load(Ordering::Relaxed) {
                        match dormeur {
                            Some((e, m)) if equite::plus_ancien(m, vr) || (m == vr && distance(e) <= distance(emplacement)) => {}
                            _ => dormeur = Some((emplacement, vr)),
                        }
                    }
                }
            }
            let mut tour_de_dormeur = false;
            let choisi = if !poids_egaux {
                strict.map(|(e, _)| e)
            } else if dormeur_autorise && dormeur.is_some() {
                tour_de_dormeur = true;
                dormeur.map(|(e, _)| e)
            } else {
                tourniquet
            };
            let Some(emplacement) = choisi else {
                core::hint::spin_loop();
                continue;
            };
            if self.retire(emplacement) {
                // Le tour d'un dormeur NE DEPLACE PAS le curseur du tourniquet : un dormeur periodique
                // le ramenerait sans cesse juste apres son emplacement, et les calculs situes plus
                // haut n'y arriveraient jamais (famine mesuree : 1 a 6 s).
                if !tour_de_dormeur {
                    self.curseur_bas.store((emplacement + 1) % EMPLACEMENTS, Ordering::Relaxed);
                }
                return Some(emplacement);
            }
        }
        None
    }

    /// Sert le plus grand emplacement (bout oppose).
    ///
    /// Le vol prend par ce bout : deux coeurs qui piochent aux deux extremites
    /// de la meme bande se disputent le meme bit seulement quand il n'en reste
    /// qu'un.
    pub fn retire_haut(&self) -> Option<usize> {
        self.sert(true)
    }

    fn sert(&self, par_le_haut: bool) -> Option<usize> {
        for _ in 0..TENTATIVES_MAX {
            if self.est_vide() {
                return None;
            }
            let Some(emplacement) = self.candidat(par_le_haut) else {
                // `longueur` non nulle et aucun bit trouve : soit un retrait
                // concurrent vient d'aboutir, soit le resume ET le balayage
                // ont croise une pose en cours. Reessayer, sans conclure.
                core::hint::spin_loop();
                continue;
            };
            if self.retire(emplacement) {
                return Some(emplacement);
            }
            // Un autre coeur a servi cette tache. Il y a eu du progres global ;
            // on recommence sur ce qui reste.
        }
        None
    }

    /// Un emplacement pose, s'il y en a un. Resume d'abord, balayage ensuite.
    ///
    /// Le parcours est CIRCULAIRE a partir du curseur, au bit pres : la fin du
    /// mot de depart (bits a partir du curseur), les mots suivants, puis le
    /// debut du mot de depart. `MOTS + 1` lectures au plus, quel que soit le
    /// nombre de taches.
    fn candidat(&self, par_le_haut: bool) -> Option<usize> {
        let curseur = if par_le_haut { &self.curseur_haut } else { &self.curseur_bas };
        let depart = curseur.load(Ordering::Relaxed) % EMPLACEMENTS;
        let (mot_depart, bit_depart) = (depart / 64, depart % 64);
        let resume = self.resume.load(Ordering::SeqCst);

        // Premier passage guide par le resume ; second passage integral, qui
        // rend la correction independante du resume.
        for guide in [true, false] {
            if guide && resume == 0 {
                continue;
            }
            for pas in 0..=MOTS {
                let mot = mot_visite(mot_depart, pas, par_le_haut);
                if guide && resume & (1u64 << mot) == 0 {
                    continue;
                }
                let mut valeur = self.mots[mot].load(Ordering::Acquire);
                let devant = bits_devant(bit_depart, par_le_haut);
                if pas == 0 {
                    valeur &= devant;
                } else if pas == MOTS {
                    valeur &= !devant;
                }
                if valeur == 0 {
                    continue;
                }
                if !guide {
                    // Le resume avait tort : le corriger ici evite que le
                    // balayage devienne le chemin normal.
                    self.resume.fetch_or(1u64 << mot, Ordering::SeqCst);
                }
                let emplacement = mot * 64 + bit_choisi(valeur, par_le_haut);
                curseur.store(emplacement_suivant(emplacement, par_le_haut), Ordering::Relaxed);
                return Some(emplacement);
            }
        }
        None
    }

    /// Efface le bit de resume d'un mot devenu vide, PUIS relit le mot.
    #[inline]
    fn rafraichit_resume(&self, mot: usize) {
        if self.mots[mot].load(Ordering::SeqCst) != 0 {
            return;
        }
        self.resume.fetch_and(!(1u64 << mot), Ordering::SeqCst);
        // Une pose concurrente publiee AVANT cet effacement doit survivre : en
        // ordre total `SeqCst`, si elle a eu lieu, cette relecture la voit.
        if self.mots[mot].load(Ordering::SeqCst) != 0 {
            self.resume.fetch_or(1u64 << mot, Ordering::SeqCst);
        }
    }
}

/// Le mot visite au `pas`-ieme cran du balayage, dans le sens demande.
#[inline]
const fn mot_visite(depart: usize, pas: usize, par_le_haut: bool) -> usize {
    if par_le_haut {
        (depart + MOTS - pas % MOTS) % MOTS
    } else {
        (depart + pas) % MOTS
    }
}

/// Ou reprendre au prochain service : l'emplacement D'APRES celui qu'on vient
/// de servir. C'est ce qui empeche une tache qui revient sans cesse de retenir
/// le service -- y compris a l'interieur de son mot.
#[inline]
const fn emplacement_suivant(emplacement: usize, par_le_haut: bool) -> usize {
    if par_le_haut {
        (emplacement + EMPLACEMENTS - 1) % EMPLACEMENTS
    } else {
        (emplacement + 1) % EMPLACEMENTS
    }
}

/// Les bits du mot de depart qui sont DEVANT le curseur, curseur compris :
/// a partir de lui vers le haut pour l'election, jusqu'a lui vers le bas pour
/// le vol. Le complement est ce qu'on revisite en fin de tour.
#[inline]
const fn bits_devant(bit: usize, par_le_haut: bool) -> u64 {
    if par_le_haut {
        if bit == 63 { u64::MAX } else { (1u64 << (bit + 1)) - 1 }
    } else {
        u64::MAX << bit
    }
}

#[inline]
const fn position(emplacement: usize) -> (usize, u64) {
    (emplacement / 64, 1u64 << (emplacement % 64))
}

#[inline]
const fn bit_choisi(valeur: u64, par_le_haut: bool) -> usize {
    if par_le_haut {
        63 - valeur.leading_zeros() as usize
    } else {
        valeur.trailing_zeros() as usize
    }
}

/// L'identite (emplacement + generation) associee a chaque emplacement en file.
///
/// Une case par emplacement pour toute la machine : un emplacement n'est en
/// file que dans une seule bande d'un seul CPU a la fois.
pub struct TableIdentites {
    mots: [AtomicU64; EMPLACEMENTS],
}

impl TableIdentites {
    pub const fn neuve() -> Self {
        Self { mots: [const { AtomicU64::new(0) }; EMPLACEMENTS] }
    }

    /// Publie l'identite AVANT que le bit ne soit pose.
    ///
    /// Ecrite meme quand le bit est deja pose : un emplacement recycle pendant
    /// qu'il etait en file porterait sinon l'identite de son occupant
    /// precedent, et la nouvelle tache ne serait jamais servie.
    #[inline]
    pub fn publie(&self, emplacement: usize, identite: u64) {
        if emplacement < EMPLACEMENTS {
            self.mots[emplacement].store(identite, Ordering::Release);
        }
    }

    #[inline]
    pub fn lit(&self, emplacement: usize) -> u64 {
        if emplacement < EMPLACEMENTS {
            self.mots[emplacement].load(Ordering::Acquire)
        } else {
            0
        }
    }
}

/// La file d'execution d'un CPU.
pub struct FileCpu {
    bandes: [BandeFile; NB_BANDES],
    /// Tours interactifs consecutifs deja servis.
    tours_interactifs: AtomicU32,
    enfilees: AtomicU64,
    doublons: AtomicU64,
    defilees: AtomicU64,
    volees: AtomicU64,
    /// Tours rendus a la bande normale par la borne anti-famine.
    anti_famine: AtomicU64,
    /// Dormeurs servis d'affilee dans la bande normale (poids egaux).
    tours_dormeur: AtomicU32,
    /// Plus petit temps virtuel servi dans la bande normale (monotone).
    min_vr: AtomicU64,
    /// Somme des poids des taches EN ATTENTE sur cette file (placement des reveils par charge ponderee).
    poids_file: AtomicU32,
}

impl FileCpu {
    pub const fn neuve() -> Self {
        Self {
            bandes: [const { BandeFile::neuve() }; NB_BANDES],
            tours_interactifs: AtomicU32::new(0),
            enfilees: AtomicU64::new(0),
            doublons: AtomicU64::new(0),
            defilees: AtomicU64::new(0),
            volees: AtomicU64::new(0),
            anti_famine: AtomicU64::new(0),
            tours_dormeur: AtomicU32::new(0),
            min_vr: AtomicU64::new(0),
            poids_file: AtomicU32::new(0),
        }
    }

    #[inline]
    pub fn bande(&self, bande: Bande) -> &BandeFile {
        &self.bandes[bande.indice()]
    }

    /// Met un emplacement en file dans une bande. `true` si l'entree est neuve.
    ///
    /// Un emplacement deja present dans l'AUTRE bande y est d'abord retire :
    /// une tache dont la priorite change ne doit pas exister en double.
    pub fn enfile(&self, emplacement: usize, bande: Bande) -> bool {
        let autre = Bande::depuis_indice(1 - bande.indice());
        if self.bandes[autre.indice()].contient(emplacement) {
            if self.bandes[autre.indice()].retire(emplacement) {
                self.moins_poids(emplacement);
            }
        }
        if bande == Bande::Normale && emplacement < EMPLACEMENTS {
            self.place_temps_virtuel(emplacement);
        }
        let neuve = self.bandes[bande.indice()].insere(emplacement);
        if neuve {
            self.plus_poids(emplacement);
            self.enfilees.fetch_add(1, Ordering::Relaxed);
        } else {
            self.doublons.fetch_add(1, Ordering::Relaxed);
        }
        neuve
    }

    /// Place le temps virtuel d'une tache qui entre dans la bande normale : nouvelle
    /// incarnation -> au minimum de la file, gentillesse neutre ; sinon borne autour du minimum.
    fn place_temps_virtuel(&self, emplacement: usize) {
        let min = self.min_vr.load(Ordering::Relaxed);
        let identite = IDENTITES.lit(emplacement);
        if PROPRIETAIRE[emplacement].swap(identite, Ordering::Relaxed) != identite {
            GENTILLESSE[emplacement].store(HERITEE[emplacement].swap(0, Ordering::Relaxed), Ordering::Relaxed);
            VR[emplacement].store(min, Ordering::Relaxed);
        } else {
            let vr = VR[emplacement].load(Ordering::Relaxed);
            let moi = self as *const Self as usize;
            if DERNIERE_FILE[emplacement].load(Ordering::Relaxed) == moi {
                // Dormeur : d'autres ont ete elus sur cette file pendant son absence. Il a droit a un
                // tour prioritaire (a poids egaux) ; son temps virtuel reste borne par
                // `place_meme_file` (jamais plus ancien que `min - CREDIT_SOMMEIL_NS`).
                let absence = self.defilees.load(Ordering::Relaxed).wrapping_sub(SORTIE_ELECTIONS[emplacement].load(Ordering::Relaxed));
                DORMEUR[emplacement].store(absence >= equite::ELECTIONS_DORMEUR_MIN, Ordering::Relaxed);
                VR[emplacement].store(equite::place_meme_file(vr, min), Ordering::Relaxed);
            } else {
                // Migration (vol, secours, premiere file) : on garde le retard sur le minimum de la
                // file d'origine, applique au minimum de celle-ci (bornes des deux cotes).
                let retard = RETARD[emplacement].load(Ordering::Relaxed);
                let rel = min.wrapping_add(retard);
                VR[emplacement].store(equite::place(rel, min), Ordering::Relaxed);
            }
        }
    }

    /// BOUCHAUD_EQUITE_PONDEREE_V1 : la tache NORMALE qui tourne (`emplacement`, absente de la file)
    /// a-t-elle encore droit au processeur ? Oui si aucune tache interactive n'attend et qu'aucune
    /// tache normale en attente n'a un temps virtuel STRICTEMENT plus ancien que le sien. Sans ce
    /// test, la courante etait toujours evincee au tic par le minimum de la file : un tourniquet
    /// deguise, qui ecrasait les parts (mesure : 58/32/10 % au lieu de 70/23/7 %).
    pub fn courante_a_la_main(&self, emplacement: usize) -> bool {
        if emplacement >= EMPLACEMENTS || !self.bandes[0].est_vide() {
            return false;
        }
        let vr = VR[emplacement].load(Ordering::Relaxed);
        let poids = equite::poids(GENTILLESSE[emplacement].load(Ordering::Relaxed));
        let mut poids_egaux = true;
        for mot in 0..MOTS {
            let mut v = self.bandes[1].mots[mot].load(Ordering::Acquire);
            while v != 0 {
                let e = mot * 64 + v.trailing_zeros() as usize;
                v &= v - 1;
                if equite::plus_ancien(VR[e].load(Ordering::Relaxed), vr) {
                    return false;
                }
                if equite::poids(GENTILLESSE[e].load(Ordering::Relaxed)) != poids {
                    poids_egaux = false;
                }
            }
        }
        // A poids egaux, la retenue ne sert a aucune part proportionnelle : le tourniquet
        // (`retire_min_vr`) la rend, et la tranche finie la courante passe son tour. Sans cela une
        // courante en retard de temps virtuel gardait le coeur jusqu'a `GARDE_PARTAGE_MAX_TICS`
        // tics, plafond de ~200 ms visible sur l'attente maximale des taches pretes.
        !poids_egaux
    }

    fn plus_poids(&self, emplacement: usize) {
        let w = equite::poids(GENTILLESSE[emplacement].load(Ordering::Relaxed));
        let ancien = POIDS_COMPTE[emplacement].swap(w, Ordering::Relaxed);
        if ancien != 0 {
            let _ = self.poids_file.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| Some(v.saturating_sub(ancien)));
        }
        self.poids_file.fetch_add(w, Ordering::Relaxed);
    }

    fn moins_poids(&self, emplacement: usize) {
        let w = POIDS_COMPTE[emplacement].swap(0, Ordering::Relaxed);
        let _ = self.poids_file.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| Some(v.saturating_sub(w)));
    }

    /// Poids total des taches en attente : la charge de cette file, a poids egal par tache = longueur * 1024.
    pub fn poids_en_attente(&self) -> u32 {
        self.poids_file.load(Ordering::Relaxed)
    }

    /// Plus petit temps virtuel servi sur cette file.
    pub fn minimum_virtuel(&self) -> u64 {
        self.min_vr.load(Ordering::Relaxed)
    }

    /// Elit un emplacement : interactive d'abord, normale garantie.
    pub fn defile(&self) -> Option<usize> {
        let tours = self.tours_interactifs.load(Ordering::Relaxed);
        let normale_dabord =
            tours >= TOURS_INTERACTIFS_MAX && !self.bandes[1].est_vide();

        let ordre = if normale_dabord { [1usize, 0] } else { [0usize, 1] };
        for indice in ordre {
            let choisi = if indice == 1 {
                self.bandes[1]
                    .retire_min_vr(self.tours_dormeur.load(Ordering::Relaxed) < equite::DORMEURS_CONSECUTIFS_MAX)
                    .or_else(|| self.bandes[1].retire_bas())
            } else {
                self.bandes[0].retire_bas()
            };
            let Some(emplacement) = choisi else {
                continue;
            };
            if indice == 1 {
                if DORMEUR[emplacement].swap(false, Ordering::Relaxed) {
                    self.tours_dormeur.fetch_add(1, Ordering::Relaxed);
                } else {
                    self.tours_dormeur.store(0, Ordering::Relaxed);
                }
                SORTIE_ELECTIONS[emplacement].store(self.defilees.load(Ordering::Relaxed), Ordering::Relaxed);
                let vr = VR[emplacement].load(Ordering::Relaxed);
                if equite::plus_ancien(self.min_vr.load(Ordering::Relaxed), vr) {
                    self.min_vr.store(vr, Ordering::Relaxed);
                }
                DERNIERE_FILE[emplacement].store(self as *const Self as usize, Ordering::Relaxed);
                RETARD[emplacement].store(vr.wrapping_sub(self.min_vr.load(Ordering::Relaxed)), Ordering::Relaxed);
            }
            if indice == 0 {
                self.tours_interactifs.fetch_add(1, Ordering::Relaxed);
            } else {
                if normale_dabord {
                    self.anti_famine.fetch_add(1, Ordering::Relaxed);
                }
                self.tours_interactifs.store(0, Ordering::Relaxed);
            }
            self.moins_poids(emplacement);
            self.defilees.fetch_add(1, Ordering::Relaxed);
            return Some(emplacement);
        }
        None
    }

    /// Prend du travail a voler : la bande NORMALE d'abord.
    ///
    /// Voler une tache interactive lui coute la migration -- cache froid, et
    /// une residence qui recommence -- au moment precis ou elle doit repondre.
    /// Le travail de fond est ce qui se deplace le mieux.
    pub fn vole(&self) -> Option<usize> {
        for indice in [1usize, 0] {
            if let Some(emplacement) = self.bandes[indice].retire_haut() {
                self.moins_poids(emplacement);
                self.volees.fetch_add(1, Ordering::Relaxed);
                return Some(emplacement);
            }
        }
        None
    }

    /// Retire un emplacement de la file, quelle que soit sa bande.
    pub fn retire(&self, emplacement: usize) -> bool {
        let ok = self.bandes[0].retire(emplacement) || self.bandes[1].retire(emplacement);
        if ok {
            self.moins_poids(emplacement);
        }
        ok
    }

    #[inline]
    pub fn contient(&self, emplacement: usize) -> bool {
        self.bandes[0].contient(emplacement) || self.bandes[1].contient(emplacement)
    }

    /// Longueur totale. Deux lectures atomiques, AUCUN verrou.
    #[inline]
    pub fn longueur(&self) -> usize {
        self.bandes[0].longueur() + self.bandes[1].longueur()
    }

    /// Ce qu'un voleur peut esperer prendre sans nuire a l'interactivite.
    #[inline]
    pub fn pression_volable(&self) -> usize {
        self.bandes[1].longueur()
    }

    /// Les deux bandes, separement : interactives en attente, normales en
    /// attente. La tache que le coeur EXECUTE n'y figure pas -- elle a quitte
    /// la file au moment d'etre elue.
    ///
    /// La REGLE qui decide quoi en faire vit dans `scheduler::reveil`, et non
    /// ici : ce module ne fait pas de politique, il compte. C'est aussi ce qui
    /// le garde compilable seul, sans le reste du noyau, pour ses tests hote.
    #[inline]
    pub fn attente(&self) -> (usize, usize) {
        (self.bandes[0].longueur(), self.bandes[1].longueur())
    }


    #[inline]
    pub fn est_vide(&self) -> bool {
        self.longueur() == 0
    }

    pub fn compteurs(&self) -> CompteursFile {
        CompteursFile {
            interactives: self.bandes[0].longueur() as u64,
            normales: self.bandes[1].longueur() as u64,
            enfilees: self.enfilees.load(Ordering::Relaxed),
            doublons: self.doublons.load(Ordering::Relaxed),
            defilees: self.defilees.load(Ordering::Relaxed),
            volees: self.volees.load(Ordering::Relaxed),
            anti_famine: self.anti_famine.load(Ordering::Relaxed),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompteursFile {
    pub interactives: u64,
    pub normales: u64,
    pub enfilees: u64,
    pub doublons: u64,
    pub defilees: u64,
    pub volees: u64,
    pub anti_famine: u64,
}

/// L'unique table d'identites de la machine.
static IDENTITES: TableIdentites = TableIdentites::neuve();

/// L'identite publiee pour cet emplacement, ou zero.
#[inline]
pub fn identite_en_file(emplacement: usize) -> u64 {
    IDENTITES.lit(emplacement)
}

/// Publie l'identite d'un emplacement avant sa mise en file.
#[inline]
pub fn publie_identite(emplacement: usize, identite: u64) {
    IDENTITES.publie(emplacement, identite);
}
