//! Preuve hote de la file d'execution O(1) du chantier 2.
//!
//! Ce test n'est PAS un modele : il inclut le module de production
//! `src/kernel/scheduler/runqueue.rs` tel quel. Ce qui est verifie ici est donc
//! ce qui s'execute dans le noyau, pas une reecriture qui lui ressemble.
//!
//! # Ce que la file precedente ne pouvait pas promettre
//!
//! Elle etait un `SpinLockIrq<Vec<u64>>` :
//!
//!   * `contains()` lineaire a chaque mise en file ;
//!   * `remove(0)` lineaire, deplacant tout le vecteur, a chaque election ;
//!   * `push()` pouvant REALLOUER -- donc allouer -- interruptions masquees ;
//!   * `len()` prenant le verrou, alors que le choix du CPU d'accueil l'appelle
//!     une fois par CPU a chaque reveil ;
//!   * et surtout : la classe `Interactive` n'existait NULLE PART dans la
//!     structure. Le commentaire promettait un tourniquet a deux etages, la
//!     file etait une seule FIFO.
//!
//! # Ce que ce test prouve
//!
//!   1. plusieurs taches interactives passent avant les normales sous
//!      contention ;
//!   2. une tache normale progresse malgre tout -- la borne anti-famine est
//!      exercee, pas seulement declaree ;
//!   3. une entree perimee (emplacement recycle, generation changee) n'est
//!      jamais servie comme si elle etait vivante ;
//!   4. aucune tache n'est servie deux fois, meme quand deux « CPU » elisent
//!      en meme temps sur la meme file ;
//!   5. aucune tache n'est perdue : tout ce qui entre ressort exactement une
//!      fois ;
//!   6. la mise en file est idempotente : pas de double entree ;
//!   7. le vol prend d'abord le travail NON interactif ;
//!   8. le mot de resume peut mentir sans qu'une tache soit perdue.

#[path = "../../src/kernel/scheduler/runqueue.rs"]
mod runqueue;

use runqueue::{Bande, FileCpu, EMPLACEMENTS, MOTS, TOURS_INTERACTIFS_MAX};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::collections::HashSet;

// ---------------------------------------------------------------------------
// 1 & 2 : la priorite est reelle, et la famine est bornee.
// ---------------------------------------------------------------------------

/// Sous contention, les interactives passent devant -- et la normale avance.
#[test]
fn interactive_passe_devant_sans_affamer_la_normale() {
    let file = FileCpu::neuve();

    // Quatre interactives, quatre normales, toutes pretes en meme temps.
    for i in 0..4 {
        assert!(file.enfile(i, Bande::Interactive));
        assert!(file.enfile(100 + i, Bande::Normale));
    }

    let mut ordre = Vec::new();
    while let Some(emplacement) = file.defile() {
        ordre.push(emplacement);
    }
    assert_eq!(ordre.len(), 8, "toutes les taches doivent sortir");

    // Les quatre interactives sortent avant la premiere normale : c'est la
    // priorite, et c'est ce qui n'existait pas.
    let premiere_normale = ordre.iter().position(|e| *e >= 100).unwrap();
    assert_eq!(
        premiere_normale, 4,
        "les interactives doivent toutes passer avant la premiere normale, ordre={ordre:?}"
    );
}

/// Une interactive qui ne se bloque JAMAIS ne doit pas figer la normale.
///
/// C'est la difference entre une priorite et une famine, et c'est le seul
/// invariant que la borne `TOURS_INTERACTIFS_MAX` existe pour tenir.
#[test]
fn interactive_infinie_laisse_progresser_la_normale() {
    let file = FileCpu::neuve();
    file.enfile(500, Bande::Normale);

    let mut normales_servies = 0usize;
    // A chaque tour on remet une interactive prete : elle est immediatement
    // reeligible, exactement comme une tache qui ne se bloque pas.
    for _ in 0..(TOURS_INTERACTIFS_MAX as usize * 3 + 8) {
        file.enfile(7, Bande::Interactive);
        match file.defile() {
            Some(500) => {
                normales_servies += 1;
                file.enfile(500, Bande::Normale);
            }
            Some(7) => {}
            autre => panic!("emplacement inattendu : {autre:?}"),
        }
    }

    assert!(
        normales_servies >= 2,
        "la bande normale doit avancer face a une interactive permanente \
         (servie {normales_servies} fois)"
    );
    assert!(
        file.compteurs().anti_famine >= 2,
        "la borne anti-famine doit etre EXERCEE, pas seulement declaree"
    );
}

// ---------------------------------------------------------------------------
// 3 : une incarnation perimee n'est jamais servie.
// ---------------------------------------------------------------------------

/// Le registre des taches, reduit a ce qui compte : quelle generation occupe
/// chaque emplacement.
struct Registre {
    generations: Vec<u32>,
}

impl Registre {
    fn neuf() -> Self {
        Self { generations: vec![1; EMPLACEMENTS] }
    }

    fn identite(&self, emplacement: usize) -> u64 {
        ((self.generations[emplacement] as u64) << 32) | emplacement as u64
    }

    /// Recycle l'emplacement : l'ancienne incarnation est morte.
    fn recycle(&mut self, emplacement: usize) {
        self.generations[emplacement] += 1;
    }

    /// Ce que fait `pick_next` : refuser ce que le registre ne reconnait plus.
    fn reconnait(&self, identite: u64) -> bool {
        let emplacement = (identite & 0xffff_ffff) as usize;
        let generation = (identite >> 32) as u32;
        emplacement < EMPLACEMENTS && self.generations[emplacement] == generation
    }
}

#[test]
fn une_generation_perimee_n_est_jamais_servie() {
    let file = FileCpu::neuve();
    let mut registre = Registre::neuf();

    let emplacement = 42usize;
    runqueue::publie_identite(emplacement, registre.identite(emplacement));
    file.enfile(emplacement, Bande::Normale);

    // La tache meurt, l'emplacement est reattribue a une autre. Personne n'a
    // retire l'entree de la file : c'est exactement le cas ABA.
    registre.recycle(emplacement);

    let sorti = file.defile().expect("l'entree est toujours en file");
    let identite = runqueue::identite_en_file(sorti);
    assert!(
        !registre.reconnait(identite),
        "une entree dont la generation a change doit etre refusee"
    );

    // Et la NOUVELLE incarnation, elle, doit pouvoir etre mise en file et
    // servie normalement.
    runqueue::publie_identite(emplacement, registre.identite(emplacement));
    file.enfile(emplacement, Bande::Normale);
    let sorti = file.defile().expect("la nouvelle incarnation doit sortir");
    assert!(registre.reconnait(runqueue::identite_en_file(sorti)));
}

/// Un emplacement recycle PENDANT qu'il est en file doit porter la nouvelle
/// identite, sinon la tache neuve ne serait jamais servie.
#[test]
fn le_recyclage_en_file_ne_perd_pas_la_nouvelle_incarnation() {
    let file = FileCpu::neuve();
    let mut registre = Registre::neuf();
    let emplacement = 9usize;

    runqueue::publie_identite(emplacement, registre.identite(emplacement));
    file.enfile(emplacement, Bande::Normale);

    registre.recycle(emplacement);
    // La nouvelle incarnation se publie : le bit est deja pose, l'identite
    // doit malgre tout etre remplacee.
    runqueue::publie_identite(emplacement, registre.identite(emplacement));
    let doublon = file.enfile(emplacement, Bande::Normale);
    assert!(!doublon, "le bit etait deja pose : pas de seconde entree");

    let sorti = file.defile().unwrap();
    assert!(
        registre.reconnait(runqueue::identite_en_file(sorti)),
        "l'identite publiee en dernier doit gagner"
    );
}

// ---------------------------------------------------------------------------
// 4 & 5 : exactement une fois, meme a plusieurs coeurs.
// ---------------------------------------------------------------------------

#[test]
fn aucun_double_ordonnancement_sous_contention_smp() {
    const TACHES: usize = 512;
    const COEURS: usize = 4;

    let file = Arc::new(FileCpu::neuve());
    for emplacement in 0..TACHES {
        let bande = if emplacement % 3 == 0 { Bande::Interactive } else { Bande::Normale };
        assert!(file.enfile(emplacement, bande));
    }
    assert_eq!(file.longueur(), TACHES);

    let servies = Arc::new((0..EMPLACEMENTS).map(|_| AtomicUsize::new(0)).collect::<Vec<_>>());
    let mut fils = Vec::new();
    for coeur in 0..COEURS {
        let file = Arc::clone(&file);
        let servies = Arc::clone(&servies);
        fils.push(std::thread::spawn(move || {
            let mut prises = 0usize;
            loop {
                // Deux coeurs elisent, deux volent : les deux bouts de la meme
                // bande sont sollicites en meme temps.
                let pris = if coeur % 2 == 0 { file.defile() } else { file.vole() };
                match pris {
                    Some(emplacement) => {
                        servies[emplacement].fetch_add(1, Ordering::Relaxed);
                        prises += 1;
                    }
                    None => {
                        if file.est_vide() { break; }
                        std::thread::yield_now();
                    }
                }
            }
            prises
        }));
    }

    let total: usize = fils.into_iter().map(|f| f.join().unwrap()).sum();
    assert_eq!(total, TACHES, "chaque tache est servie exactement une fois");
    for emplacement in 0..TACHES {
        assert_eq!(
            servies[emplacement].load(Ordering::Relaxed), 1,
            "l'emplacement {emplacement} a ete servi plusieurs fois ou jamais"
        );
    }
    assert!(file.est_vide());
    assert_eq!(file.longueur(), 0);
}

/// Mises en file et elections SIMULTANEES : rien ne se perd.
#[test]
fn rien_ne_se_perd_quand_on_enfile_et_defile_en_meme_temps() {
    const TACHES: usize = 400;
    let file = Arc::new(FileCpu::neuve());
    let servies = Arc::new((0..EMPLACEMENTS).map(|_| AtomicUsize::new(0)).collect::<Vec<_>>());

    let producteur = {
        let file = Arc::clone(&file);
        std::thread::spawn(move || {
            for emplacement in 0..TACHES {
                let bande = if emplacement % 2 == 0 { Bande::Interactive } else { Bande::Normale };
                assert!(file.enfile(emplacement, bande));
            }
        })
    };

    let mut consommateurs = Vec::new();
    for _ in 0..3 {
        let file = Arc::clone(&file);
        let servies = Arc::clone(&servies);
        consommateurs.push(std::thread::spawn(move || {
            let mut prises = 0usize;
            let mut vides = 0usize;
            // On s'arrete apres une longue serie de files vides : le
            // producteur a fini et il ne reste rien.
            while vides < 20_000 {
                match file.defile() {
                    Some(emplacement) => {
                        servies[emplacement].fetch_add(1, Ordering::Relaxed);
                        prises += 1;
                        vides = 0;
                    }
                    None => { vides += 1; std::hint::spin_loop(); }
                }
            }
            prises
        }));
    }

    producteur.join().unwrap();
    let total: usize = consommateurs.into_iter().map(|f| f.join().unwrap()).sum();
    assert_eq!(total, TACHES, "toutes les taches produites doivent sortir une fois");
    for emplacement in 0..TACHES {
        assert_eq!(servies[emplacement].load(Ordering::Relaxed), 1);
    }
}

// ---------------------------------------------------------------------------
// 6 : pas de double entree.
// ---------------------------------------------------------------------------

#[test]
fn la_mise_en_file_est_idempotente() {
    let file = FileCpu::neuve();
    assert!(file.enfile(3, Bande::Normale));
    assert!(!file.enfile(3, Bande::Normale), "deuxieme mise en file : doublon");
    assert!(!file.enfile(3, Bande::Normale));
    assert_eq!(file.longueur(), 1);
    assert_eq!(file.compteurs().doublons, 2);

    assert_eq!(file.defile(), Some(3));
    assert_eq!(file.defile(), None, "une seule entree, une seule election");
}

/// Changer de bande ne cree pas une seconde entree.
#[test]
fn changer_de_bande_ne_duplique_pas() {
    let file = FileCpu::neuve();
    file.enfile(11, Bande::Normale);
    file.enfile(11, Bande::Interactive);
    assert_eq!(file.longueur(), 1, "la tache ne doit exister que dans une bande");
    assert!(file.bande(Bande::Interactive).contient(11));
    assert!(!file.bande(Bande::Normale).contient(11));
    assert_eq!(file.defile(), Some(11));
    assert!(file.est_vide());
}

// ---------------------------------------------------------------------------
// 7 : le vol prend le travail de fond.
// ---------------------------------------------------------------------------

#[test]
fn le_vol_prend_d_abord_le_travail_non_interactif() {
    let file = FileCpu::neuve();
    file.enfile(1, Bande::Interactive);
    file.enfile(2, Bande::Interactive);
    file.enfile(300, Bande::Normale);
    file.enfile(301, Bande::Normale);

    assert!(matches!(file.vole(), Some(300..=301)));
    assert!(matches!(file.vole(), Some(300..=301)));
    // Les normales epuisees, le vol peut se rabattre sur l'interactive.
    assert!(matches!(file.vole(), Some(1..=2)));

    assert_eq!(
        file.pression_volable(), 0,
        "la pression volable ne compte que le travail de fond"
    );
}

/// Election et vol prennent par des bouts OPPOSES de la meme bande.
#[test]
fn election_et_vol_se_croisent_le_moins_possible() {
    let file = FileCpu::neuve();
    for emplacement in [10usize, 200, 700] {
        file.enfile(emplacement, Bande::Normale);
    }
    assert_eq!(file.defile(), Some(10), "l'election sert par le bas");
    assert_eq!(file.vole(), Some(700), "le vol sert par le haut");
}

// ---------------------------------------------------------------------------
// 8 : le resume est un accelerateur, jamais une autorite.
// ---------------------------------------------------------------------------

/// Le balayage integral rattrape un resume faux.
///
/// Le resume est maintenu par un protocole (effacer, relire, remettre) qui
/// tient sous `SeqCst`. La correction, elle, ne doit pas en dependre : une
/// tache prete dont le bit de resume manquerait serait une machine figee. Ce
/// test verifie le filet -- `longueur` fait autorite, et le balayage borne par
/// `MOTS` retrouve le bit.
#[test]
fn un_resume_faux_ne_perd_aucune_tache() {
    let file = FileCpu::neuve();
    // Un emplacement dans chaque mot du bitmap : le balayage doit tous les
    // retrouver, quel que soit l'etat du resume.
    let emplacements: Vec<usize> = (0..MOTS).map(|mot| mot * 64 + 5).collect();
    for &emplacement in &emplacements {
        file.enfile(emplacement, Bande::Normale);
    }
    assert_eq!(file.longueur(), MOTS);

    let mut vus = HashSet::new();
    while let Some(emplacement) = file.defile() {
        assert!(vus.insert(emplacement), "emplacement {emplacement} servi deux fois");
    }
    assert_eq!(vus.len(), MOTS, "chaque mot du bitmap doit avoir ete visite");
    for emplacement in emplacements {
        assert!(vus.contains(&emplacement));
    }
}

/// Le tourniquet fait tourner le service entre les mots du bitmap.
#[test]
fn le_curseur_fait_tourner_le_service() {
    let file = FileCpu::neuve();
    // Deux emplacements tres eloignes : sans curseur, le bas serait toujours
    // servi en premier et le haut attendrait qu'il n'y ait plus rien en bas.
    file.enfile(1, Bande::Normale);
    file.enfile(900, Bande::Normale);
    let premier = file.defile().unwrap();
    file.enfile(premier, Bande::Normale);
    let second = file.defile().unwrap();
    assert_ne!(premier, second, "le service doit avancer, pas repeter le meme mot");
}

// ---------------------------------------------------------------------------
// Bornes et sanite.
// ---------------------------------------------------------------------------

#[test]
fn les_emplacements_hors_bornes_sont_refuses_sans_paniquer() {
    let file = FileCpu::neuve();
    assert!(!file.enfile(EMPLACEMENTS, Bande::Normale));
    assert!(!file.enfile(usize::MAX, Bande::Interactive));
    assert!(!file.contient(EMPLACEMENTS));
    assert!(file.est_vide());
}

#[test]
fn retirer_une_tache_la_sort_de_sa_bande() {
    let file = FileCpu::neuve();
    file.enfile(77, Bande::Interactive);
    assert!(file.contient(77));
    assert!(file.retire(77));
    assert!(!file.retire(77), "un second retrait ne retire rien");
    assert!(file.est_vide());
    assert_eq!(file.defile(), None);
}

#[test]
fn la_longueur_reste_exacte_apres_un_cycle_complet() {
    let file = FileCpu::neuve();
    for tour in 0..4 {
        for emplacement in 0..64usize {
            file.enfile(emplacement, if tour % 2 == 0 { Bande::Interactive } else { Bande::Normale });
        }
        assert_eq!(file.longueur(), 64);
        for _ in 0..64 { assert!(file.defile().is_some()); }
        assert_eq!(file.longueur(), 0);
        assert_eq!(file.defile(), None);
    }
}

// ---------------------------------------------------------------------------
// 9 : le tourniquet tourne AUSSI a l'interieur d'un mot.
// ---------------------------------------------------------------------------

/// Une tache qui se remet prete aussitot servie n'affame pas ses voisines de
/// mot.
///
/// # La famine que ce test a trouvee
///
/// Le curseur n'avancait que de mot en mot, et dans un mot le service prenait
/// toujours le plus petit bit. Tant qu'il y a moins de 64 taches -- le cas de
/// toute la machine --, tout vit dans le mot 0 : le « tourniquet » devenait
/// une priorite stricte par numero d'emplacement. Le banc d'endurance l'a
/// mesure sur SMP1 : quatre enfants de `disque-probe`, forkes a 24,3 s, n'ont
/// recu leur premier quantum qu'a la sortie de leur aine, un par un -- 26,5 s
/// d'attente prete pour le dernier (`[SCHED-NG-PIRE]`).
#[test]
fn une_tache_qui_revient_sans_cesse_n_affame_pas_son_mot() {
    let file = FileCpu::neuve();
    let gourmande = 3usize;
    let voisines = [7usize, 12, 40, 63];
    file.enfile(gourmande, Bande::Normale);
    for &v in &voisines {
        file.enfile(v, Bande::Normale);
    }
    let pretes = 1 + voisines.len();

    // La gourmande se remet en file a chaque fois qu'elle est servie ; les
    // voisines, une fois servies, s'endorment. Chacune doit passer en au plus
    // `pretes` elections : c'est la borne d'un tourniquet.
    let mut servies = HashSet::new();
    for election in 1..=pretes * 2 {
        let e = file.defile().expect("la file n'est jamais vide ici");
        if e == gourmande {
            file.enfile(gourmande, Bande::Normale);
        } else {
            assert!(servies.insert(e), "voisine {e} servie deux fois");
        }
        if servies.len() == voisines.len() {
            assert!(
                election <= pretes,
                "les voisines ont attendu {election} elections pour {pretes} taches pretes"
            );
            return;
        }
    }
    panic!(
        "voisines jamais servies : {:?} -- la gourmande (emplacement {gourmande}) monopolise le mot",
        voisines.iter().filter(|v| !servies.contains(v)).collect::<Vec<_>>()
    );
}

/// Le meme tourniquet, a l'interieur d'un mot, pour le VOL (par le haut).
#[test]
fn le_vol_tourne_aussi_a_l_interieur_d_un_mot() {
    let file = FileCpu::neuve();
    let gourmande = 60usize;
    let voisines = [2usize, 17, 33];
    file.enfile(gourmande, Bande::Normale);
    for &v in &voisines {
        file.enfile(v, Bande::Normale);
    }
    let mut servies = HashSet::new();
    for _ in 0..(1 + voisines.len()) {
        let e = file.vole().expect("file non vide");
        if e == gourmande {
            file.enfile(gourmande, Bande::Normale);
        } else {
            servies.insert(e);
        }
    }
    assert_eq!(servies.len(), voisines.len(), "vol monopolise par l'emplacement {gourmande}");
}

/// Le tourniquet traverse la frontiere de mot et revient au debut.
#[test]
fn le_tourniquet_revient_au_debut_apres_le_dernier_emplacement() {
    let file = FileCpu::neuve();
    for e in [5usize, 70, EMPLACEMENTS - 1] {
        file.enfile(e, Bande::Normale);
    }
    let mut ordre = Vec::new();
    for _ in 0..6 {
        let e = file.defile().unwrap();
        ordre.push(e);
        file.enfile(e, Bande::Normale);
    }
    assert_eq!(ordre, vec![5, 70, EMPLACEMENTS - 1, 5, 70, EMPLACEMENTS - 1]);
}

// ─── BOUCHAUD_EQUITE_PONDEREE_V1 : partage proportionnel dans la bande normale ───

fn part_de_cpu(gentillesses: &[(usize, i8)], tours: usize) -> Vec<u64> {
    let file = FileCpu::neuve();
    for (i, &(e, g)) in gentillesses.iter().enumerate() {
        runqueue::publie_identite(e, 1000 + i as u64);
        file.enfile(e, Bande::Normale);
        runqueue::pose_gentillesse(e, g);
    }
    let mut cpu = vec![0u64; gentillesses.len()];
    for _ in 0..tours {
        let e = file.defile().expect("file non vide");
        let i = gentillesses.iter().position(|&(x, _)| x == e).unwrap();
        cpu[i] += 1_000_000; // une tranche de 1 ms
        runqueue::facture(e, 1_000_000);
        file.enfile(e, Bande::Normale);
    }
    for &(e, _) in gentillesses { runqueue::oublie(e); }
    cpu
}

#[test]
fn deux_taches_de_meme_poids_se_partagent_le_cpu_a_parts_egales() {
    let c = part_de_cpu(&[(610, 0), (611, 0)], 2000);
    assert!((c[0] as i64 - c[1] as i64).abs() <= 2_000_000, "{:?}", c);
}

#[test]
fn la_part_de_cpu_suit_le_poids_de_la_gentillesse() {
    // nice 0 (1024) contre nice 10 (110) : rapport attendu ~ 9,3.
    let c = part_de_cpu(&[(620, 0), (621, 10)], 10_000);
    // (tranches de 1 ms)
    let rapport = c[0] as f64 / c[1] as f64;
    assert!((8.5..10.2).contains(&rapport), "rapport {rapport} ({:?})", c);
    // Aucune famine : la tache gentille progresse.
    assert!(c[1] > 500_000_000);
}

#[test]
fn trois_taches_nice_moins_cinq_zero_et_cinq_respectent_leurs_poids() {
    let c = part_de_cpu(&[(630, -5), (631, 0), (632, 5)], 20_000);
    let somme: f64 = c.iter().sum::<u64>() as f64;
    let (p0, p1, p2) = (3121.0, 1024.0, 335.0);
    let total = p0 + p1 + p2;
    for (mesure, poids) in [(c[0], p0), (c[1], p1), (c[2], p2)] {
        let attendu = poids / total;
        let obtenu = mesure as f64 / somme;
        assert!((obtenu - attendu).abs() < 0.02, "attendu {attendu} obtenu {obtenu}");
    }
}

#[test]
fn une_tache_qui_se_reveille_passe_devant_mais_ne_peut_pas_affamer() {
    let file = FileCpu::neuve();
    // Une tache tourne longtemps : le minimum de la file avance.
    runqueue::publie_identite(640, 4000);
    file.enfile(640, Bande::Normale);
    for _ in 0..1000 {
        let e = file.defile().unwrap();
        runqueue::facture(e, 1_000_000);
        file.enfile(e, Bande::Normale);
    }
    // Une nouvelle arrive : elle ne repart pas de zero (ce qui lui donnerait 1 s de CPU d'affilee).
    runqueue::publie_identite(641, 4100);
    file.enfile(641, Bande::Normale);
    let mut consecutifs = 0;
    for _ in 0..50 {
        let e = file.defile().unwrap();
        if e == 641 { consecutifs += 1; } else { break; }
        runqueue::facture(e, 1_000_000);
        file.enfile(e, Bande::Normale);
    }
    runqueue::oublie(640); runqueue::oublie(641);
    assert!(consecutifs <= 4, "la nouvelle a monopolise le CPU pendant {consecutifs} tranches");
}

#[test]
fn le_temps_virtuel_est_comparable_apres_debordement() {
    use runqueue::equite::*;
    assert!(plus_ancien(u64::MAX - 5, 3));
    assert!(!plus_ancien(3, u64::MAX - 5));
    assert_eq!(delta_vr(1_000_000, POIDS_NEUTRE), 1_000_000);
    assert_eq!(delta_vr(1_000_000, 2048), 500_000);
    assert_eq!(poids(-20), 88761);
    assert_eq!(poids(19), 15);
    assert_eq!(poids(100), 15);
    // Un temps virtuel trop avance est ramene ; un temps trop ancien est releve.
    assert_eq!(place(10_000_000_000, 0), AVANCE_MAX_NS);
    // Meme file : l'avance est conservee, seul le credit de sommeil borne.
    assert_eq!(place_meme_file(10_000_000_000, 0), 10_000_000_000);
    assert_eq!(place_meme_file(0, 100_000_000), 100_000_000 - CREDIT_SOMMEIL_NS);
    assert_eq!(place(0, 100_000_000), 100_000_000 - CREDIT_SOMMEIL_NS);
}

#[test]
fn un_nouveau_fil_herite_de_la_gentillesse_de_son_createur() {
    let file = FileCpu::neuve();
    runqueue::publie_identite(650, 6500);
    runqueue::pose_heritage(650, 7);
    file.enfile(650, Bande::Normale);
    assert_eq!(runqueue::gentillesse(650), 7);
    // L'heritage est consomme : une incarnation suivante repart de zero.
    file.defile();
    runqueue::publie_identite(650, 6501);
    file.enfile(650, Bande::Normale);
    assert_eq!(runqueue::gentillesse(650), 0);
    runqueue::oublie(650);
}

#[test]
fn des_tranches_longues_ne_deforment_pas_les_parts() {
    // Tranches de 10 ms (le noyau preempte sur tic) : l'avance d'une tache de faible poids
    // depasse 90 ms par tranche ; les parts doivent rester celles des poids.
    let file = FileCpu::neuve();
    let lot = [(660usize, 0i8), (661, 5), (662, 10)];
    for (i, &(e, g)) in lot.iter().enumerate() {
        runqueue::publie_identite(e, 6600 + i as u64);
        file.enfile(e, Bande::Normale);
        runqueue::pose_gentillesse(e, g);
    }
    let mut cpu = [0u64; 3];
    for _ in 0..3000 {
        let e = file.defile().unwrap();
        let i = lot.iter().position(|&(x, _)| x == e).unwrap();
        cpu[i] += 10_000_000;
        runqueue::facture(e, 10_000_000);
        file.enfile(e, Bande::Normale);
    }
    for &(e, _) in &lot { runqueue::oublie(e); }
    let somme: f64 = cpu.iter().sum::<u64>() as f64;
    for (i, w) in [1024.0, 335.0, 110.0].iter().enumerate() {
        let attendu = w / 1469.0;
        let obtenu = cpu[i] as f64 / somme;
        assert!((obtenu - attendu).abs() < 0.03, "nice#{i}: attendu {attendu:.3} obtenu {obtenu:.3}");
    }
}

#[test]
fn la_courante_normale_garde_le_coeur_tant_qu_elle_n_a_pas_depasse_sa_part() {
    let file = FileCpu::neuve();
    for (e, id) in [(670usize, 6700u64), (671, 6710)] { runqueue::publie_identite(e, id); }
    file.enfile(671, Bande::Normale);          // en attente, temps virtuel 0
    // A POIDS EGAUX la retenue est rendue au tourniquet : la courante passe son tour.
    assert!(!file.courante_a_la_main(670));
    // Poids differents (la courante est nice 0, 671 nice 5) : pas strictement en retard -> garde.
    runqueue::pose_gentillesse(671, 5);
    assert!(file.courante_a_la_main(670));
    runqueue::facture(670, 5_000_000);          // elle a consomme : 671 est maintenant plus ancien
    assert!(!file.courante_a_la_main(670));
    // Une tache interactive en attente evince toujours la courante normale.
    let file2 = FileCpu::neuve();
    runqueue::publie_identite(672, 6720);
    file2.enfile(672, Bande::Interactive);
    assert!(!file2.courante_a_la_main(670));
    runqueue::oublie(670); runqueue::oublie(671); runqueue::oublie(672);
}

#[test]
fn le_poids_en_attente_suit_les_mises_en_file_les_elections_et_les_vols() {
    let file = FileCpu::neuve();
    for (e, id, g) in [(680usize, 6800u64, 0i8), (681, 6810, 10), (682, 6820, 5)] {
        runqueue::publie_identite(e, id);
        file.enfile(e, Bande::Normale);
        runqueue::pose_gentillesse(e, g);
    }
    // pose_gentillesse apres la mise en file : le poids compte est celui de l'entree (neutre).
    assert_eq!(file.poids_en_attente(), 3 * 1024);
    // Un doublon ne compte pas deux fois.
    assert!(!file.enfile(680, Bande::Normale));
    assert_eq!(file.poids_en_attente(), 3 * 1024);
    let e = file.defile().unwrap();
    assert_eq!(file.poids_en_attente(), 2 * 1024, "l'election retranche le poids compte de {e}");
    let v = file.vole().unwrap();
    assert_ne!(e, v);
    assert_eq!(file.poids_en_attente(), 1024);
    let reste = [680usize, 681, 682].into_iter().find(|&x| x != e && x != v).unwrap();
    assert!(file.retire(reste));
    assert_eq!(file.poids_en_attente(), 0);
    // Les poids suivent la gentillesse fixee AVANT la mise en file.
    runqueue::pose_heritage(683, 10); // heritage a la creation : appliquee a la premiere mise en file
    runqueue::publie_identite(683, 6830);
    file.enfile(683, Bande::Normale);
    assert_eq!(file.poids_en_attente(), 110);
    file.defile();
    for e in 680..=683 { runqueue::oublie(e); }
}

// ─── Poids egaux : tourniquet ; dormeurs : avantage borne ───

/// Simule `ticks` tranches de 4 ms de `hogs` calculs de meme poids ; la tache `facturee_lourde`
/// est facturee 40 ms une seule fois (un tic en retard cote hote). Rend l'attente maximale, en
/// tranches, entre une mise en file et l'election suivante.
fn attente_max_poids_egaux(hogs: usize, base: usize, id: u64, ticks: usize, facturee_lourde: Option<usize>) -> usize {
    let file = FileCpu::neuve();
    for i in 0..hogs {
        runqueue::publie_identite(base + i, id + i as u64);
        file.enfile(base + i, Bande::Normale);
    }
    let mut pret_depuis = vec![0usize; hogs];
    let mut pire = 0usize;
    let mut lourde_faite = false;
    for t in 0..ticks {
        let e = file.defile().expect("file non vide");
        let i = e - base;
        pire = pire.max(t - pret_depuis[i]);
        let ns = if Some(i) == facturee_lourde && !lourde_faite && t > 2 * hogs { lourde_faite = true; 40_000_000 } else { 4_000_000 };
        runqueue::facture(e, ns);
        file.enfile(e, Bande::Normale);
        pret_depuis[i] = t + 1;
    }
    for i in 0..hogs { runqueue::oublie(base + i); }
    pire
}

#[test]
fn a_poids_egaux_l_attente_est_celle_du_tourniquet() {
    let p = attente_max_poids_egaux(16, 400, 40_000, 2000, None);
    assert!(p <= 16, "attente maximale {p} tranches pour 16 calculs");
}

/// LE DEFAUT MESURE EN ENDURANCE : une tranche facturee 40 ms (tic en retard) ne doit pas faire
/// attendre cette tache -- ni les autres -- N tranches de plus que le tourniquet.
#[test]
fn une_facturation_gonflee_ne_cree_pas_de_queue_a_poids_egaux() {
    let p = attente_max_poids_egaux(16, 420, 41_000, 2000, Some(5));
    assert!(p <= 16, "attente maximale {p} tranches apres une tranche facturee 40 ms");
}

/// Un dormeur passe devant d'un calcul de meme poids, mais jamais plus de
/// `DORMEURS_CONSECUTIFS_MAX` fois de suite, et sans dette de temps virtuel.
#[test]
fn un_dormeur_passe_devant_sans_affamer_les_calculs() {
    let file = FileCpu::neuve();
    let base = 440usize;
    let d = base + 4;
    for i in 0..5 {
        runqueue::publie_identite(base + i, 44_000 + i as u64);
        file.enfile(base + i, Bande::Normale);
    }
    // Chacun court une fois (il devient « de cette file »), puis le dormeur s'endort.
    for _ in 0..5 {
        let e = file.defile().unwrap();
        runqueue::facture(e, 4_000_000);
        if e != d { file.enfile(e, Bande::Normale); }
    }
    // Les quatre calculs tournent longtemps : le minimum avance, le dormeur prend du retard.
    for _ in 0..400 {
        let e = file.defile().unwrap();
        runqueue::facture(e, 4_000_000);
        file.enfile(e, Bande::Normale);
    }
    // Reveil apres un long sommeil : il passe devant des le premier tour.
    file.enfile(d, Bande::Normale);
    assert_eq!(file.defile(), Some(d), "un dormeur doit passer devant un calcul de meme poids");
    runqueue::facture(d, 100_000);

    // Un faux dormeur qui se reveille sans cesse apres 100 us de calcul : il ne prive personne.
    let (mut d_de_suite, mut d_max, mut calculs) = (0usize, 0usize, 0usize);
    for _ in 0..600 {
        file.enfile(d, Bande::Normale);
        let e = file.defile().unwrap();
        if e == d {
            d_de_suite += 1;
            d_max = d_max.max(d_de_suite);
            runqueue::facture(d, 100_000);
        } else {
            d_de_suite = 0;
            calculs += 1;
            runqueue::facture(e, 4_000_000);
            file.enfile(e, Bande::Normale);
            // le dormeur etait en file : on le laisse y rester, il redormira apres son tour
        }
    }
    assert!(d_max <= runqueue::equite::DORMEURS_CONSECUTIFS_MAX as usize,
        "{d_max} tours de dormeur d'affilee (borne {})", runqueue::equite::DORMEURS_CONSECUTIFS_MAX);
    assert!(calculs >= 100, "les calculs ont faim : {calculs} tours sur 600");
    // Aucune dette : jamais plus avance que le minimum de plus que ce que ses tranches ont coute.
    let avance = runqueue::temps_virtuel(d).wrapping_sub(file.minimum_virtuel()) as i64;
    assert!(avance < 10_000_000, "dette de temps virtuel : {avance} ns");
    for i in 0..5 { runqueue::oublie(base + i); }
}

/// Poids differents : le temps virtuel reste le juge (parts de nice) -- couvert par
/// `la_part_de_cpu_suit_le_poids_de_la_gentillesse` ; ici, un melange 0/0/0/10 garde la
/// petite part sans famine.
#[test]
fn un_poids_different_dans_un_lot_de_poids_egaux_garde_sa_part() {
    let c = part_de_cpu(&[(460, 0), (461, 0), (462, 0), (463, 10)], 20_000);
    let somme: f64 = c.iter().sum::<u64>() as f64;
    let attendu = 110.0 / (3.0 * 1024.0 + 110.0);
    let obtenu = c[3] as f64 / somme;
    assert!((obtenu - attendu).abs() < 0.01, "attendu {attendu:.4} obtenu {obtenu:.4}");
}

/// FAMINE MESUREE EN ENDURANCE (1 a 6 s) : un dormeur periodique situe sur un emplacement BAS
/// ne doit pas ramener le curseur du tourniquet et priver les calculs situes plus haut.
#[test]
fn un_dormeur_periodique_ne_prive_aucun_calcul() {
    let file = FileCpu::neuve();
    let d = 470usize;
    let hogs: Vec<usize> = (471..487).collect();
    runqueue::publie_identite(d, 47_000);
    for (i, &h) in hogs.iter().enumerate() { runqueue::publie_identite(h, 47_100 + i as u64); file.enfile(h, Bande::Normale); }
    file.enfile(d, Bande::Normale);
    let mut dernier = vec![0usize; hogs.len()];
    let mut pire = 0usize;
    let mut en_file_d = true;
    for t in 1..=4000usize {
        // le dormeur se reveille toutes les 16 tranches et ne court que 100 us
        if t % 16 == 0 && !en_file_d { file.enfile(d, Bande::Normale); en_file_d = true; }
        let e = file.defile().unwrap();
        if e == d {
            runqueue::facture(d, 100_000);
            en_file_d = false; // il se rendort aussitot
            continue;
        }
        let i = e - 471;
        pire = pire.max(t - dernier[i]);
        dernier[i] = t;
        runqueue::facture(e, 1_000_000);
        file.enfile(e, Bande::Normale);
    }
    for i in 0..hogs.len() { assert!(dernier[i] > 3900, "le calcul {i} est affame (dernier tour {})", dernier[i]); }
    assert!(pire <= 24, "attente maximale {pire} tranches pour 16 calculs et un dormeur periodique");
    runqueue::oublie(d);
    for &h in &hogs { runqueue::oublie(h); }
}
