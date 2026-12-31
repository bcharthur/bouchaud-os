//! Session Ladybird supervisee par le bureau. Les moteurs gardent leurs IPC natifs.
use core::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
pub const DEMARRER: u8 = 1;
pub const ARRETER: u8 = 2;
// BOUCHAUD_P0_REMOTE_CONTROL_V1
pub const REDEMARRER: u8 = 3;
static COMMANDE: AtomicU8 = AtomicU8::new(0);
static RACINE: AtomicU32 = AtomicU32::new(0);
static ECHEC: AtomicU8 = AtomicU8::new(0);
pub fn demande(action: u8) {
    COMMANDE.store(action, Ordering::Release);
    crate::kernel::sync::reveil::INTERFACE.signale(crate::kernel::sync::reveil::Source::Explicite);
}
pub fn prend_commande() -> u8 { COMMANDE.swap(0, Ordering::AcqRel) }

// BOUCHAUD_NAVIGATEUR_URL_DISTANTE_V1 -- `browser open url=` (BRDP authentifie,
// action de controle) : la prochaine session du navigateur ouvre CETTE URL au
// lieu de la page d'accueil, UNE fois. Rangee sous verrou ici, jamais dans
// l'environnement du shell (un `static mut` que le bureau lit au lancement).
// Sert la qualification sans operateur devant l'ecran : la page WebAssembly
// de Cranelift, la page d'un plantage a rejouer.
static URL_DEMANDEE: crate::kernel::sync::SpinLock<([u8; 96], usize)> =
    crate::kernel::sync::SpinLock::new(([0; 96], 0));
pub fn ouvre_url(url: &[u8]) {
    let n = url.len().min(96);
    {
        let mut u = URL_DEMANDEE.lock();
        u.0[..n].copy_from_slice(&url[..n]);
        u.1 = n;
    }
    crate::serial_println!("BOUCHAUD_NAVIGATEUR_URL_DEMANDEE url={}", core::str::from_utf8(&url[..n]).unwrap_or("?"));
    demande(REDEMARRER);
}
/// Une page precise attend d'etre ouverte : la fenetre doit alors se voir.
pub fn url_en_attente() -> bool { URL_DEMANDEE.lock().1 != 0 }
/// BOUCHAUD_NAVIGATEUR_REVIENT_VISIBLE_V1 : la fenetre etait a l'ecran quand son
/// processus est mort ; relancee, elle y revient au lieu de rester au Dock.
static REVIENT_VISIBLE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub fn mort_visible(visible: bool) { REVIENT_VISIBLE.store(visible, Ordering::Release); }
pub fn prend_revient_visible() -> bool { REVIENT_VISIBLE.swap(false, Ordering::AcqRel) }
/// Consomme l'URL demandee (une seule session l'ouvre).
pub fn prend_url() -> Option<alloc::string::String> {
    let mut u = URL_DEMANDEE.lock();
    let n = core::mem::replace(&mut u.1, 0);
    (n != 0).then(|| alloc::string::String::from_utf8_lossy(&u.0[..n]).into_owned())
}
pub fn enregistre(pid: u32) { RACINE.store(pid, Ordering::Release); ECHEC.store(0, Ordering::Release); }
pub fn echec() { ECHEC.store(1, Ordering::Release); }
// Une session ouverte volontairement peut redemarrer apres un crash du
// courtier. Trois essais en trente secondes, jamais de boucle sans borne.
const FENETRE_CRASH_MS: u64 = 30_000;
const MAX_RELANCES_CRASH: u32 = 3;
static CRASH_DEBUT_MS: AtomicU64 = AtomicU64::new(0);
static CRASH_RELANCES: AtomicU32 = AtomicU32::new(0);
pub fn sortie_courtier(pid: u32, code: i32, fermeture_volontaire: bool) {
    // P18_CHILD_RECOVERY_V1: une sortie 0 inattendue du courtier doit aussi
    // etre suivie; l'arret explicite passe par Client::termine().
    if RACINE.load(Ordering::Acquire) != pid { return; }
    if crate::gui::sortie_courtier::normale(code, fermeture_volontaire) {
        crate::kernel::dmesg::log_fmt(format_args!("LADYBIRD_BROKER_EXIT pid={} code={}", pid, code));
        return;
    }
    // Appele uniquement par le fil du bureau ; le PID est celui de la session
    // effectivement visible. Un STOP explicite passe par Client::termine().
    let maintenant = crate::kernel::timer::monotonic_ms();
    let debut = CRASH_DEBUT_MS.load(Ordering::Relaxed);
    if debut == 0 || maintenant.saturating_sub(debut) > FENETRE_CRASH_MS {
        CRASH_DEBUT_MS.store(maintenant, Ordering::Relaxed);
        CRASH_RELANCES.store(0, Ordering::Relaxed);
    }
    let nombre = CRASH_RELANCES.fetch_add(1, Ordering::Relaxed) + 1;
    crate::kernel::dmesg::log_fmt(format_args!(
        "LADYBIRD_BROKER_CRASH pid={} code={} relance={} limite={}",
        pid, code, nombre, MAX_RELANCES_CRASH,
    ));
    if nombre <= MAX_RELANCES_CRASH { demande(DEMARRER); } else { echec(); }
}
// P18_CHILD_RECOVERY_V1: la relance de toute la session reste un secours.
// Trois redemarrages en cinq minutes, meme si le PID du courtier change.
const GRACE_ENFANT_NS: u64 = 8_000_000_000;
const FENETRE_ENFANT_MS: u64 = 300_000;
const MAX_RELANCES_ENFANT: u32 = 3;
static ENFANT_FENETRE_MS: AtomicU64 = AtomicU64::new(0);
static ENFANT_RELANCES: AtomicU32 = AtomicU32::new(0);
static ENFANT_TRAITE: AtomicU32 = AtomicU32::new(0);
static ENFANT_DERNIER_CHECK_MS: AtomicU64 = AtomicU64::new(0);

/// Appele uniquement par le bureau, apres consommation d'une commande externe.
/// True demande un restart en deux phases; false garde la session courante.
pub fn relance_enfant_si_necessaire(maintenant_ns: u64) -> bool {
    let root = racine();
    if root == 0 { return false; }
    let maintenant_ms = maintenant_ns / 1_000_000;
    let precedent = ENFANT_DERNIER_CHECK_MS.load(Ordering::Relaxed);
    if maintenant_ms.saturating_sub(precedent) < 500 { return false; }
    ENFANT_DERNIER_CHECK_MS.store(maintenant_ms, Ordering::Relaxed);
    let Some((pid, role, code, age_ms)) =
        crate::kernel::navigateur::supervision::enfant_sans_remplacant(
            root, maintenant_ns, GRACE_ENFANT_NS)
    else { return false; };
    if ENFANT_TRAITE.load(Ordering::Relaxed) == pid { return false; }
    ENFANT_TRAITE.store(pid, Ordering::Relaxed);
    let debut = ENFANT_FENETRE_MS.load(Ordering::Relaxed);
    if debut == 0 || maintenant_ms.saturating_sub(debut) > FENETRE_ENFANT_MS {
        ENFANT_FENETRE_MS.store(maintenant_ms, Ordering::Relaxed);
        ENFANT_RELANCES.store(0, Ordering::Relaxed);
    }
    let nombre = ENFANT_RELANCES.fetch_add(1, Ordering::Relaxed) + 1;
    crate::kernel::dmesg::log_fmt(format_args!(
        "LADYBIRD_CHILD_RECOVERY root={} child={} role={} code={} age_ms={} attempt={} limit={}",
        root, pid, role.nom(), code, age_ms, nombre, MAX_RELANCES_ENFANT,
    ));
    if nombre <= MAX_RELANCES_ENFANT { true } else { echec(); false }
}

pub fn racine() -> u32 { RACINE.load(Ordering::Acquire) }
pub fn en_echec() -> bool { ECHEC.load(Ordering::Acquire) != 0 }
/// BOUCHAUD_BUREAU_RING3_MORT_ISOLEE_V1 : `pid` vient de sortir ; s'il etait
/// la racine du navigateur, elle est oubliee (son arbre est arrete par
/// l'appelant). Sinon rien : la mort d'un autre client ne concerne pas le
/// navigateur.
pub fn oublie_racine(pid: u32) {
    let _ = RACINE.compare_exchange(pid, 0, Ordering::AcqRel, Ordering::Acquire);
}

/// Arret borne de l'arbre, y compris les moteurs sans fenetre.
pub fn arrete() {
    let pid = RACINE.swap(0, Ordering::AcqRel);
    if pid != 0 {
        for child in crate::kernel::task::arbre_de(pid) {
            crate::kernel::task::tue_processus(child, 0);
        }
    }
}

// Reuse the existing five-second process sample, no additional MM scans on paint.
static CPU: AtomicU64 = AtomicU64::new(0);
static RSS: AtomicU64 = AtomicU64::new(0);
static SAMPLE_MS: AtomicU64 = AtomicU64::new(0);
/// Le nom de processus Ladybird correspondant a chaque service du registre.
///
/// # Ce tableau ne definit PLUS le contenu de la fenetre
///
/// Il le faisait : la vue Services parcourait cette liste et n'affichait
/// qu'elle -- six lignes, et rien du systeme ni du reseau. Il ne sert plus
/// qu'a une chose, la bonne : traduire un nom de processus en identifiant de
/// service, pour que les mesures CPU et RSS aillent alimenter le registre.
/// C'est le registre, et lui seul, qui decide ce que la fenetre montre.
/// Combien de fois le detail des fautes n'a pas pu etre lu.
///
/// Voir le commentaire au point de lecture : `try_lock` echoue d'autant plus
/// volontiers que le systeme faute, donc au pire moment. Ce compteur transforme
/// un trou silencieux dans la serie en un fait qu'on peut lire.
static RELEVES_FAUTES_MANQUES: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);

const PROCESSUS_VERS_SERVICE: [(&str, &str); 6] = [
    ("BouchaudBrowserHost", "browser.host"),
    ("RequestServer", "browser.request_server"),
    ("WebContent", "browser.web_content"),
    ("ImageDecoder", "browser.image_decoder"),
    ("WebWorker", "browser.web_worker"),
    ("Compositor", "browser.compositor"),
];

pub fn observe(rows: &[crate::kernel::task::Mesure], window: u64) {
    use crate::kernel::services::{self, registre::Kpi, Etat};
    let root = racine();
    let mut ticks = 0u64;
    let mut rss = 0u64;
    for row in rows {
        if root != 0 && row.resource_group_id == root {
            ticks = ticks.saturating_add(row.ticks);
            rss = rss.saturating_add(row.rss_octets);
        }
    }
    CPU.store(if window == 0 { 0 } else { ticks.saturating_mul(100)/window }, Ordering::Relaxed);
    RSS.store(rss, Ordering::Relaxed);
    SAMPLE_MS.store(crate::kernel::timer::monotonic_ms(), Ordering::Release);

    // LES MESURES REJOIGNENT LE REGISTRE, au lieu de rester ici.
    //
    // Le releve existait deja -- cinq secondes, une seule passe sur les
    // processus. Il alimentait une fenetre qui ne montrait que Ladybird ; il
    // alimente maintenant les noeuds `browser.*` du registre, que la fenetre,
    // la ligne de commande et la boite noire lisent toutes les trois.
    // BOUCHAUD_C27_ARBRE_PAR_PROCESSUS
    //
    // Deux etages, et le second est le seul qui reponde a la question utile.
    //
    // L'etage AGREGE reste : « le navigateur prend-il 40 % ou 400 % ? » est
    // une question legitime et c'est la ligne du role qui y repond.
    //
    // L'etage INSTANCE est nouveau. Trois WebContent dont un sature un coeur
    // et deux dorment donnent EXACTEMENT le meme cumul que trois qui
    // travaillent au tiers -- et le remede n'est pas le meme. Il faut donc
    // une ligne par PID, sous la ligne du role, avec de quoi designer le
    // coupable : son coeur chaud, ses fils executables, ses fautes.
    //
    // Les identifiants d'instance sont `<service>.<pid>` et tiennent dans les
    // trente-deux octets de `Id` : `browser.web_content.4294967295` en fait
    // trente. Le registre en accepte cent vingt-huit ; le navigateur en
    // publie une poignee.
    let mut vus: [u32; INSTANCES_MAX] = [0; INSTANCES_MAX];
    let mut nombre_vus = 0usize;

    for (nom, service) in PROCESSUS_VERS_SERVICE {
        let mut instances = 0u32;
        let mut ticks = 0u64;
        let mut rss = 0u64;
        let mut vss = 0u64;
        let mut pid_unique = 0u32;
        let mut fautes = crate::kernel::fautes::Compte::default();

        for row in rows {
            if root != 0 && row.resource_group_id != root && row.pid != root {
                continue;
            }
            let base = row.nom.rsplit('/').next().unwrap_or(&row.nom);
            let correspond = base == nom || (nom == "BouchaudBrowserHost" && row.pid == root);
            if !correspond {
                continue;
            }
            instances += 1;
            pid_unique = row.pid;
            ticks = ticks.saturating_add(row.ticks);
            rss = rss.saturating_add(row.rss_octets);
            vss = vss.saturating_add(row.vss_octets);
            let compte_du_processus = crate::kernel::task::fautes_du_processus(row.pid);
            if let Some(compte) = compte_du_processus {
                fautes.fusionne(&compte);
            }

            // --- L'INSTANCE ---------------------------------------------
            if nombre_vus < INSTANCES_MAX {
                let mut id = [0u8; 40];
                let longueur = identifiant_instance(&mut id, service, row.pid);
                let Ok(texte) = core::str::from_utf8(&id[..longueur]) else { continue };
                services::declare(texte, service, services::Genre::Processus);

                // LE COEUR CHAUD, et pourquoi il ne se deduit pas du total.
                //
                // Un processus a 100 % reparti sur quatre coeurs et un
                // processus qui sature un seul coeur se lisent pareil dans un
                // pourcentage global. Le second est celui qui fait saccader :
                // c'est un seul fil qui travaille, et aucune machine plus
                // large ne le rendra plus rapide.
                let mut chaud = 0usize;
                let mut chaud_ns = 0u64;
                for (index, ns) in row.cpu_map_ns.iter().enumerate() {
                    if *ns > chaud_ns {
                        chaud_ns = *ns;
                        chaud = index;
                    }
                }
                let dominante = crate::kernel::task::faute_dominante(row.pid)
                    .map(|(categorie, _)| categorie.nom());

                // LA MEME MESURE, SUR LA CONSOLE SERIE.
                //
                // BOUCHAUD_C34_LES_FAUTES_PAR_PHASE
                //
                // Le registre porte deja ces chiffres, mais il se lit dans une
                // fenetre et dans la boite noire. Les bancs, eux, lisent le
                // journal serie -- et c'est la que se trouvent, a cote, les
                // `PERF_EXECVE` du noyau et les etapes horodatees du
                // navigateur. Sans cette ligne, on ne peut pas soustraire :
                // « les vingt-trois secondes avant `main` sont X ms d'image,
                // Y ms de fautes fichier, Z ms de fautes zero » demande que
                // les trois mesures soient dans le MEME journal.
                //
                // Le detail par categorie compte : « fichier » se soigne par
                // la lecture anticipee, « zero » par le dimensionnement des
                // arenes, « attente » par la contention. Un total ne dit
                // lequel des trois grandit.
                // UN RELEVE MANQUANT DOIT SE VOIR.
                //
                // `fautes_par_categorie` prend le livre des fautes par
                // `try_lock` -- et c'est le bon choix : un releve periodique
                // n'a pas a bloquer le chemin de faute. Mais l'echec est
                // SILENCIEUX, et il est d'autant plus probable que le systeme
                // faute beaucoup, c'est-a-dire exactement quand la ligne
                // interesse. Une instrumentation muette au moment ou elle
                // compte ne vaut pas mieux que pas d'instrumentation.
                // BOUCHAUD_C56_LIRE_AVANT_LA_MORT
                //
                // `FAULT_FILE_BREAKDOWN` ne sort qu'a la SORTIE du processus.
                // Or les WebWorker restent vivants : dans le run 35888970521,
                // aucun n'a produit de ligne par PID, et ce sont justement eux
                // le sujet. Seul WebContent en a emis -- et trois fois, donc a
                // chaque sortie de THREAD, pas de processus.
                //
                // Ce releve-ci est un SNAPSHOT en lecture seule du meme livre,
                // pris au rythme du sondeur. Il ne remet rien a zero. Avec
                // l'horloge partagee, il se recoupe avec les `WORKER_ETAPE` et
                // borne donc les intervalles pre-`main` sans avoir a attendre
                // la mort du processus.
                //
                // `user_ms`/`sys_ms` viennent du livre /proc deja en place :
                // `wall - (user + sys)` dit ce qui s'est passe HORS processeur,
                // et c'est la question ouverte des 88,5 s de pid=16.
                if let Some(ph) = crate::kernel::task::phases_fichier_du_processus(row.pid) {
                    let (ph, perdues_global) = ph;
                    if ph.nombre != 0 {
                        let (user_ms, sys_ms, fils_morts) =
                            match crate::kernel::task::proc_processus_cumul(row.pid) {
                                Some(c) => (
                                    c.user_ns / 1_000_000,
                                    c.system_ns / 1_000_000,
                                    c.threads_zombies,
                                ),
                                None => (0, 0, 0),
                            };
                        crate::kernel::dmesg::log_fmt(format_args!(
                            "FAULT_FILE_SNAPSHOT t={} pid={} image={} faults={} \
total_us={} wait_us={} acquire_us={} hit_n={} miss_n={} miss_us={} \
miss_read_us={} direct_us={} mm_us={} map_us={} explained_us={} \
residual_us={} residual_pct={} user_ms={} sys_ms={} fils_morts={} \
lost_samples_global={}",
                            crate::kernel::timer::monotonic_ms(),
                            row.pid,
                            base,
                            ph.nombre,
                            ph.total_ns / 1_000,
                            ph.attente_ns / 1_000,
                            ph.acquire_ns / 1_000,
                            ph.hit_n,
                            ph.miss_n,
                            ph.miss_ns / 1_000,
                            // DONT de miss_us : ne jamais additionner.
                            ph.acquire_backing_ns / 1_000,
                            ph.backing_direct_ns / 1_000,
                            ph.mm_ns / 1_000,
                            ph.map_ns / 1_000,
                            ph.explique_ns() / 1_000,
                            ph.residu_ns() / 1_000,
                            ph.residu_pct(),
                            user_ms,
                            sys_ms,
                            // Combien de threads MORTS ce total comprend.
                            // Voir BOUCHAUD_C69 : sans eux il reculait.
                            fils_morts,
                            // Compteur GLOBAL : pas « ce pid a perdu N ».
                            perdues_global,
                        ));
                    }
                }

                // BOUCHAUD_C22_PTE_OWNER_V22: read-only, one low-volume snapshot
                // every >= 5 s. PTEs, VMAs and RSS counters come from the same
                // mm lock; no page fault, allocation inside guest address space,
                // GC scheduling, threshold or process lifetime modification.
                if base == "WebContent" && row.pid == 20 {
                    static C22_PTE_LAST_MS: AtomicU64 = AtomicU64::new(0);
                    let now = crate::kernel::timer::monotonic_ms();
                    let last = C22_PTE_LAST_MS.load(Ordering::Relaxed);
                    if now.saturating_sub(last) >= 5_000
                        && C22_PTE_LAST_MS.compare_exchange(
                            last, now, Ordering::AcqRel, Ordering::Relaxed
                        ).is_ok()
                    {
                        if let Some(process) = crate::kernel::task::process_by_pid(row.pid) {
                            let (regions, pages, resident) = {
                                let mm = process.mm.lock();
                                (mm.promesses.clone(), mm.space.iter_user_pages(), mm.space.resident_stats())
                            };
                            const TARGETS: [u64; 3] = [
                                0x4040_0000_0000, 0x4440_038d_0000, 0x4440_036d_0000,
                            ];
                            let mut ids = [0u64; 3];
                            let mut sizes = [0u64; 3];
                            for (i, target) in TARGETS.iter().enumerate() {
                                if let Some(region) = regions.iter().find(|r|
                                    r.debut == *target && r.fin > r.debut
                                        && matches!(r.backing, crate::kernel::vma::Backing::Zero)
                                ) {
                                    ids[i] = region.id;
                                    sizes[i] = (region.fin - region.debut) / 4096;
                                }
                            }
                            let mut totals = [0u64; 5];
                            let mut target_pages = [0u64; 3];
                            let page_count = pages.len() as u64;
                            for (addr, pte) in pages {
                                let kind = crate::kernel::vmm::AddressSpace::c22_rss_class_entry(pte);
                                totals[kind] += 1;
                                if kind == 0 {
                                    // Effective VMA ownership is last-overlay-wins.
                                    if let Some(owner) = regions.iter().rev().find(|r|
                                        r.debut <= addr && addr < r.fin
                                    ) {
                                        for i in 0..3 {
                                            if ids[i] != 0 && owner.id == ids[i]
                                                && owner.debut == TARGETS[i]
                                            {
                                                target_pages[i] += 1;
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                            let chosen = target_pages.iter().sum::<u64>();
                            let other_anon = totals[0].saturating_sub(chosen);
                            let exact = page_count == resident.total_pages
                                && totals == [
                                    resident.anonymous_pages, resident.file_private_pages,
                                    resident.shared_pages, resident.device_pages,
                                    resident.untracked_pages
                                ] && chosen <= totals[0];
                            let scan_ms = crate::kernel::timer::monotonic_ms().saturating_sub(now);
                            crate::serial_println!(
                                "[C22:PAGE-OWNER-V22] t={} pid={} rss={} anon={} file={} shared={} device={} other_kind={} a32={} a32id={} a32len={} b2={} b2id={} b2len={} c2={} c2id={} c2len={} other_anon={} exact={} scan_ms={}",
                                now, row.pid, page_count,
                                totals[0], totals[1], totals[2], totals[3], totals[4],
                                target_pages[0], ids[0], sizes[0],
                                target_pages[1], ids[1], sizes[1],
                                target_pages[2], ids[2], sizes[2],
                                other_anon, exact as u8, scan_ms
                            );
                        }
                    }
                }
                let detail = crate::kernel::task::fautes_par_categorie(row.pid);
                if detail.is_none() {
                    RELEVES_FAUTES_MANQUES.fetch_add(1, Ordering::Relaxed);
                }
                // C22: la disponibilite de la comptabilite des fautes
                // ne conditionne pas la disponibilite du RSS. Le livre de
                // fautes utilise try_lock et peut renvoyer None sous charge.
                // Ne pas inventer des fautes=0 : declarer "indisponibles",
                // mais fournir les mesures memoire autonomes.
                if detail.is_none() && matches!(base, "WebContent" | "Compositor" | "ImageDecoder" | "RequestServer") {
                    if base == "WebContent" {
                        if let Some(process) = crate::kernel::task::process_by_pid(row.pid) {
                            let usage = crate::kernel::resource::memory_usage(&process);
                            let vma = { process.mm.lock().promesses.len() };
                            let now = crate::kernel::timer::monotonic_ms();
                            crate::serial_println!(
                                "[PERF-PROC] t={} pid={} image={} rss_kio={} vss_kio={} taches={} fautes=indisponibles",
                                now, row.pid, base, usage.rss / 1024, row.vss_octets / 1024, row.taches
                            );
                            crate::serial_println!(
                                "[C22:RSS] t={} pid={} rss_kio={} anon_kio={} fichier_kio={} partage_kio={} device_kio={} sans_type_kio={} vma={}",
                                now, row.pid, usage.rss / 1024, usage.anonymous / 1024,
                                usage.file_private / 1024, usage.shared / 1024,
                                usage.device / 1024, usage.untracked / 1024, vma
                            );
                        }
                    } else {
                        crate::serial_println!(
                            "[PERF-PROC] t={} pid={} image={} rss_kio={} vss_kio={} taches={} fautes=indisponibles",
                            crate::kernel::timer::monotonic_ms(), row.pid, base,
                            row.rss_octets / 1024, row.vss_octets / 1024, row.taches
                        );
                    }
                }
                if let Some(par_categorie) = detail {
                    use crate::kernel::fautes::Categorie;
                    let c = |categorie: Categorie| par_categorie[categorie.rang()];
                    let zero = c(Categorie::Zero);
                    let fichier = c(Categorie::FichierPrive);
                    let partage = c(Categorie::Partage);
                    let attente = c(Categorie::Attente);
                    let copie = c(Categorie::Copie);
                    let echec = c(Categorie::Echec);
                    let total = compte_du_processus.unwrap_or_default();
                    // BOUCHAUD_PERF_PROC_CPU_V1 : le temps processeur CUMULE
                    // du processus (livre /proc, threads morts compris). Deux
                    // releves donnent sa part d'un coeur ; c'est ce qui separe
                    // « le rendu calcule sans arret » de « il attend quelque
                    // chose » (endurance : rAF ~1 Hz, run 37581515158).
                    let (cpu_user_ms, cpu_sys_ms) = crate::kernel::task::proc_processus_cumul(row.pid)
                        .map(|c| (c.user_ns / 1_000_000, c.system_ns / 1_000_000))
                        .unwrap_or((0, 0));
                    // C22: un meme instantane alimente PERF-PROC et C22:RSS.
                    // Deux mesures MM successives n'etaient pas egales quand les
                    // pages etaient allouees entre les sorties serie; le banc
                    // rendait alors INCONCLUSIF meme si le navigateur vivait.
                    // Aucune modification des allocations ni des seuils.
                    let c22_snapshot = if base == "WebContent" {
                        crate::kernel::task::process_by_pid(row.pid).map(|process| {
                            let usage = crate::kernel::resource::memory_usage(&process);
                            let vma = { process.mm.lock().promesses.len() };
                            (process, usage, vma)
                        })
                    } else {
                        None
                    };
                    let rss_mesure = c22_snapshot.as_ref()
                        .map(|(_, usage, _)| usage.rss)
                        .unwrap_or(row.rss_octets);
                    crate::serial_println!(
                        "[PERF-PROC] t={} pid={} image={} rss_kio={} vss_kio={} taches={} \
fautes={} total_us={} pire_us={} \
zero={}/{}us fichier={}/{}us partage={}/{}us copie={}/{}us attente={}/{}us echec={} \
user_ms={} sys_ms={}",
                        crate::kernel::timer::monotonic_ms(),
                        row.pid,
                        base,
                        rss_mesure / 1024,
                        row.vss_octets / 1024,
                        row.taches,
                        total.nombre,
                        total.total_ns / 1_000,
                        total.pire_ns / 1_000,
                        zero.nombre, zero.total_ns / 1_000,
                        fichier.nombre, fichier.total_ns / 1_000,
                        partage.nombre, partage.total_ns / 1_000,
                        copie.nombre, copie.total_ns / 1_000,
                        attente.nombre, attente.total_ns / 1_000,
                        echec.nombre,
                        cpu_user_ms,
                        cpu_sys_ms,
                    );
                    // BOUCHAUD_C22_RSS_CATEGORIES_DIAG : snapshot en lecture seule
                    // de WebContent, au meme rythme que PERF-PROC. Ne change
                    // aucun seuil, mapping, ni chemin d'allocation.
                    if let Some((process, usage, vma)) = c22_snapshot {
                            crate::serial_println!(
                                "[C22:RSS] t={} pid={} rss_kio={} anon_kio={} fichier_kio={} partage_kio={} device_kio={} sans_type_kio={} vma={}",
                                crate::kernel::timer::monotonic_ms(),
                                row.pid, usage.rss / 1024, usage.anonymous / 1024,
                                usage.file_private / 1024, usage.shared / 1024,
                                usage.device / 1024, usage.untracked / 1024, vma
                            );
                            // Inventaire de VMA anonymes en lecture seule.
                            // Echantillonne toutes les 5 secondes au plus pour
                            // ne pas inonder la console ni perturber le banc.
                            static DERNIER_INVENTAIRE_MS: AtomicU64 = AtomicU64::new(0);
                            let now = crate::kernel::timer::monotonic_ms();
                            let last = DERNIER_INVENTAIRE_MS.load(Ordering::Relaxed);
                            // BOUCHAUD_C22_INVENTAIRE_VMA_SUR_DEMANDE_V1 :
                            // l'inventaire emet UNE ligne serie par VMA
                            // anonyme (des centaines pour WebContent), toutes
                            // les 5 s, dans TOUTE session -- du temps console
                            // pris au navigateur pour un diagnostic que seuls
                            // les scripts forensiques C22 lisent (le verdict lit
                            // `[C22:RSS]`, garde ci-dessus sans condition). Il
                            // reste emis, a l'identique, des que le banc
                            // memoire (`BOUCHAUD_LB_MEMORY_PROOF=1`) ou un
                            // diagnostic explicite (`BOUCHAUD_C22_DIAG_VMA=1`)
                            // le demande.
                            if now.saturating_sub(last) >= 5_000
                                && inventaire_vma_demande()
                                && DERNIER_INVENTAIRE_MS.compare_exchange(
                                    last, now, Ordering::AcqRel, Ordering::Relaxed
                                ).is_ok()
                            {
                                // Copie bornee sous mm, puis journalise APRES
                                // liberation du verrou : jamais de sortie serie
                                // pendant le verrouillage de l'espace memoire.
                                let (total, entrees) = {
                                    let mm = process.mm.lock();
                                    let mut items = alloc::vec::Vec::new();
                                    for vma in mm.promesses.iter() {
                                        if matches!(vma.backing, crate::kernel::vma::Backing::Zero)
                                            && vma.fin > vma.debut
                                        {
                                            items.push((vma.id, vma.debut, vma.fin));
                                        }
                                    }
                                    (mm.promesses.len(), items)
                                };
                                crate::serial_println!(
                                    "[C22:VMA-BEGIN] t={} pid={} total={}",
                                    now, row.pid, total
                                );
                                for (id, debut, fin) in entrees {
                                    crate::serial_println!(
                                        "[C22:VMA] t={} pid={} id={} start={:#x} end={:#x} size_kio={} type=zero",
                                        now, row.pid, id, debut, fin, (fin - debut) / 1024
                                    );
                                }
                                crate::serial_println!("[C22:VMA-END] t={} pid={}", now, row.pid);
                            }
                    }
                    // BOUCHAUD_APPELS_PAR_PROCESSUS_V1 : qui fait tourner sa
                    // boucle d'evenements a vide se voit a ses appels.
                    if let Some(process) = crate::kernel::task::process_by_pid(row.pid) {
                        let top = process.appels.trois_premiers();
                        let nom = |i: usize| crate::kernel::abi::nr::name(top[i].0 as u64);
                        crate::serial_println!(
                            "[PERF-APPELS] t={} pid={} image={} appels={} top={}:{},{}:{},{}:{}",
                            crate::kernel::timer::monotonic_ms(),
                            row.pid,
                            base,
                            process.appels.total.load(Ordering::Relaxed),
                            nom(0), top[0].1, nom(1), top[1].1, nom(2), top[2].1,
                        );
                    }
                }

                services::kpi(
                    texte,
                    Kpi {
                        cpu_pour_mille: Some(if window == 0 {
                            0
                        } else {
                            (row.ticks.saturating_mul(1000) / window) as u32
                        }),
                        rss_octets: Some(row.rss_octets),
                        vss_octets: Some(row.vss_octets),
                        pid: Some(row.pid),
                        ppid: Some(row.ppid),
                        groupe: Some(row.resource_group_id),
                        threads: Some(row.taches),
                        threads_executables: Some(row.runnable_threads),
                        cpu_chaud: if chaud_ns == 0 { None } else { Some(chaud) },
                        cpu_chaud_pour_mille: if window == 0 || chaud_ns == 0 {
                            None
                        } else {
                            Some((chaud_ns.saturating_mul(1000) / window) as u32)
                        },
                        migrations: Some(row.migrations),
                        commutations: Some(row.context_switches),
                        // `None` et non `Some(0)` : le livre des fautes est
                        // borne et il chasse. Un zero affirmerait « ce
                        // processus ne faute pas » la ou le livre ne sait
                        // simplement rien de lui.
                        fautes_nombre: compte_du_processus.map(|c| c.nombre),
                        fautes_total_us: compte_du_processus.map(|c| c.total_ns / 1_000),
                        fautes_pire_us: compte_du_processus.map(|c| c.pire_ns / 1_000),
                        fautes_dominante: dominante,
                        ..Kpi::default()
                    },
                );
                services::etat(texte, Etat::Actif);
                vus[nombre_vus] = row.pid;
                nombre_vus += 1;
            }
        }

        // --- LE ROLE, agrege ------------------------------------------
        if instances > 0 {
            services::kpi(
                service,
                Kpi {
                    cpu_pour_mille: Some(if window == 0 {
                        0
                    } else {
                        (ticks.saturating_mul(1000) / window) as u32
                    }),
                    rss_octets: Some(rss),
                    vss_octets: Some(vss),
                    pid: if instances == 1 { Some(pid_unique) } else { None },
                    instances: Some(instances),
                    fautes_nombre: if fautes.vide() { None } else { Some(fautes.nombre) },
                    fautes_total_us: if fautes.vide() { None } else { Some(fautes.total_ns / 1_000) },
                    fautes_pire_us: if fautes.vide() { None } else { Some(fautes.pire_ns / 1_000) },
                    ..Kpi::default()
                },
            );
            services::etat(service, Etat::Actif);
        } else {
            // ARRETE, ET TOUJOURS DANS L'ARBRE. Un `WebWorker` a la demande
            // doit se lire « arrete », pas disparaitre.
            services::kpi(service, Kpi::default());
            services::etat(service, Etat::Arrete);
        }
    }

    // LES INSTANCES DISPARUES DOIVENT LE DIRE.
    //
    // Un processus qui meurt laisserait sinon sa derniere ligne affichee pour
    // toujours -- 83 % de CPU fige, sur un PID qui n'existe plus. Celles qui
    // n'ont pas ete revues dans cette passe passent a `Arrete` avec des
    // mesures vides ; elles restent dans l'arbre, parce qu'un WebContent qui
    // vient de mourir est exactement ce qu'on cherche apres un plantage.
    services::oublie_instances_absentes(&vus[..nombre_vus]);
}

/// Combien d'instances de processus navigateur la fenetre peut suivre.
///
/// Le registre en accepte cent vingt-huit en tout, systeme et reseau compris.
/// Trente-deux instances de navigateur, c'est deja plus d'onglets que la
/// machine n'en tiendra ; la borne existe pour que la table ne se remplisse
/// jamais au point de faire disparaitre le reste de l'arbre.
const INSTANCES_MAX: usize = 32;

/// Ecrit `<service>.<pid>` dans `sortie` et rend sa longueur.
///
/// Sans `alloc` : ce chemin tourne a chaque releve, et un `String` par
/// processus et par passe serait une allocation par onglet toutes les cinq
/// secondes pour un identifiant qui ne change jamais.
fn identifiant_instance(sortie: &mut [u8; 40], service: &str, pid: u32) -> usize {
    let mut n = 0;
    for octet in service.as_bytes() {
        if n == sortie.len() { return n; }
        sortie[n] = *octet;
        n += 1;
    }
    if n < sortie.len() {
        sortie[n] = b'.';
        n += 1;
    }
    let mut chiffres = [0u8; 10];
    let mut combien = 0;
    let mut reste = pid;
    if reste == 0 {
        chiffres[0] = b'0';
        combien = 1;
    }
    while reste > 0 {
        chiffres[combien] = b'0' + (reste % 10) as u8;
        combien += 1;
        reste /= 10;
    }
    while combien > 0 && n < sortie.len() {
        combien -= 1;
        sortie[n] = chiffres[combien];
        n += 1;
    }
    n
}

/// Prend le releve des processus s'il est temps, et publie l'arbre.
///
/// BOUCHAUD_C27_MESURE_SANS_BUREAU
///
/// Le releve n'etait declenche QUE par la boucle du gestionnaire de fenetres.
/// Sur une machine sans affichage -- la CI, une session serie, l'enregistreur
/// de vol sur la TRIGKEY -- cette boucle ne peint pas, et le releve n'avait
/// tout simplement jamais lieu. La mesure le montre sans ambiguite : sur un
/// demarrage complet en `-display none`, `observe()` a ete appele UNE fois,
/// celle que la commande `services` a provoquee elle-meme.
///
/// Consequence : l'arbre des processus etait vide precisement dans le cas ou
/// l'on diagnostique a distance, c'est-a-dire celui qui compte.
///
/// La cadence reste celle d'avant -- cinq secondes -- et elle est PARTAGEE :
/// `observe()` date chaque passe, et cette fonction ne prend un releve que si
/// personne ne l'a fait depuis. Les compteurs de `mesure_processus` sont
/// differentiels ; deux preneurs non coordonnes se voleraient leurs deltas et
/// afficheraient chacun la moitie du CPU reel.
static PASSES_SONDE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub fn releve_si_du() {
    releve_interne(None)
}

/// BOUCHAUD_POINT_COOPERATIF_V1 : point cooperatif du fil de mesures, nul
/// hors de lui (le diagnostic distant appelle `releve_si_du` tel quel).
#[track_caller]
fn cede(depuis: &mut Option<&mut u64>) {
    if let Some(d) = depuis.as_deref_mut() {
        crate::kernel::task::point_cooperatif(d);
    }
}

fn releve_interne(mut depuis: Option<&mut u64>) {
    const PERIODE_MS: u64 = 5_000;
    let maintenant = crate::kernel::timer::monotonic_ms();
    let dernier = SAMPLE_MS.load(Ordering::Acquire);
    if dernier != 0 && maintenant.saturating_sub(dernier) < PERIODE_MS {
        return;
    }
    let (mesures, total) = crate::kernel::task::mesure_processus();
    cede(&mut depuis);
    observe(&mesures, total);
    cede(&mut depuis);
    // BOUCHAUD_PROFIL_RIP_V1 : ou les fils passent leur temps, a chaque passe.
    crate::kernel::task::publie_profil_rip_avec(&mut || cede(&mut depuis));
    cede(&mut depuis);

    // BOUCHAUD_C68_LES_SONDES_ETAIENT_AU_MAUVAIS_ENDROIT
    //
    // Ces trois lignes etaient emises depuis `PROCESS_EXIT`. Sur le banc
    // local elles sortaient ; au run 35948934416 le bloc de preuves a rendu
    // « une famille absente n'a pas ete emise par ce noyau » pour les trois,
    // parce que sous Ladybird AUCUN service ne meurt pendant la fenetre
    // mesuree. Une sonde accrochee a la mort ne mesure rien d'un processus
    // vivant, et c'est exactement le processus qu'on cherche a expliquer.
    //
    // Elles partent donc de l'echantillonneur, comme `FAULT_FILE_SNAPSHOT`
    // qui, lui, est bien sorti.
    //
    // CADENCE : une fois par minute, pas une fois par passe. L'echantillonneur
    // tourne toutes les cinq secondes ; sur un smoke de trois cent quarante
    // secondes, publier a chaque passe noierait le bloc de preuves sous huit
    // cents lignes. Ces compteurs sont CUMULATIFS -- un releve par minute
    // suffit a voir la pente, et le dernier porte le total.
    const PASSES_PAR_SONDE: u64 = 12;
    let passe = PASSES_SONDE.fetch_add(1, Ordering::Relaxed);
    if passe % PASSES_PAR_SONDE == 0 {
    let (replie_user, replie_noyau) = crate::kernel::task::proc_cpu_compteurs();
    crate::kernel::dmesg::log_fmt(format_args!(
        "CPU_CUMUL scope=global t={} replie_user_ms={} replie_noyau_ms={}",
        maintenant,
        replie_user / 1_000_000,
        replie_noyau / 1_000_000,
    ));
    cede(&mut depuis);
    let (bal_appels, bal_entrees, bal_ns, bal_pire, bal_candidats) =
        crate::kernel::clean_page_cache::balayage_stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "CACHE_BALAYAGE scope=global t={} appels={} entrees_parcourues={} \
total_us={} pire_us={} candidats_suffisants={}",
        maintenant, bal_appels, bal_entrees, bal_ns / 1_000, bal_pire / 1_000, bal_candidats,
    ));
    // BOUCHAUD_DIAG_LIGNE_PAR_LIGNE_V1 : une ligne par segment. Trois lignes
    // d'un seul tenant tenaient le coeur 17-19 ms sous KVM (`[POINTS-COOP]
    // site=services.rs:584`, runs 39479633757 et 39479638849).
    cede(&mut depuis);
    let (evites, en_table, recuperees) =
        crate::kernel::clean_page_cache::balayage_temoins();
    crate::kernel::dmesg::log_fmt(format_args!(
        "CACHE_BALAYAGE_TEMOINS scope=global evites={} entrees={} recuperees={}",
        evites, en_table, recuperees,
    ));
    cede(&mut depuis);
    let (yields, pire_chaine, reprises, chaines) = crate::kernel::task::fault_retry_cumul();
    crate::kernel::dmesg::log_fmt(format_args!(
        "FAULT_REPRISE scope=global t={} yields={} pire_chaine={} reprises={} chaines={}",
        maintenant, yields, pire_chaine, reprises, chaines,
    ));
    cede(&mut depuis);
    crate::kernel::task::publie_syscall_top_avec(8, &mut || cede(&mut depuis));
    cede(&mut depuis);
    // Qui lit le disque, et ce que coute l'attente du controleur. Meme
    // cadence : compteurs cumulatifs, un releve par minute.
    crate::fs::backing_attrib::publie(maintenant);
    cede(&mut depuis);
    crate::drivers::ata::publie_controleur(maintenant);
    // Le pire segment sans point cooperatif depuis le releve precedent.
    let (pire_segment, site, cessions) = crate::kernel::task::releve_points_cooperatifs();
    let site = if site == 0 {
        alloc::string::String::from("-")
    } else {
        // SAFETY : `site` vient d'un `&'static Location` (`point_cooperatif`).
        let l = unsafe { &*(site as usize as *const core::panic::Location<'static>) };
        alloc::format!("{}:{}", l.file(), l.line())
    };
    crate::serial_println!(
        "[POINTS-COOP] pire_segment_us={} site={} cessions={}",
        pire_segment / 1000, site, cessions,
    );
    cede(&mut depuis);
    }

    // LES DEUX CALCULS DE `/proc/stat`, COTE A COTE.
    //
    // BOUCHAUD_C29_PROC_STAT_CUMULATIF
    //
    // Sans cette ligne, « le total ne recule pas » et « le total est juste »
    // se confondent. Le defaut ne se demontre pas en guettant une baisse : la
    // croissance des autres taches la masque, et vingt echantillons
    // consecutifs peuvent rester monotones sans rien prouver.
    //
    //   cumulatif      ce que `/proc/stat` publie, alimente a l'imputation
    //   somme_vivants  ce qu'il publiait : la somme des taches encore en vie
    //   temps_mort     ce que la seconde a deja perdu, a la nanoseconde
    //
    // `temps_mort` non nul veut dire que le second calcul ment deja.
    //
    // AUCUN point cooperatif d'ici a la fin : ces valeurs se comparent entre
    // elles et doivent etre lues d'un seul tenant.
    let (vivants_user, vivants_sys) = crate::kernel::task::proc_cpu_somme_vivants();
    let (compteurs_user, compteurs_sys) = crate::kernel::task::proc_cpu_compteurs();
    // LES DEUX FACONS DE QUITTER LA SOMME DES VIVANTS, LUES ET NON PHOTOGRAPHIEES.
    let (zombies_ns, zombies, vivantes) = crate::kernel::task::proc_cpu_zombies();
    let recycle = crate::kernel::task::proc_temps_recycle_ns();
    // L'ECART, ET CE QU'IL RESTE QUAND ON A NOMME SES CAUSES.
    //
    // BOUCHAUD_C33_L_ECART_INEXPLIQUE
    //
    // Mesure precedente : `temps_mort_ms=18` pour un ecart de 1113 ms. Dix-huit
    // millisecondes sur mille cent treize -- un virgule six pour cent. Publier
    // l'ecart sans publier ce qui en reste inexplique laissait croire qu'il
    // etait compris.
    //
    // `residu` est la partie que NI la mort NI le recyclage n'expliquent. Tant
    // qu'il n'est pas petit, une troisieme sortie de l'ensemble des vivants
    // existe et n'a pas ete trouvee ; le banc echoue dessus plutot que de la
    // taire.
    let ecart = compteurs_user
        .saturating_add(compteurs_sys)
        .saturating_sub(vivants_user.saturating_add(vivants_sys));
    let residu = ecart.saturating_sub(zombies_ns.saturating_add(recycle));
    let c = crate::kernel::task::proc_cpu_cumul();
    // TROIS VALEURS INDEPENDANTES : voir `proc_cpu_compteurs`.
    //
    //   publie          ce que `/proc/stat` rend reellement
    //   cumulatif       ce que les compteurs persistants disent
    //   somme_vivants   ce que rendrait la somme des taches en vie
    //
    // `publie` doit suivre `cumulatif`. S'il suit `somme_vivants`, le temps
    // des taches mortes est perdu -- et la comparaison le dit, meme si
    // `proc_cpu_cumul` a ete ramene au calcul d'avant.
    crate::serial_println!(
        "[PROC-STAT] publie_user_ms={} publie_sys_ms={} \
cumulatif_user_ms={} cumulatif_sys_ms={} \
somme_vivants_user_ms={} somme_vivants_sys_ms={} \
zombies_ms={} temps_recycle_ms={} ecart_ms={} residu_ms={}",
        c.user_ns / 1_000_000,
        c.system_ns / 1_000_000,
        compteurs_user / 1_000_000,
        compteurs_sys / 1_000_000,
        vivants_user / 1_000_000,
        vivants_sys / 1_000_000,
        zombies_ns / 1_000_000,
        recycle / 1_000_000,
        ecart / 1_000_000,
        residu / 1_000_000,
    );
    crate::serial_println!(
        "[PROC-STAT] zombies={} vivantes={} releves_fautes_manques={} processus_crees={} processus_detruits={}",
        zombies,
        vivantes,
        RELEVES_FAUTES_MANQUES.load(Ordering::Relaxed),
        crate::kernel::task::processus_crees_detruits().0,
        crate::kernel::task::processus_crees_detruits().1,
    );
    // Audit du 25/11 (chantiers C, D, B) : ce que le cycle de vie des
    // processus a rendu ou evite, une ligne a part pour ne deplacer aucun
    // champ des lignes que les bancs analysent deja.
    {
        let (vf_crees, vf_exec, vf_sortie, vf_attente_ns, vf_pire_ns) = crate::kernel::task::vfork_stats();
        let (rendus, pages_rendues, gardes) = crate::kernel::task::espaces_rendus_stats();
        let (oom_victimes, oom_abandons, oom_attentes) = crate::kernel::task::oom_stats();
        // Le releve est aussi l'occasion de rendre les espaces de morts dont
        // plus aucun coeur ne tient le CR3 (BOUCHAUD_ESPACE_RENDU_A_LA_MORT_V1).
        crate::kernel::task::vide_quarantaine();
        crate::serial_println!(
            "[PROC-CYCLE] vfork={} vfork_execve={} vfork_sortie={} vfork_attente_ms={} vfork_pire_ms={} \
espaces_rendus_a_la_mort={} pages_rendues_a_la_mort={} espaces_gardes_empruntes={} \
orphelins_recoltes={} oom_victimes={} oom_abandons={} oom_attentes={} quarantaine={} barrieres_cr3={}",
            vf_crees, vf_exec, vf_sortie, vf_attente_ns / 1_000_000, vf_pire_ns / 1_000_000,
            rendus, pages_rendues, gardes,
            crate::kernel::task::orphelins_recoltes(),
            oom_victimes, oom_abandons, oom_attentes,
            crate::kernel::task::quarantaine_len(),
            crate::kernel::vmm::barrieres_cr3(),
        );
        // BOUCHAUD_COW_V1 / BOUCHAUD_PAGE_ZERO_V1.
        let (partagees, partages, exclusives, copies, promotions, echecs) = crate::kernel::vmm::cow_stats();
        let (zero_projetees, zero_materialisees) = crate::kernel::vmm::page_zero_stats();
        crate::serial_println!(
            "[MEM-COW] frames_partagees={} partages={} redevenues_exclusives={} copies={} promotions={} \
echecs_allocation={} zero_projetees={} zero_materialisees={} invalidations_migrees={} invalidations_migrees_exposees={}",
            partagees, partages, exclusives, copies, promotions, echecs, zero_projetees, zero_materialisees,
            crate::kernel::vmm::invalidations_migrees().0, crate::kernel::vmm::invalidations_migrees().1,
        );
    }
    let (fenetre_preempt, fenetre_verrou) = crate::kernel::scheduler::preempt::fenetres_migrees();
    crate::serial_println!(
        "[PROC-STAT] fenetre_migree preempt={} verrou={} lectures_porteuses={}",
        fenetre_preempt,
        fenetre_verrou,
        crate::kernel::task::lectures_porteuses(),
    );
    // BOUCHAUD_CR3_MEME_ESPACE_V1 : commutations et chargements de CR3
    // (utilisateur ecrits, evites ; noyau), cumules depuis le demarrage.
    crate::serial_println!(
        "[PROC-STAT] commutations={} espaces_gardes={} cr3_ecrits={} cr3_evites={} cr3_noyau={} cr3_noyau_evites={}",
        crate::kernel::task::context_switches(),
        crate::kernel::vmm::ESPACES_GARDES.load(Ordering::Relaxed),
        crate::kernel::vmm::CR3_ECRITS.load(Ordering::Relaxed),
        crate::kernel::vmm::CR3_EVITES.load(Ordering::Relaxed),
        crate::kernel::vmm::CR3_NOYAU.load(Ordering::Relaxed),
        crate::kernel::vmm::CR3_NOYAU_EVITES.load(Ordering::Relaxed),
    );
    let (depassements, pire) = crate::kernel::task::proc_depassements();
    let invariants = crate::kernel::task::invariants_compta();
    crate::serial_println!(
        "[PROC-STAT] capacite_ms={} occupe_ms={} depassements={} pire_depassement_ms={} compta_relues={} replis_apic={} ticks_ms={} mono_ms={} index_coeur={} \
tranches_gonflees={} pire_gonflement_us={} chevauchements={} pire_chevauchement_us={} \
chevauchement_site={} chevauchement_tid={} rearmes_deja_armes={}",
        (crate::kernel::timer::monotonic_ns() / 1_000_000)
            .saturating_mul(c.online as u64),
        (c.user_ns.saturating_add(c.system_ns)) / 1_000_000,
        depassements,
        pire / 1_000_000,
        crate::kernel::task::lectures_compta_relues(),
        crate::arch::x86_64::usermode::replis_apic(),
        // BOUCHAUD_CYCLES_PAR_MS_DU_TSC_V1 : les delais comptes en ticks
        // d'IRQ0 (alarmes, rythme des trames, delais TCP) contre l'horloge
        // monotone, sur toute la session et pas seulement au demarrage.
        crate::kernel::timer::ticks().saturating_mul(1000) / crate::kernel::timer::TICKS_PER_SECOND,
        crate::kernel::timer::monotonic_ms(),
        // BOUCHAUD_CPU_INDEX_TSC_AUX_V1 : d'ou vient l'identite du coeur.
        crate::arch::x86_64::usermode::source_index_coeur(),
        // BOUCHAUD_COMPTA_INVARIANTS_TRANCHE_V1
        invariants[0], invariants[1] / 1000, invariants[2], invariants[3] / 1000,
        // BOUCHAUD_COMPTA_REARME_EN_SECTION_V1 : qui a arme le pire
        // chevauchement, et les rearmements apres idle evites.
        match invariants[4] {
            crate::kernel::task::ARMEMENT_ELECTION => "election",
            crate::kernel::task::ARMEMENT_APRES_IDLE => "apres_idle",
            _ => "-",
        },
        invariants[5], invariants[6],
    );
}

// BOUCHAUD_V13_SERVICES_SAMPLER_DEDIE
// Le releve des processus n'appartient ni au rendu ni au pilote USB.
// Ce petit fil generique le rend disponible en GUI, en headless et dans la
// blackbox, sans faire dependre l'observabilite du lifecycle xHCI.
static FIL_MESURES_PROCESSUS: AtomicU8 = AtomicU8::new(0);

fn fil_mesures_processus() -> ! {
    crate::kernel::task::si_panique(fil_mesures_processus);
    loop {
        // BOUCHAUD_POINT_COOPERATIF_V1 : ce fil ne garde pas le coeur d'un
        // seul tenant pendant tout son releve.
        let mut depuis = crate::kernel::timer::monotonic_ns();
        crate::drivers::amd::telemetrie::releve();
        crate::kernel::system_metrics::publish_serial();
        crate::kernel::diagnostic::veille();
        releve_interne(Some(&mut depuis));
        crate::kernel::task::point_cooperatif(&mut depuis);
        // P18_SERVICE_GUARDIAN_V1: deux observateurs se couvrent mutuellement.
        crate::kernel::services::gardien::tour();
        crate::kernel::task::point_cooperatif(&mut depuis);
        // BOUCHAUD_C72_CHECKPOINT_FAIL_SAFE
        //
        // Ce fil-ci et pas un autre : ni le compositeur, ni le reseau, ni le
        // pilote USB ne doivent porter la persistance du diagnostic. La
        // fonction se borne elle-meme et rend la main immediatement sans
        // support.
        crate::kernel::blackbox::checkpoint_si_du();
        // Un lecteur ferme de force ne doit pas laisser le son tourner en boucle.
        crate::drivers::hda::entretien();
        // La fonction elle-meme borne la vraie mesure a une fois / 5 s.
        // 100 ms ne sert qu'a ne pas retarder le premier echantillon.
        crate::kernel::task::sleep_ticks(100);
    }
}

// P18_SERVICE_GUARDIAN_V1
pub fn fil_mesures_termine() {
    FIL_MESURES_PROCESSUS.store(0, Ordering::Release);
}
pub fn demarre_fil_mesures_processus() -> bool {
    if FIL_MESURES_PROCESSUS
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return true;
    }
    if crate::kernel::task::spawn_noyau_priorite(
        fil_mesures_processus,
        "services-metrics",
        crate::kernel::task::Priorite::Normale,
    ) {
        crate::serial_println!("BOUCHAUD_SERVICES_METRICS_FIL_LANCE periode_ms=5000");
        true
    } else {
        FIL_MESURES_PROCESSUS.store(0, Ordering::Release);
        crate::serial_println!("BOUCHAUD_SERVICES_METRICS_FIL_REFUSE");
        false
    }
}

pub fn usage() -> (u64, u64, u64) {
    let sample = SAMPLE_MS.load(Ordering::Acquire);
    (CPU.load(Ordering::Relaxed), RSS.load(Ordering::Relaxed), sample)
}

/// BOUCHAUD_C22_INVENTAIRE_VMA_SUR_DEMANDE_V1 : l'inventaire `[C22:VMA]` est-il
/// demande (banc memoire C22 ou diagnostic explicite) ?
fn inventaire_vma_demande() -> bool {
    crate::shell::exported().iter().any(|e| {
        e == "BOUCHAUD_LB_MEMORY_PROOF=1" || e == "BOUCHAUD_C22_DIAG_VMA=1"
    })
}
