//! La POLITIQUE de reveil : ou poser une tache prete, et faut-il interrompre.
//!
//! # Le defaut que ce module ferme, et sa mesure
//!
//! Releve physique TRIGKEY, seize coeurs, Ladybird en charge :
//!
//! ```text
//! hid_poll_gap_max_ms     = 6783
//! hid_wake_to_run_max_us  = 6782927   <-- 99,99 % de l'ecart
//! hid_run_to_lock_max_us  = 2
//! hid_poll_body_max_us    = 162
//! ```
//!
//! Le fil `usb-hid` est une tache NOYAU de classe `Interactive`. Une fois
//! elue, elle prend son verrou en deux microsecondes et fait son travail en
//! cent soixante-deux. Elle a simplement attendu 6,78 s d'etre elue, pendant
//! que les quantums progressaient sur les seize coeurs.
//!
//! La lecture du chemin de reveil donne la cause exacte, et elle n'est pas
//! une lenteur : c'est un ENSEMBLE DE TROIS EXCLUSIONS qui se referment
//! toutes sur le meme predicat -- « la tache courante est-elle une tache
//! noyau ? » -- plus deux absences de secours.
//!
//!   1. `publish_ready` n'envoie l'IPI de replanification QUE si le coeur
//!      cible dort. Un coeur qui travaille ne recoit qu'un `need_resched`
//!      differe ;
//!   2. `reschedule_interrupt_handler` -- quand l'IPI arrive tout de meme --
//!      ne fait RIEN si la tache interrompue est une tache noyau : ni
//!      commutation, ni meme demande differee ;
//!   3. `running_user_cpu_mask` exclut du balayage de quantum les coeurs qui
//!      executent une tache noyau : ils ne recoivent jamais l'IPI periodique ;
//!   4. `preempt::safe_point` refuse de commuter si la tache courante est une
//!      tache noyau -- et aucun fil noyau n'appelle de toute facon de point
//!      sur : les huit sites existants sont tous sur le chemin des appels
//!      systeme ;
//!   5. `pression_volable` ne compte que la bande NORMALE. Une tache
//!      interactive seule en attente derriere un occupant ne rend donc jamais
//!      son coeur « volable » : aucun coeur au repos ne vient la chercher.
//!
//! Une tache interactive publiee sur un coeur qui execute un fil noyau
//! n'avait donc, litteralement, AUCUN chemin vers le processeur, hormis que
//! l'occupant veuille bien appeler `schedule()` de lui-meme. 6,78 s est le
//! temps qu'il a mis.
//!
//! # Ce que ce module decide, et ce qu'il ne decide pas
//!
//! Il ne connait ni les taches, ni les coeurs, ni l'horloge : on lui donne un
//! etat, il rend un placement et une decision. C'est ce qui permet a un test
//! hote de contredire la politique en une milliseconde, sans demarrer le
//! systeme -- et c'est ainsi que les six cas de la campagne ci-contre sont
//! verifies.
//!
//! Il ne connait AUCUN NOM DE TACHE non plus. Le privilege se demande par une
//! propriete declaree -- `latency_sensitive` --, pas par une comparaison de
//! chaine : l'audio, le compositeur et l'entree la demanderont de la meme
//! facon.

/// Temps minimal qu'un occupant SENSIBLE garde le processeur avant qu'un pair
/// sensible puisse le couper.
///
/// C'est la seule chose qui separe « faible latence » de « ping-pong ». Deux
/// fils sensibles qui se reveillent en meme temps se prendraient sinon le
/// coeur a chaque publication, et passeraient leur budget en commutations.
///
/// Un occupant NON sensible n'est pas protege par cette borne a la
/// publication : il l'est quand la demande est servie, si c'est une tache
/// utilisateur et que seules des normales attendent (`activation_garde`,
/// P13_ACTIVATION_MINIMALE_V1). Lui faire ceder « une milliseconde » a un fil
/// noyau normal coute en fait ce que dure le segment de ce fil -- au moins
/// `SEGMENT_MIN_NS` du point cooperatif.
pub const RESIDENCE_MINIMALE_NS: u64 = 1_000_000;

/// Budget d'activation d'une tache sensible a la latence.
///
/// FAIBLE BUDGET, FORTE EXIGENCE DE REVEIL -- et non priorite haute
/// permanente. Une tache qui consomme plus que cela dans une activation n'est
/// plus un fil d'entree periodique : c'est du calcul, et du calcul ne coupe
/// personne. Elle perd son privilege jusqu'a ce qu'une activation revienne
/// sous la borne.
///
/// Quatre millisecondes, soit un quantum. Le releve physique donne 162 us
/// pour une scrutation HID : deux ordres de grandeur de marge, et une tache
/// qui derive se desarme toute seule.
pub const BUDGET_ACTIVATION_NS: u64 = 4_000_000;

/// Classe d'ordonnancement, vue par la politique de reveil.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Classe {
    Interactive,
    Normale,
}

impl Default for Classe {
    fn default() -> Self {
        Self::Normale
    }
}

impl Classe {
    /// Plus le rang est bas, plus la classe passe tot.
    #[inline]
    pub const fn rang(self) -> u8 {
        match self {
            Self::Interactive => 0,
            Self::Normale => 1,
        }
    }
}

/// L'etat d'un coeur, tel que l'appelant le lit dans des atomiques.
#[derive(Clone, Copy, Debug, Default)]
pub struct Coeur {
    /// Ce coeur participe-t-il a l'ordonnancement ?
    pub en_ligne: bool,
    /// L'affinite de la tache reveillee l'autorise-t-elle ici ?
    pub autorise: bool,
    /// Ce coeur dort-il ? Lu APRES la mise en file et APRES la barriere.
    pub inactif: bool,
    /// L'occupant est-il lui-meme sensible a la latence ?
    pub occupant_sensible: bool,
    /// La classe de l'occupant.
    pub occupant_classe: Classe,
    /// Une tâche utilisateur est installée (pas une continuation ni un fil noyau).
    /// L'IPI ordinaire ne préempte que son ring 3 ou son prochain point sûr.
    pub occupant_utilisateur: bool,
    /// Depuis combien de temps l'occupant tient-il le coeur ?
    pub residence_ns: u64,
    /// Taches interactives EN ATTENTE dans la file de ce coeur.
    pub attente_interactive: usize,
    /// Taches normales EN ATTENTE dans la file de ce coeur.
    pub attente_normale: usize,
    /// BOUCHAUD_PLACEMENT_HORS_ORDONNANCEUR_V1 : le coeur execute du code
    /// HORS de toute tache (contexte de demarrage, shell de l'autorun) et ne
    /// dort pas. Rien n'y sera elu avant son retour a l'ordonnanceur, et
    /// aucune preemption ne l'y ramene. Run PR 39740393249 (mm-ng6 SMP4) :
    /// `usb-hid`, sensible, pose sur le coeur zero dans cet etat -- classe
    /// « tache de fond, peu couteux » -- y a attendu 126 ms
    /// (`[SCHED-NG-ATTENTE-VIVE] cpu=0 cur_tid=0 idle=0`).
    pub hors_ordonnanceur: bool,
    /// P13_REVEIL_COEUR_MUET_V1 : l'occupant installe est un FIL NOYAU. Une
    /// demande differee ne le fait ceder qu'a son prochain point cooperatif
    /// -- jamais s'il masque les interruptions, si son processeur virtuel est
    /// retire par l'hote, ou s'il n'en atteint pas.
    pub occupant_noyau: bool,
    /// L'autre fil du meme coeur physique travaille : deux calculs y vont
    /// chacun aux deux tiers de leur vitesse.
    pub jumeau_occupe: bool,
}

/// La tache qu'on reveille.
#[derive(Clone, Copy, Debug)]
pub struct Reveille {
    pub classe: Classe,
    /// La PROPRIETE declaree, pas un nom : `latency_sensitive`.
    pub sensible: bool,
    /// Temps processeur consomme pendant l'activation precedente.
    pub consomme_ns: u64,
}

impl Reveille {
    /// Le privilege de reveil est-il actif pour cette activation ?
    ///
    /// TROIS conditions, et aucune n'est superflue :
    ///
    ///   * la PROPRIETE est declaree -- `latency_sensitive`, pas un nom ;
    ///   * la classe est `Interactive` -- une tache de fond declaree sensible
    ///     est une erreur de configuration, et une erreur de configuration ne
    ///     doit pas pouvoir couper le systeme ;
    ///   * l'activation precedente est restee SOUS SON BUDGET. Sans cela le
    ///     privilege serait une priorite permanente, exactement ce qu'il ne
    ///     doit pas etre.
    #[inline]
    pub fn privilegiee(&self) -> bool {
        self.sensible
            && self.classe.rang() == Classe::Interactive.rang()
            && self.consomme_ns < BUDGET_ACTIVATION_NS
    }
}

/// Ce que l'appelant doit faire APRES la mise en file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    /// Le coeur dort : demande + IPI. Il se reveille et elit.
    ReveilImmediat,
    /// Le coeur travaille et doit ceder MAINTENANT : demande ciblee + IPI.
    /// C'est la seule decision qui autorise la preemption d'un fil noyau.
    PreemptionCiblee,
    /// Le coeur travaille : demande seule, servie a son prochain point sur ou
    /// a son prochain quantum.
    DemandeDifferee,
    /// Rien de plus : le coeur n'est pas adressable.
    MiseEnFile,
    /// Demande ORDINAIRE + IPI pour une interactive derrière du calcul
    /// utilisateur, ou sous la variante expérimentale. Jamais `demande_ciblee` : le
    /// gestionnaire ne coupe que le ring 3, aucun fil noyau n'est preempte.
    DemandeAvecIpi,
}

/// Un balayage suivi d'election sert deja sa propre publication. Ce drapeau
/// ne designe ni une IRQ quelconque, ni toute transition de l'ordonnanceur.
pub fn election_locale_en_cours(cible: usize, courant: usize, publication_dans_balayage: bool) -> bool {
    cible == courant && publication_dans_balayage
}

/// Occupation, jumeau occupe, attente, affinite, indice.
type Cout = (u8, bool, usize, u8, usize);

/// Le cout d'un coeur pour une tache sensible. Plus bas vaut mieux.
///
/// L'ordre est lexicographique et TOTAL : un coeur au repos bat tout coeur
/// occupe ; a occupation egale, celui qui fait le moins attendre ; a attente
/// egale, le coeur precedent -- la residence de cache est gratuite ; et enfin
/// l'indice, pour que la decision soit deterministe et donc testable.
fn cout(coeur: &Coeur, indice: usize, precedent: usize) -> Cout {
    // Quatre rangs d'occupation, du moins couteux a deplacer au plus couteux :
    // un coeur au repos ne coute rien ; une tache de fond coute peu ; une
    // interactive coute une reponse ; un pair sensible coute SA latence, et
    // c'est celle-la qu'on protege en dernier.
    let rang = if coeur.hors_ordonnanceur {
        // Le pire : on ne sait pas quand il reviendra elire.
        4
    } else if coeur.inactif {
        0
    } else if coeur.occupant_sensible {
        3
    } else {
        1 + (1 - coeur.occupant_classe.rang())
    };
    // Une interactive en attente pese plus qu'une normale : c'est elle qui
    // passera devant nous.
    let attente = coeur
        .attente_interactive
        .saturating_mul(4)
        .saturating_add(coeur.attente_normale);
    let affinite = if indice == precedent { 0 } else { 1 };
    (rang, coeur.jumeau_occupe, attente, affinite, indice)
}

/// Choisit le coeur d'accueil d'une tache qu'on reveille.
///
/// Rend `None` quand la politique n'a rien a dire -- l'appelant garde alors
/// son choix historique. C'est volontaire : ce module ne remplace pas le
/// placement general, il ajoute celui des taches sensibles a la latence.
///
/// # Pourquoi le placement vient AVANT la preemption
///
/// Preempter coute une commutation a quelqu'un. Poser la tache sur un coeur
/// qui dort ne coute rien a personne et reveille par un IPI, chemin deja
/// eprouve et deja protege contre le reveil perdu. Sur une machine a seize
/// coeurs dont un ou deux travaillent, c'est le cas NORMAL, et c'est lui qui
/// ramene 6,78 s a quelques microsecondes.
pub fn choisit_coeur(precedent: usize, reveille: &Reveille, coeurs: &[Coeur]) -> Option<usize> {
    let portee = match coeurs.get(precedent) {
        Some(c) => portee_replacement(reveille, c),
        None => reveille.privilegiee().then_some(Portee::Tous),
    };
    let mut selection = Selection::avec_portee(precedent, portee);
    for (indice, coeur) in coeurs.iter().enumerate() {
        selection.propose(indice, coeur);
    }
    selection.retenu()
}

/// Jusqu'ou chercher un autre coeur que l'historique.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Portee {
    /// Tout coeur permis, au meilleur cout : l'historique ne peut pas elire
    /// (hors ordonnanceur), ou la tache est privilegiee.
    Tous,
    /// Un coeur AU REPOS seulement, sinon l'historique : celui-ci est tenu
    /// par un fil noyau que la demande differee ne fait pas ceder a coup sur.
    Inactifs,
}

/// P13_REVEIL_COEUR_MUET_V1 -- faut-il chercher un autre coeur que
/// l'historique, et jusqu'ou ?
///
/// # Le defaut
///
/// Une tache reveillee etait posee sur son coeur historique avec une simple
/// demande differee, sauf privilege ou interactive face a un coeur hors
/// ordonnanceur. Mais une demande differee n'est servie que par l'occupant :
///
///   * un coeur HORS ORDONNANCEUR (shell de l'autorun, contexte de
///     demarrage) n'elit rien avant son retour, quelle que soit la classe de
///     la tache -- SMP2, banc de la rafale masquee : le fil `verrou-suspendu`
///     (normal) pose sur le coeur zero, ou le shell l'attendait en boucle,
///     y a attendu 30 s, le coeur un au repos ;
///   * un coeur tenu par un FIL NOYAU ne cede qu'a son point cooperatif --
///     jamais s'il masque les interruptions ou si l'hote retire le vCPU --,
///     et un fil noyau en file n'est vole par personne.
///
/// La tache etait PRETE et publiee ; aucun chemin ne la menait a un
/// processeur. C'est le reveil « perdu » : pas dans les structures, entre la
/// demande et la reprise.
///
/// # La regle
///
/// Privilegiee, ou historique hors ordonnanceur : tout coeur permis, au
/// meilleur cout. Historique tenu par un fil noyau : un coeur au repos s'il
/// en est un -- deplacer vers un autre coeur occupe ne garantit rien de plus
/// et coute une migration. Sinon : l'historique, comme avant.
///
/// BOUCHAUD_REVEIL_COEUR_LIBRE_V1 : la meme regle vaut derriere TOUT occupant.
/// Une normale posee derriere un calcul attendait qu'un coeur au repos vienne
/// la voler, avec un repit de vingt millisecondes entre deux vols.
#[cfg(not(feature = "banc-reveil-historique"))]
pub fn portee_replacement(reveille: &Reveille, precedent: &Coeur) -> Option<Portee> {
    if reveille.privilegiee() || precedent.hors_ordonnanceur {
        Some(Portee::Tous)
    } else if !precedent.inactif {
        Some(Portee::Inactifs)
    } else {
        None
    }
}

/// BANC TEMOIN (option `banc-reveil-historique`, jamais dans `default`) : la
/// regle d'avant P13_REVEIL_COEUR_MUET_V1 -- privilege, ou interactive face
/// a un coeur hors ordonnanceur. Reproduction negative a image egale.
#[cfg(feature = "banc-reveil-historique")]
pub fn portee_replacement(reveille: &Reveille, precedent: &Coeur) -> Option<Portee> {
    (reveille.privilegiee() || (reveille.classe == Classe::Interactive && precedent.hors_ordonnanceur))
        .then_some(Portee::Tous)
}

/// Faut-il chercher un autre coeur que l'historique ?
pub fn replace_necessaire(reveille: &Reveille, precedent: &Coeur) -> bool {
    portee_replacement(reveille, precedent).is_some()
}

/// Le meme choix, EN FLOT : un coeur a la fois, sans tableau.
///
/// `publish_ready` s'execute aussi depuis une IRQ. Y poser un tableau de
/// seize etats de coeur -- six cents octets -- sur la pile d'une continuation
/// d'interruption serait un cout impose a tous les reveils pour le confort
/// d'une boucle. Le choix est un minimum : il se calcule en un seul passage,
/// sans rien retenir d'autre que le meilleur.
///
/// `choisit_coeur` n'est que cette structure derriere une tranche, et c'est
/// elle que les tests hote mettent a l'epreuve : les deux chemins ne peuvent
/// pas diverger.
pub struct Selection {
    precedent: usize,
    actif: bool,
    inactifs_seulement: bool,
    meilleur: Option<(usize, Cout)>,
}

impl Selection {
    /// `actif` est `reveille.privilegiee()`. Faux, la selection ne retient
    /// rien : l'appelant garde son placement historique.
    #[inline]
    pub const fn neuve(precedent: usize, actif: bool) -> Self {
        Self { precedent, actif, inactifs_seulement: false, meilleur: None }
    }

    /// `None` : la selection ne retient rien. `Inactifs` : seuls les coeurs
    /// au repos sont candidats.
    #[inline]
    pub const fn avec_portee(precedent: usize, portee: Option<Portee>) -> Self {
        match portee {
            None => Self::neuve(precedent, false),
            Some(Portee::Tous) => Self::neuve(precedent, true),
            Some(Portee::Inactifs) => Self { precedent, actif: true, inactifs_seulement: true, meilleur: None },
        }
    }

    #[inline]
    pub fn propose(&mut self, indice: usize, coeur: &Coeur) {
        if !self.actif || !coeur.en_ligne || !coeur.autorise {
            return;
        }
        if self.inactifs_seulement && (!coeur.inactif || coeur.hors_ordonnanceur) {
            return;
        }
        let cout = cout(coeur, indice, self.precedent);
        if self.meilleur.map(|(_, deja)| cout < deja).unwrap_or(true) {
            self.meilleur = Some((indice, cout));
        }
    }

    #[inline]
    pub fn retenu(&self) -> Option<usize> {
        self.meilleur.map(|(indice, _)| indice)
    }
}

/// Que faire, une fois la tache mise en file sur `cible` ?
pub fn decide(cible: &Coeur, reveille: &Reveille) -> Decision {
    if !cible.en_ligne {
        return Decision::MiseEnFile;
    }
    if cible.inactif {
        return Decision::ReveilImmediat;
    }
    if reveille.privilegiee() {
        // UN PAIR SENSIBLE GARDE SA TRANCHE MINIMALE.
        //
        // Sans cette borne, deux fils sensibles se coupent mutuellement a
        // chaque publication et ne font plus que commuter.
        if cible.occupant_sensible && cible.residence_ns < RESIDENCE_MINIMALE_NS {
            return Decision::DemandeDifferee;
        }
        return Decision::PreemptionCiblee;
    }
    // Une interactive sous budget ne doit pas attendre le quantum d'un
    // calcul utilisateur normal. La demande reste ordinaire : aucun droit
    // de préemption noyau supplémentaire, même si l'occupant change avant
    // la livraison. Un IPI par publication, aucune réémission au refus.
    if cible.occupant_utilisateur && !cible.hors_ordonnanceur
        && reveille.classe == Classe::Interactive
        && reveille.consomme_ns < BUDGET_ACTIVATION_NS
        && cible.occupant_classe == Classe::Normale && !cible.occupant_sensible
    {
        return Decision::DemandeAvecIpi;
    }
    // Les autres publications conservent la demande differee.
    // Une normale, une interactive hors budget ou derrière un pair attend
    // le prochain point sûr ou quantum. Les fils noyau conservent leur
    // domaine de préemption ciblée.
    Decision::DemandeDifferee
}

// ===========================================================================
// P13_REMISE_SANS_DEMANDE_V1 : la tache SORTANTE d'une commutation n'est pas
// un reveil.
//
// `complete_switch_handoff` republie la sortante par `publish_ready`, le
// chemin des reveils. Preemptee ou cedee, elle etait deja prete : elle
// retourne dans la file du coeur qui vient d'elire, derriere l'entrante, et
// `decide` rend `DemandeDifferee` -- qui posait `need_resched` sur CE coeur.
// Chaque commutation redemandait donc une commutation : l'entrante cedait au
// premier point sur, la sortante suivante redemandait, et ainsi de suite. Un
// calcul qui fait un appel systeme toutes les vingt microsecondes ne gardait
// son coeur que jusqu'au suivant, pas un quantum (releve TCG SMP1 sous
// `ordonnanceur-probe 8 1` : 65 396 demandes posees par cette republication en
// une passe, contre 2 792 par les balayages de sommeils et 1 333 par le
// quantum). C'est aussi ce qui reveillait si vite le bras `off` de l'A/B :
// chaque sortie d'appel systeme d'un calcul passait par `schedule()`, donc par
// `wake_sleepers` -- 260 des 300 reveils interactifs servis par
// `preempt::safe_point`.
//
// La regle : une REMISE sur le coeur local ne pose aucune demande differee.
// Elle attend le quantum, ou toute demande posee par un vrai reveil. Une
// remise placee sur un AUTRE coeur y arrive comme une nouvelle tache, et une
// sortante rendue prete PENDANT la commutation (reveil concurrent, publie
// ici faute de pouvoir l'etre plus tot) reste un reveil : elles gardent la
// demande. Les autres decisions (IPI au coeur endormi, demande ciblee,
// interactive derriere un calcul) sont inchangees.

/// Ce qu'une publication rend pret.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Publication {
    /// Une tache qui sort d'une attente (`Blocked -> Ready`).
    Reveil,
    /// La sortante d'une commutation, deja prete quand elle a ete commutee.
    Remise,
}

/// `DemandeDifferee` pose-t-elle sa demande sur le coeur `cible` ?
pub fn demande_differee_posee(publication: Publication, cible_locale: bool) -> bool {
    publication == Publication::Reveil || !cible_locale
}

// ===========================================================================
// BOUCHAUD_REVEIL_IPI_INTERACTIF_EXPERIMENTAL : une variante, DESACTIVEE par
// defaut, pour une experience A/B -- pas une politique.
//
// Endurance `1ad75bfc` SMP8 : le pire reveil interactif est domine par
// l'attente d'election (8,4 ms pret -> elu ; 85 attentes de plus d'une
// milliseconde par phase). `decide` rend `DemandeDifferee` pour une
// interactive non sensible : elle attend le prochain quantum du coeur cible,
// meme quand celui-ci ne fait que du calcul normal en ring 3 -- choix de
// conception verrouille par `une_tache_ordinaire_ne_coupe_personne`.
//
// La variante envoie l'IPI que cette demande attend, quand TOUT est vrai :
//   * la tache reveillee est `Interactive` et sous son budget d'activation
//     (une interactive qui calcule ne coupe personne) ;
//   * l'occupant du coeur cible est de classe `Normale` et non sensible ;
//   * `decide` aurait rendu `DemandeDifferee` (coeur en ligne, au travail).
// La demande reste ORDINAIRE (`request_cpu`) : le gestionnaire de
// replanification ne commute que s'il a interrompu le ring 3. Aucun domaine
// de preemption des fils noyau n'est ouvert.
//
// La politique par defaut ne change qu'avec un A/B KVM convaincant (latence,
// equite, debit, surete). Bascule : commande `ordo-variante`.

/// La politique de reveil en vigueur.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variante {
    /// La politique livree.
    Defaut,
    /// L'experience : IPI pour une interactive sous budget face a du calcul
    /// normal.
    IpiInteractive,
}

static VARIANTE_IPI_INTERACTIVE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// La variante active (`Defaut` au demarrage).
#[inline]
pub fn variante() -> Variante {
    if VARIANTE_IPI_INTERACTIVE.load(core::sync::atomic::Ordering::Relaxed) {
        Variante::IpiInteractive
    } else {
        Variante::Defaut
    }
}

/// Bascule la variante (commande `ordo-variante`, bancs A/B).
pub fn choisit_variante(v: Variante) {
    VARIANTE_IPI_INTERACTIVE.store(v == Variante::IpiInteractive, core::sync::atomic::Ordering::Relaxed);
}

/// `decide`, sous une variante. Sous `Defaut`, exactement `decide`.
pub fn decide_selon(cible: &Coeur, reveille: &Reveille, variante: Variante) -> Decision {
    let d = decide(cible, reveille);
    if variante != Variante::IpiInteractive || d != Decision::DemandeDifferee {
        return d;
    }
    if reveille.classe == Classe::Interactive
        && reveille.consomme_ns < BUDGET_ACTIVATION_NS
        && cible.occupant_classe == Classe::Normale
        && !cible.occupant_sensible
    {
        return Decision::DemandeAvecIpi;
    }
    d
}

/// Le coeur le plus charge en taches EN ATTENTE, pour le secours par vol.
///
/// `pression_volable` ne comptait que la bande normale, au motif qu'une tache
/// interactive volee paie une migration « au moment precis ou elle doit
/// repondre ». Le raisonnement oublie le cas ou elle ne repond PAS : une
/// interactive en attente derriere un fil noyau ne paie pas une migration,
/// elle paie six secondes. Un cache froid vaut mieux que cela.
///
/// La preference reste au travail de fond -- `FileCpu::vole` sert la bande
/// normale en premier --, mais la PRESSION compte desormais les deux bandes,
/// sinon le coeur n'est jamais candidat et l'ordre de service ne sert a rien.
#[inline]
pub fn pression_de_secours(attente_interactive: usize, attente_normale: usize) -> usize {
    attente_interactive.saturating_add(attente_normale)
}

// ===========================================================================
// BOUCHAUD_CESSION_PAR_CLASSE_V1 : qui cede son coeur au quantum, et a qui.
//
// `pick_next` tire la tete de la file locale -- interactive d'abord -- sans
// regarder la tache COURANTE, qui n'est pas en file. Au quantum
// (`preempt_from_irq`) comme a un point sur (`preempt::safe_point`), une
// interactive qui venait d'etre elue cedait donc son coeur au premier calcul
// NORMAL en attente, et n'etait reelue qu'au quantum suivant de ce coeur :
// jusqu'a 4 ms perdues par une tache de la classe qui passe en premier, au
// hasard de la phase du quantum.
//
// Endurance f23a1247, SMP4, cycle 11 : QUALIFIE_ECHEC de la sonde
// d'ordonnancement, « la priorite interactive raccourcit la queue » -- pire
// interactif 5 954 us, dont le noyau n'explique que 2 422 (echeance -> retour
// en ring 3) : 3,5 ms tombent APRES le retour, la ou un quantum peut couper la
// sonde pour un calcul normal. Meme verification rouge sur 1413289b et
// 7ffedd2b (`P_LOTS_REGISTER`, ligne ordonnanceur-probe).
//
// La regle : une interactive SOUS SON BUDGET D'ACTIVATION garde son coeur
// tant que seules des normales attendent. Elle cede a une interactive en
// attente (tourniquet de sa classe), et des qu'elle a consomme son budget --
// la meme borne que le privilege de reveil (`BUDGET_ACTIVATION_NS`) : une
// interactive qui calcule redevient preemptible, la normale n'est jamais
// affamee au-dela d'un budget par activation.

/// Une interactive attend-elle ce coeur, au point cooperatif d'un fil noyau ?
///
/// BOUCHAUD_CESSION_INTERACTIVE_V1 : une interactive EN FILE leve le
/// plancher de segment. P13_COOPERATIF_ECHEANCE_INTERACTIVE_V1 : une
/// interactive dont l'echeance de sommeil est ECHUE aussi -- elle n'est pas
/// en file parce que le balayage de l'IRQ a ete refuse pendant la section
/// non preemptible de ce fil. `borne_ns` : la plus proche echeance
/// interactive attachee au coeur, a jour (`JAMAIS` : aucune).
pub fn interactive_attend(en_file: usize, borne_ns: u64, maintenant_ns: u64) -> bool {
    en_file > 0 || borne_ns <= maintenant_ns
}

/// Ce que la tache courante fait de son coeur au quantum ou a un point sur.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cession {
    /// Personne n'attend sur ce coeur.
    RienEnAttente,
    /// Elle cede : une tache de sa classe (ou d'une classe qui passe avant)
    /// attend, ou son activation a depasse le budget.
    Cede,
    /// Elle garde le coeur : interactive sous budget, seules des normales
    /// attendent.
    Garde,
}

/// La regle, pure. `consomme_ns` : le temps processeur de l'activation en
/// cours (depuis la derniere publication de la tache).
pub fn cession(courante: Classe, consomme_ns: u64, attente_interactive: usize, attente_normale: usize) -> Cession {
    if attente_interactive == 0 && attente_normale == 0 {
        return Cession::RienEnAttente;
    }
    if courante == Classe::Interactive && attente_interactive == 0 && consomme_ns < BUDGET_ACTIVATION_NS {
        return Cession::Garde;
    }
    Cession::Cede
}

// P13_ACTIVATION_MINIMALE_V1 -- LA DEMANDE EST JUGEE QUAND ELLE EST SERVIE
//
// Un fil noyau normal (`console`) publie en demande differee faisait ceder la
// sonde au repos a peine reveillee : elle perdait son coeur deux fois de suite,
// ~1,1 ms chaque fois (le plancher `SEGMENT_MIN_NS` du point cooperatif), et
// P1 tombait (campagne 3/3, 40672022728 : p99 SMP4 1 312 > 1 262,5 us).
//
// Le premier correctif (d8095136) retenait la demande A LA PUBLICATION, si
// l'occupant d'alors etait une tache utilisateur elue depuis moins de
// `RESIDENCE_MINIMALE_NS`. Mesure inefficace (40686065848), et l'instrument
// dit pourquoi (40694203600, KVM SMP1, 40 pires au repos sur 40) : la regle
// est retenue 6 602 fois, mais les 81 vols suivent tous une demande qu'elle a
// laissee passer -- occupant noyau a la publication (5 593 fois), ou
// residence >= 1 ms (8 675 fois). Une sonde qui dort sans que son coeur
// commute RESTE INSTALLEE (BOUCHAUD_REVEIL_TACHE_INSTALLEE_V1) : sa
// « residence » comptait son sommeil. Et la demande n'est pas servie a la
// publication, mais plus tard, a la sonde qui vient de reprendre :
//   * premier vol, 4 a 33 us apres la demande, en fin d'appel systeme
//     (`take_need_resched` -> `yield_now`, sans aucune regle) ;
//   * second vol, la MEME demande (age = duree du premier + ~10 us), au
//     `safe_point` qui suit, ou une normale cede toujours.
//
// La decision appartient donc au moment ou la courante est sommee de ceder,
// avec l'horloge de SON activation (election, ou reprise sur place apres un
// sommeil) : une tache utilisateur qui a pris ou repris son coeur depuis moins
// de `RESIDENCE_MINIMALE_NS` le garde tant que seules des normales attendent.
// Une interactive en attente la coupe comme avant ; une activation qui
// calcule redevient preemptible apres une milliseconde.

/// La regle, pure. `utilisateur` : la courante est une tache utilisateur ;
/// `residence_ns` : depuis son election ou sa reprise sur place.
pub fn activation_garde(utilisateur: bool, residence_ns: u64, attente_interactive: usize, attente_normale: usize) -> bool {
    utilisateur && attente_interactive == 0 && attente_normale > 0 && residence_ns < RESIDENCE_MINIMALE_NS
}

/// La politique de cession en vigueur : `true` (par defaut) applique la
/// regle, `false` rend le comportement historique (la courante cede a toute
/// tache en attente) -- pour l'A/B seulement (`ordo-cession`).
static CESSION_PAR_CLASSE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(true);

#[inline]
pub fn cession_par_classe() -> bool {
    CESSION_PAR_CLASSE.load(core::sync::atomic::Ordering::Relaxed)
}

/// Bascule la politique de cession (commande `ordo-cession`, bancs A/B).
pub fn choisit_cession_par_classe(oui: bool) {
    CESSION_PAR_CLASSE.store(oui, core::sync::atomic::Ordering::Relaxed);
}
