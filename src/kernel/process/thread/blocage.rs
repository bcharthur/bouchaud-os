/// Reveille les taches d'un processus qui dorment, pour qu'elles constatent
/// un signal en attente.
pub fn wake_for_signal(pid: u32) {
    for index in 0..tasks().len() {
        let registre = tasks();
        let task = &registre[index];
        if task.process.pid == pid
            && task.state.reveille()
        {
            // BOUCHAUD_REVEIL_SANS_EFFACER_LA_CLE_V1 : ni la cle d'attente ni
            // l'echeance ne sont effacees ici -- la tache peut s'etre deja
            // reparquee avec les SIENNES. Voir `wake_wait_queue`. Chaque
            // attente efface ses propres champs en reprenant la main.
            //
            // `waiting_for_child` non plus : `sys_wait4` le pose et l'efface
            // lui-meme au reveil. L'effacer ICI, apres la transition, peut
            // tomber sur un parent deja revenu dans `wait4` et reparque avec
            // `waiting_for_child = true` : `notify_parent_of_exit` exige ce
            // drapeau, la sortie du fils ne le reveillerait plus. Un drapeau
            // perime sur une tache `Ready` est sans effet (il faut encore
            // `Blocked -> Ready`). (`futex_key` n'est plus jamais pose.)
            task.futex_key.range(0);
            publish_ready(index);
        }
    }
}

// BOUCHAUD_FINAL_V12_DETACHED_WAIT
//
// Preparation is under the WaitQueue BKL guard. Finish starts only after that
// guard has been dropped, so no WaitQueue-owned KernelGuard spans schedule().

/// Issue d'une publication de parking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Parking {
    /// `Blocked` publie : l'appelant relit sa condition, puis dort.
    Gare,
    /// La tache n'etait plus prete : elle ne dort pas.
    Refuse,
    /// Attente interruptible d'une tache condamnee : l'appelant libere ce
    /// qu'il tient ET meurt (`meurt_au_parking`), sans dormir.
    Condamnee,
}

/// Publie `Blocked` pour la tache courante. Le coeur commun de toutes les
/// attentes (`kernel::cycle_vie`) :
///
///   1. l'interruptibilite est posee AVANT l'etat, pour qu'un tueur qui lit
///      `Blocked` la lise aussi ;
///   2. `Ready -> Blocked` par CAS : une tache qui n'est plus prete ne dort
///      pas ;
///   3. la condamnation est relue APRES la publication : c'est la moitie
///      « tache » du protocole croise avec `condamne`.
fn publie_parking(interruptible: bool) -> Parking {
    let task = current();
    task.attente_interruptible.range(interruptible);
    if !task.state.endort() {
        ENDORMISSEMENTS_REFUSES.fetch_add(1, Ordering::Relaxed);
        task.attente_interruptible.range(false);
        return Parking::Refuse;
    }
    if crate::kernel::cycle_vie::meurt_au_parking(task.condamnee.est_condamnee(), interruptible) {
        return Parking::Condamnee;
    }
    Parking::Gare
}

/// La tache courante, condamnee, meurt dans son attente interruptible au lieu
/// d'y dormir. Ne revient pas.
pub(crate) fn meurt_au_parking() -> ! {
    MORTES_AU_PARKING.fetch_add(1, Ordering::Relaxed);
    // BOUCHAUD_REVEIL_CIBLE_V1 : la pile ne sera pas deroulee ; un
    // `Abonnement` en cours ne serait jamais desinscrit (revue #344).
    crate::kernel::fd::desinscrit_tache(current().tid);
    meurt_soi_meme(current());
    retire_exec_zombie_current()
}

/// Une attente d'appel systeme interruptible hors WaitQueue (`wait4`) :
/// publie `Blocked`. Faux : ne pas dormir (tache morte). Une tache condamnee
/// ne revient pas.
pub fn publie_attente_interruptible() -> bool {
    match publie_parking(true) {
        Parking::Gare => true,
        Parking::Refuse => false,
        Parking::Condamnee => meurt_au_parking(),
    }
}

/// Fin d'une attente : l'attente n'est plus interruptible, et un parking
/// encore publie (echeance, reveil parasite de `schedule`) est annule.
pub fn termine_attente() {
    let task = current();
    task.attente_interruptible.range(false);
    task.state.reveille();
}

pub(crate) fn prepare_park_current_on_detached(
    wait_queue_key: usize,
    deadline_ns: Option<u64>,
    interruptible: bool,
) -> Parking {
    // BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2 : un signal laisse au principal borne
    // cette attente (l'appelant juge son propre delai a part).
    let deadline_ns = borne_par_reservation(deadline_ns);
    // L'assertion « sous gros verrou » a disparu parce que la PRECONDITION a
    // disparu, non pour faire passer un controle : ce chemin est justement
    // celui qu'on sort du verrou. Ce qui reste vrai, et qui compte, est que
    // seule la tache COURANTE se gare elle-meme -- personne d'autre n'a le
    // droit de la declarer bloquee.
    debug_assert!(
        current_index_raw() != NO_TASK,
        "task: parking demande hors de toute tache"
    );

    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_wait_begin_if_idle(
        WAIT_WAIT_QUEUE,
        wait_queue_key as u64,
        deadline_ns.unwrap_or(0),
    );
    {
        let task = current();
        task.wait_queue_key.range(wait_queue_key);
        task.wake_deadline_ns.range(deadline_ns.unwrap_or(0));
    }
    let issue = publie_parking(interruptible);
    if issue != Parking::Gare {
        let task = current();
        task.wait_queue_key.range(0);
        task.wake_deadline_ns.range(0);
        forensic_wait_clear(WAIT_WAIT_QUEUE);
        return issue;
    }

    if let Some(deadline) = deadline_ns {
        arme_echeance(deadline);
    }
    Parking::Gare
}

/// Annule un parking publie mais pas encore effectif.
///
/// Le protocole sans gros verrou publie `Blocked` AVANT de relire la
/// generation de la file. Quand cette relecture montre qu'un reveil est deja
/// passe, il faut defaire la publication -- sinon la tache resterait bloquee
/// en attendant un reveil qui a deja eu lieu.
pub(crate) fn annule_park_courant() {
    let task = current();
    // `Blocked -> Ready` ; sans effet si un reveilleur l'a deja fait.
    // P13_SOMMEIL_SANS_SOURCE_V1 : AVANT d'effacer la cle et l'echeance --
    // une tache `Blocked` sans l'une ni l'autre, commutee par une preemption
    // depuis l'interruption, ne serait plus reveillee par personne.
    task.state.reveille();
    task.wait_queue_key.range(0);
    task.wake_deadline_ns.range(0);
    task.attente_interruptible.range(false);
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_wait_clear(WAIT_WAIT_QUEUE);
}

/// Returns `(notified_before_deadline, number_of_schedule_loops)`.
pub(crate) fn finish_park_current_on_detached(
    deadline_ns: Option<u64>,
) -> (bool, u64) {
    let mut loops = 0u64;

    loop {
        // Lecture d'un champ ATOMIQUE de notre PROPRE tache : le gros verrou
        // n'y apportait rien. Il etait pris, relache, et repris a chaque tour
        // de cette boucle d'attente -- des milliers de fois par seconde, pour
        // une seule instruction de chargement.
        let blocked = current().state == TaskState::Blocked;

        if !blocked {
            break;
        }

        loops = loops.saturating_add(1);
        schedule();
    }

    let notified = match deadline_ns {
        Some(deadline) => crate::kernel::timer::monotonic_ns() < deadline,
        None => true,
    };

    {
        // Deux ecritures atomiques sur notre propre tache. Personne d'autre ne
        // les lit pour decider quoi que ce soit a cet instant : la tache est en
        // train de reprendre la main, donc elle n'est plus candidate au reveil.
        let task = current();
        task.wait_queue_key.range(0);
        task.wake_deadline_ns.range(0);
        task.attente_interruptible.range(false);
    }
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_wait_clear(WAIT_WAIT_QUEUE);

    (notified, loops)
}

/// Endort la tache courante sur une WaitQueue. L'appelant doit avoir valide la
/// generation juste avant cet appel pour fermer le lost wakeup.
pub(crate) fn park_current_on(wait_queue_key: usize) {
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_wait_begin_if_idle(WAIT_WAIT_QUEUE, wait_queue_key as u64, 0);
    current().wait_queue_key.range(wait_queue_key);
    if publie_parking(false) == Parking::Gare {
        while current().state == TaskState::Blocked {
            schedule();
        }
    }
    current().wait_queue_key.range(0);
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_wait_clear(WAIT_WAIT_QUEUE);
}

/// Endort la tache sur une WaitQueue jusqu'a notification ou echeance.
///
/// Le deadline partage le mecanisme de `sleep_ticks`: l'IRQ timer remet la
/// tache Ready. La cle de queue reste posee jusqu'au reveil, de sorte qu'une
/// notification et l'echeance puissent courir sans perdre le reveil.
pub(crate) fn park_current_on_until(wait_queue_key: usize, deadline_ns: u64) -> bool {
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_wait_begin_if_idle(WAIT_WAIT_QUEUE, wait_queue_key as u64, deadline_ns);
    {
        let task = current();
        task.wait_queue_key.range(wait_queue_key);
        task.wake_deadline_ns.range(deadline_ns);
    }
    if publie_parking(false) == Parking::Gare {
        arme_echeance(deadline_ns);
        while current().state == TaskState::Blocked {
            schedule();
        }
    }
    let notified = crate::kernel::timer::monotonic_ns() < deadline_ns;
    let task = current();
    task.wait_queue_key.range(0);
    task.wake_deadline_ns.range(0);
    // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
    forensic_wait_clear(WAIT_WAIT_QUEUE);
    notified
}

/// Reveille au plus `limit` taches inscrites sur la queue.
/// Reveille jusqu'a `limit` taches arretees sur cette file. SANS GROS VERROU.
///
/// # Ce qui a rendu le verrou inutile
///
/// Cette boucle le prenait pour deux raisons, et les deux ont disparu.
///
/// La table pouvait se REALLOUER sous les pieds du lecteur : le registre a
/// maintenant des emplacements a adresse stable, lus sans verrou.
///
/// Le « lire l'etat, decider, ecrire l'etat » n'etait atomique que grace a
/// lui : deux CPU reveillant la meme tache l'auraient vue bloquee tous les
/// deux, et l'auraient mise deux fois en file d'execution. C'est desormais un
/// `compare_exchange` -- exactement un gagnant, par construction.
///
/// # Reveil superflu, et pourquoi il est acceptable
///
/// La cle est lue avant la transition. Une tache qui changerait de file entre
/// les deux serait reveillee pour rien. C'est sans danger : toute attente du
/// noyau reverifie sa condition en reprenant la main -- c'est la forme
/// `while etat == Blocked { schedule() }`. Rendre ce cas impossible couterait
/// un verrou par tache, pour supprimer un reveil rare et inoffensif.
pub(crate) fn wake_wait_queue(wait_queue_key: usize, limit: usize) -> usize {
    let mut woke = 0;
    // BOUCHAUD_REVEIL_UN_SEUL_GARDE_V1 -- UN GARDE POUR TOUT LE PARCOURS.
    //
    // `registre_tache(index)` prenait un garde de lecture PAR EMPLACEMENT :
    // `cli`/`sti` et deux operations SeqCst sur le compteur GLOBAL `LECTEURS`,
    // partage par tous les coeurs. Le registre d'une session Ladybird compte
    // plusieurs centaines d'emplacements : un seul reveil en faisait autant,
    // et le profil hote place un des points chauds du noyau juste apres le
    // `sti` de cette boucle.
    //
    // Chaque iteration tenait DEJA un garde pendant `reveille()` et
    // `publish_ready()` : n'en prendre qu'un pour la boucle n'ajoute aucun
    // ordre de verrous, il allonge seulement la tenue -- le temps du
    // parcours -- pendant laquelle un ecrivain du registre attend.
    let lecture = RegistreLecture::acquire();
    for index in 0..registre_longueur() {
        if woke == limit {
            break;
        }
        let Some(tache) = registre_tache_sous_lecture(&lecture, index) else { continue };
        if tache.wait_queue_key != wait_queue_key {
            continue;
        }
        // Le gagnant du compare_exchange est le seul a poursuivre.
        if !tache.state.reveille() {
            continue;
        }
        // BOUCHAUD_REVEIL_SANS_EFFACER_LA_CLE_V1
        //
        // Le reveilleur n'efface PLUS la cle d'attente. Il le faisait APRES
        // la transition, et cette ecriture tardive pouvait tomber sur l'attente
        // SUIVANTE de la meme tache :
        //
        //   tache    publie Blocked (cle Q), n'est pas encore sortie du coeur
        //   reveil   Blocked -> Ready gagne
        //   tache    voit Ready, sort de sa boucle, repart, n'a pas son tour,
        //            se reparque : cle Q, Blocked
        //   reveil   efface la cle -> la tache est Blocked avec cle 0
        //
        // Plus aucun reveil ne la retrouve (la recherche se fait par cle), et
        // la mise en file qui suit est jetee (tache non eligible). Observe :
        // endurance SMP4, verrou du controleur ATA -- le lecteur dont c'etait
        // le tour `Blocked cle_attente=0`, tous les autres parques derriere
        // lui, neuf minutes de machine figee.
        //
        // Chaque attente efface deja sa propre cle en reprenant la main
        // (`finish_park_current_on_detached`, `park_current_on`,
        // `park_current_on_until`, `annule_park_courant`). Une cle perimee sur
        // une tache Ready est sans effet : tout reveil exige Blocked -> Ready.
        publish_ready(index);
        woke += 1;
    }
    drop(lecture);
    woke
}

/// `wake_wait_queue`, quand un seul emplacement peut dormir sur la file. La cle
/// tranche si l'emplacement a change d'occupant.
pub(crate) fn reveille_dormeur(wait_queue_key: usize, emplacement: usize) {
    let lecture = RegistreLecture::acquire();
    if let Some(tache) = registre_tache_sous_lecture(&lecture, emplacement) {
        if tache.wait_queue_key == wait_queue_key && tache.state.reveille() {
            publish_ready(emplacement);
        }
    }
}

/// Y a-t-il un signal livrable pour la tache courante ?
///
/// Consulte par les attentes bloquantes (`poll`, `wait4`, futex) : une attente
/// sans limite de temps doit pouvoir etre interrompue par un signal.
pub fn signal_pending() -> bool {
    match try_current() {
        Some(task) => task
            .process
            .signals
            .lock()
            .next_deliverable(task.masque_signaux.charge())
            .is_some()
            || task.signaux_fil.load(Ordering::SeqCst) & !task.masque_signaux.charge() != 0,
        None => false,
    }
}

/// Un signal en attente doit-il INTERROMPRE une attente de disponibilite
/// (`poll`, `select`, `epoll_wait`) par `EINTR` ?
///
/// BOUCHAUD_SIGNAL_INTERROMPT_POLL_V1
///
/// Oui s'il est livrable (non bloque) ET qu'il fera quelque chose : un
/// gestionnaire installe, ou une action par defaut qui termine. Un signal
/// ignore (`SIG_IGN`, ou `SIGCHLD` sans gestionnaire) n'interrompt rien :
/// Linux ne le met meme pas en file, et un `EINTR` pour lui serait un faux
/// reveil que bien des programmes traitent en erreur.
///
/// Run 37584587000 : le WebContent d'un onglet meurt, le navigateur n'en sait
/// jamais rien. LibCore attend en `poll(-1)` et n'apprend la mort d'un fils
/// QUE par son gestionnaire de SIGCHLD ; ce `poll` ne rendait jamais la main
/// pour un signal (sigchld-multifil-probe, cas `attente` : pere fige plus de
/// huit minutes apres la mort de son fils, meme l'alarme de 10 s ignoree).
pub fn signal_interrompt_attente() -> bool {
    // Le cas courant (aucun signal) reste un simple test de bits : cette
    // fonction est appelee a chaque reveil de `poll`. Le parcours du
    // registre n'a lieu que si un signal attend vraiment.
    if signal_cible_a_effet() {
        return true;
    }
    if !signal_a_effet_en_attente() {
        return false;
    }
    // BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V1 : le signal attend le fil principal ;
    // un autre fil en `poll` ne doit pas en sortir en boucle sur EINTR.
    !laisse_le_signal_au_fil_principal()
}

/// Un signal livrable PAR LE FIL COURANT et qui fera quelque chose est-il
/// en attente ?
pub fn signal_a_effet_en_attente() -> bool {
    signaux_a_effet_pour_le_fil_courant() != 0
}

/// Les signaux en attente que le fil courant ne bloque pas et qui feront
/// quelque chose (bit n-1 pour le signal n). Le verrou `signals` est rendu
/// en sortant.
fn signaux_a_effet_pour_le_fil_courant() -> u64 {
    let Some(task) = try_current() else { return 0 };
    let signals = task.process.signals.lock();
    signaux_a_effet(&signals, signals.pending & !task.masque_signaux.charge())
}

/// Un signal adresse au FIL COURANT, non bloque, et qui fera quelque chose.
/// Aucun autre fil ne peut le prendre : rien a laisser au fil principal.
pub fn signal_cible_a_effet() -> bool {
    let Some(task) = try_current() else { return false };
    let prets = task.signaux_fil.load(Ordering::SeqCst) & !task.masque_signaux.charge();
    prets != 0 && signaux_a_effet(&task.process.signals.lock(), prets) != 0
}

pub fn signaux_a_effet(signals: &crate::kernel::signal::SignalState, mut prets: u64) -> u64 {
    let mut effet = 0u64;
    while prets != 0 {
        let signal = prets.trailing_zeros() + 1;
        prets &= prets - 1;
        let bit = 1u64 << (signal - 1);
        if signal == crate::kernel::signal::SIGKILL || signal == crate::kernel::signal::SIGSTOP {
            effet |= bit;
            continue;
        }
        let action = signals.actions[signal as usize - 1];
        if action.handler == crate::kernel::signal::SIG_IGN {
            continue;
        }
        if action.handler == crate::kernel::signal::SIG_DFL
            && matches!(crate::kernel::signal::default_action(signal), crate::kernel::signal::DefaultAction::Ignore)
        {
            continue;
        }
        effet |= bit;
    }
    effet
}

/// Le fil COURANT doit-il laisser un signal de processus en attente au fil
/// principal ?
///
/// BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V1
///
/// Un signal adresse au PROCESSUS (kill, SIGCHLD, alarme) peut, selon POSIX,
/// echoir a n'importe quel fil qui ne le bloque pas. Linux, lui, le donne au
/// fil PRINCIPAL des qu'il peut le prendre (`complete_signal`), et LibCore en
/// depend : `EventLoopManagerUnix::handle_signal` ecrit dans le tube de
/// reveil du FIL QUI RECOIT le signal, et rend la main sans rien faire si ce
/// fil n'a pas de boucle d'evenements. Livre au premier fil qui rentrait en
/// mode utilisateur -- dans le navigateur, un fil de travail toujours actif,
/// jamais le fil principal endormi en `poll` -- le SIGCHLD etait perdu
/// (sigchld-multifil-probe, cas `boucle` : 10,3 s, reveil par l'alarme ; run
/// 37589903681 : aucun [LB] SIGCHLD_RECU, aucune reprise de WebContent).
///
/// Fil principal : le plus ancien fil vivant du processus (plus petit tid).
/// On le lui laisse s'il le prendra BIENTOT : endormi dans une attente de
/// disponibilite (il sera reveille, `poll` rendra EINTR), ou dans le noyau
/// (il repasse par la fin d'appel systeme, ou la livraison a lieu). S'il
/// calcule en mode utilisateur ou dort ailleurs (futex, sommeil), le fil
/// courant livre, comme avant : aucun signal n'attend indefiniment.
pub fn laisse_le_signal_au_fil_principal() -> bool {
    signaux_a_prendre().is_none()
}

/// Les signaux a effet que le fil courant peut livrer maintenant, juges d'un seul
/// regard ; rien : il les laisse au fil principal.
///
/// Qui livre ne prend QUE ceux-la. Un signal leve apres ce regard n'a pas ete juge :
/// pris quand meme, il echappait a la reservation (sigchld-multifil-probe, cas
/// `sommeil`, 31 decembre 2026 : SIGCHLD vole a un principal endormi).
pub fn signaux_a_prendre() -> Option<u64> {
    let Some(courant) = try_current() else { return Some(0) };
    // BOUCHAUD_SIGMASQUE_PAR_FIL_V1 : le fil principal ne prend que ce qu'il
    // ne bloque pas. Lu AVANT le parcours du registre (ordre registre puis
    // signals ailleurs).
    let a_livrer = signaux_a_effet_pour_le_fil_courant();
    if a_livrer == 0 {
        return Some(0);
    }
    // Lu AVANT le registre (ordre registre puis signals ailleurs).
    let leve_ns = courant.process.signals.lock().leve_ns;
    let pid = courant.process.pid;
    let registre = tasks();
    let mut principal: Option<usize> = None;
    for index in 0..registre.len() {
        let tache = &registre[index];
        if tache.process.pid != pid || tache.state == TaskState::Zombie {
            continue;
        }
        if principal.map_or(true, |i| tache.tid < registre[i].tid) {
            principal = Some(index);
        }
    }
    let Some(index) = principal else { return Some(a_livrer) };
    let fil = &registre[index];
    if fil.tid == courant.tid || a_livrer & !fil.masque_signaux.charge() == 0 {
        return Some(a_livrer);
    }
    // BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2 : ce que le fil principal FAIT
    // MAINTENANT, pas un instantane de sa derniere commutation.
    //
    // Mesure avant correctif (sigchld-multifil-probe, 30 passages, TCG SMP4,
    // releve temporaire au point de decision) : 6 SIGCHLD pris par un fil
    // secondaire alors que le principal allait le prendre --
    //   4x `Ready`, en train d'executer un appel systeme, mais `in_kernel`
    //      (instantane du dernier repli de tranche) a faux ;
    //   2x `Blocked` dans un sommeil SIGNALABLE (cle 0, pas la file de
    //      disponibilite).
    // Un gestionnaire LibCore pose sur un fil sans boucle ignore le signal :
    // SIGCHLD perdu, cas `boucle` (#311).
    let laisse = match fil.state.charge() {
        // Endormi : il le prendra si son attente rend la main sur signal
        // (`wake_for_signal` le reveille). `wait4` et `futex` se rendorment :
        // un autre fil livre, comme avant.
        TaskState::Blocked => {
            fil.attente_signalable.charge()
                || fil.wait_queue_key.charge() as usize == crate::kernel::fd::readiness_cle()
        }
        // Pret ou en cours d'execution : il le prendra s'il est DANS un appel
        // systeme, dont la fin livre les signaux (indicateur en temps reel).
        // En mode utilisateur, Linux le lui donne aussi (`complete_signal`)
        // et l'interrompt ; ici la livraison n'a lieu qu'en fin d'appel
        // systeme : le signal lui reste reserve DELAI_FIL_PRINCIPAL_NS (une
        // boucle d'evenements fait un appel bien avant), puis n'importe quel
        // fil le livre -- aucun signal n'attend indefiniment un fil qui
        // calcule. Mesure : 8 vols sur 30 passages, principal en mode
        // utilisateur, sans ce delai.
        //
        // Le fil qui le laisse borne sa prochaine attente par la fin de la
        // reservation : sans cela, un fil en `poll(-1)` se rendormait sans
        // echeance et le signal pouvait attendre indefiniment un principal
        // qui calcule (revue de #319).
        TaskState::Ready => {
            if fil.en_appel_systeme.charge() {
                true
            } else {
                let fin = leve_ns.saturating_add(DELAI_FIL_PRINCIPAL_NS);
                if leve_ns != 0 && crate::kernel::timer::monotonic_ns() < fin {
                    courant.echeance_reservation_ns.range(fin);
                    true
                } else {
                    false
                }
            }
        }
        TaskState::Zombie => false,
    };
    (!laisse).then_some(a_livrer)
}

/// Temps pendant lequel un signal de processus reste reserve a un fil
/// principal qui calcule en mode utilisateur. BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2.
const DELAI_FIL_PRINCIPAL_NS: u64 = 20_000_000;

/// Garde d'une attente qui rend la main sur signal (voir
/// `Task::attente_signalable`). BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2.
pub struct AttenteSignalable;

impl AttenteSignalable {
    pub fn entre() -> Self {
        if let Some(t) = try_current() {
            t.attente_signalable.range(true);
        }
        AttenteSignalable
    }
}

impl Drop for AttenteSignalable {
    fn drop(&mut self) {
        if let Some(t) = try_current() {
            t.attente_signalable.range(false);
        }
    }
}

/// L'echeance d'une attente du fil courant, bornee par la fin de la
/// reservation qu'il a laissee au fil principal (consommee).
/// BOUCHAUD_SIGNAL_FIL_PRINCIPAL_V2.
pub(crate) fn borne_par_reservation(deadline_ns: Option<u64>) -> Option<u64> {
    let Some(t) = try_current() else { return deadline_ns };
    let fin = t.echeance_reservation_ns.charge();
    if fin == 0 {
        return deadline_ns;
    }
    t.echeance_reservation_ns.range(0);
    Some(deadline_ns.map_or(fin, |d| d.min(fin)))
}

/// Bornes d'un appel systeme pour `Task::en_appel_systeme`.
pub fn entre_appel_systeme() {
    if let Some(t) = try_current() {
        t.en_appel_systeme.range(true);
    }
}

/// Apres la livraison des signaux, juste avant le retour en mode utilisateur.
pub fn sort_appel_systeme() {
    if let Some(t) = try_current() {
        t.en_appel_systeme.range(false);
    }
}

/// Un signal vient d'etre pose sur `pid` : reveiller ses fils endormis ET
/// les attentes de disponibilite, pour qu'elles le voient.
///
/// `wake_for_signal` remet `Ready` les fils DEJA bloques. Un fil entre son
/// balayage de descripteurs et son parking ne l'est pas encore : sans
/// changement de generation de la file de disponibilite, il se garerait
/// apres le signal et dormirait pour rien. `notify_readiness` change cette
/// generation (`WaitQueue` : relecture du ticket apres publication).
pub fn reveille_pour_signal(pid: u32) {
    wake_for_signal(pid);
    crate::kernel::fd::notify_readiness();
}

/// BOUCHAUD_SIGNAL_CIBLE_V1 -- `tkill` / `tgkill` : pose `signal` sur le fil
/// `tid` et ne reveille que lui. Faux s'il n'existe pas (dans `pid`).
///
/// Le signal etait pose sur le PROCESSUS : le premier fil en fin d'appel
/// systeme le prenait, jamais celui qu'on visait s'il dormait dans un `futex`.
/// JavaScriptCore suspend ainsi les fils qu'il balaie ; le ramasse-miettes de
/// Claude Code attendait alors pour toujours (Trigkey, 19 decembre 2026).
///
/// Un fil qui calcule en mode utilisateur ne passera par aucun appel systeme :
/// une interruption va le chercher sur son coeur (`idt/signaux.rs`).
pub fn signale_fil(pid: Option<u32>, tid: u32, info: crate::kernel::signal::InfoSignal) -> ResultatSignal {
    let signal = info.signal;
    let registre = tasks();
    for index in 0..registre.len() {
        let tache = &registre[index];
        if tache.tid != tid || tache.state == TaskState::Zombie || pid.is_some_and(|p| tache.process.pid != p) {
            continue;
        }
        if signal != 0 {
            // SeqCst, AVANT la transition : le parking publie `Blocked` puis
            // relit ce mot, au moins l'un des deux voit l'autre.
            {
                let bit = 1 << (signal - 1);
                let mut infos = tache.infos_fil.lock();
                if !infos.ajoute(info, tache.signaux_fil.load(Ordering::SeqCst) & bit != 0) {
                    return ResultatSignal::FilePleine;
                }
                tache.signaux_fil.fetch_or(bit, Ordering::SeqCst);
            }
            if tache.state.reveille() {
                publish_ready(index);
            } else if !tache.en_appel_systeme.charge() {
                let coeur = tache.on_cpu.charge();
                if coeur >= 0 && coeur as usize != local_cpu() {
                    smp::reschedule_cpu(coeur as usize);
                }
            }
        }
        return ResultatSignal::Pose;
    }
    ResultatSignal::Absent
}

/// Ce qu'est devenu un signal adresse a un fil.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResultatSignal {
    Pose,
    /// Aucun fil vivant de ce numero.
    Absent,
    /// Trop de signaux temps reel deja en attente.
    FilePleine,
}

/// Prend le plus ancien signal adresse au FIL COURANT parmi `voulus`.
pub fn prend_signal_cible(voulus: u64) -> Option<crate::kernel::signal::InfoSignal> {
    let fil = try_current()?;
    if fil.signaux_fil.load(Ordering::SeqCst) & voulus == 0 {
        return None;
    }
    let mut infos = fil.infos_fil.lock();
    let signal = (fil.signaux_fil.load(Ordering::SeqCst) & voulus).trailing_zeros() + 1;
    let (info, reste) = infos.retire(signal);
    if !reste {
        fil.signaux_fil.fetch_and(!(1 << (signal - 1)), Ordering::SeqCst);
    }
    Some(info)
}

/// Termine de force toutes les taches (utilise apres une faute fatale).
pub fn kill_all(code: i32) {
    for task in tasks().iter() {
        marque_zombie(task);
        let mut lifecycle = task.process.lifecycle.lock();
        lifecycle.exit_code = code;
        lifecycle.par_signal = code >= 128; // appelants internes : 128 + signal
    }
}
