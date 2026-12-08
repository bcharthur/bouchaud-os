//! Le reveil a l'echeance exacte d'un coeur au repos (BOUCHAUD_REVEIL_PRECIS_V1).

#[path = "../../src/kernel/time/reveil_precis.rs"]
mod reveil_precis;

use reveil_precis::{decide, decide_compte, echeance_occupee_periodique, decide_motif, tsc_de, Armement, Refus, JAMAIS, MARGE_NS};
use reveil_precis::{EtatDeadline as Etat, doit_programmer, observe_deadline};
use reveil_precis::{minuteur_perime, porte_vivante};

#[test]
fn one_shot_une_valeur_memorisee_ne_prouve_pas_un_armement() {
    for etat in [Etat::NonProgramme, Etat::Expire, Etat::Invalide] {
        assert!(doit_programmer(etat, 100, 100, 20), "{etat:?}");
    }
    for code in [0, 4, 5, 255] {
        assert!(doit_programmer(Etat::depuis(code), 100, 100, 20));
    }
}

#[test]
fn one_shot_rearme_apres_expiration_meme_si_la_cible_est_identique() {
    for motif in [Etat::Quantum, Etat::Interactif, Etat::Idle] {
        for now in [100, 101, 1_000] {
            assert_eq!(observe_deadline(motif, 100, now), Etat::Expire);
            assert!(doit_programmer(motif, 100, 100, now));
        }
    }
}

#[test]
fn one_shot_ipi_avant_deadline_ne_consomme_pas_la_programmation() {
    for motif in [Etat::Quantum, Etat::Interactif, Etat::Idle] {
        assert_eq!(observe_deadline(motif, 100, 99), motif);
        assert!(!doit_programmer(motif, 100, 100, 99));
        // Meme resultat pour une ancienne IRQ timer livree apres rearmement.
        assert_eq!(observe_deadline(motif, 200, 101), motif);
    }
}

#[test]
fn one_shot_ipi_et_timer_simultanes_restent_a_rearmer() {
    let etat = observe_deadline(Etat::Interactif, 100, 100);
    assert!(doit_programmer(etat, 100, 200, 100));
    assert!(doit_programmer(etat, 100, 100, 100));
}

#[test]
fn one_shot_cible_changee_plus_proche_ou_plus_lointaine() {
    for cible in [50, 200] {
        assert!(doit_programmer(Etat::Quantum, 100, cible, 20));
    }
}

#[test]
fn one_shot_nouveau_quantum_invalide_meme_une_cible_future() {
    assert!(!doit_programmer(Etat::Quantum, 100, 100, 20));
    assert!(doit_programmer(Etat::Invalide, 100, 100, 20));
}

#[test]
fn one_shot_retour_hlt_et_politique_off_restaurent_le_quantum() {
    // IPI reveille le CPU avant son sommeil precis ; OFF annule le sommeil.
    let etat = observe_deadline(Etat::Idle, 100, 50);
    assert!(doit_programmer(etat, 100, 400, 50));
    assert!(!doit_programmer(Etat::Quantum, 400, 400, 60));
    assert!(doit_programmer(Etat::Quantum, 400, 120, 60), "nouveau sommeil ON");
}

#[test]
fn one_shot_preemption_refusee_garde_une_relance_bornee() {
    let maintenant = 10_000_000;
    // Le balayage refuse sous verrou ne doit ni oublier le sommeil du, ni
    // reutiliser son MSR consomme. Le plancher existant borne les relances.
    let cible = t(echeance_occupee_pour_test(maintenant, maintenant));
    assert!(cible > t(maintenant));
    assert!(doit_programmer(Etat::Expire, t(maintenant), cible, t(maintenant)));
    // Apres publication au point sur, la borne disparait et le quantum revient.
    assert_eq!(reveil_precis::echeance_occupee(JAMAIS, maintenant), None);
    assert!(doit_programmer(Etat::Interactif, cible, t(maintenant + 4_000_000), t(maintenant)));
}

fn echeance_occupee_pour_test(borne: u64, now: u64) -> u64 {
    reveil_precis::echeance_occupee(borne, now).unwrap()
}

#[test]
fn one_shot_modele_materiel_smp1_smp4_aucune_elision_sans_timer_vivant() {
    // Modele independant : le materiel consomme le one-shot quand le temps
    // passe. Les CPU ne partagent ni etat ni cible. Un IPI n'y change rien.
    for ncpu in [1, 4] {
        let mut etats = [Etat::NonProgramme; 4];
        let mut memoires = [0u64; 4];
        let mut materiel = [None; 4];
        let mut graine = 0x95a0_1234u64;
        for now in 1..20_000u64 {
            for cible in &mut materiel[..ncpu] {
                if cible.map_or(false, |v| v <= now) { *cible = None; }
            }
            graine = graine.wrapping_mul(6364136223846793005).wrapping_add(1);
            let cpu = (graine as usize >> 8) % ncpu;
            let event = graine % 5;
            if event == 0 { etats[cpu] = Etat::Invalide; }
            if event == 1 { etats[cpu] = observe_deadline(etats[cpu], memoires[cpu], now); }
            let cible = if event == 2 { memoires[cpu] } else { now + 1 + (graine >> 32) % 50 };
            if doit_programmer(etats[cpu], memoires[cpu], cible, now) {
                materiel[cpu] = if cible > now { Some(cible) } else { None };
            } else {
                assert_eq!(materiel[cpu], Some(cible), "CPU{cpu} t={now} : reveil perdu");
            }
            memoires[cpu] = cible;
            etats[cpu] = Etat::Interactif;
        }
    }
}

const HZ: u64 = 2_000_000_000; // 2 GHz : 2 cycles par ns
const BOOT: u64 = 1_000_000;

fn t(ns: u64) -> u64 {
    tsc_de(ns, BOOT, HZ).unwrap()
}

/// `plancher_tsc` tel que l'appelant le calcule.
fn p(maintenant: u64) -> Option<u64> {
    tsc_de(maintenant + MARGE_NS, BOOT, HZ)
}

#[test]
fn conversion_inverse_de_l_horloge_monotone() {
    assert_eq!(tsc_de(0, BOOT, HZ), Some(BOOT));
    assert_eq!(tsc_de(1_000, BOOT, HZ), Some(BOOT + 2_000));
    assert_eq!(tsc_de(5, BOOT, 0), None, "frequence inconnue : rien a armer");
    assert_eq!(tsc_de(u64::MAX, u64::MAX, HZ), None, "debordement");
    // La conversion inverse de monotonic_ns : (tsc - boot) * 1e9 / hz.
    let ns = 123_456_789u64;
    let back = ((t(ns) - BOOT) as u128 * 1_000_000_000 / HZ as u128) as u64;
    assert_eq!(back, ns);
}

#[test]
fn conversion_ne_programme_jamais_avant_l_echeance_monotone() {
    // Le TSC calibre n'est pas necessairement un nombre entier de GHz.
    // Verifier l'horloge effective a la cible, puis au cycle precedent :
    // on veut le PREMIER cycle ou le sommeil est reellement echu.
    for hz in [10_000_000u64, 2_300_000_001, 3_579_545_123] {
        for ns in [1u64, 7, 999, 1_000_001, 123_456_789] {
            let cycles = tsc_de(ns, BOOT, hz).unwrap() - BOOT;
            let horloge = |c: u64| c as u128 * 1_000_000_000 / hz as u128;
            assert!(horloge(cycles) >= ns as u128, "tir avant l'echeance : hz={hz} ns={ns}");
            assert!(horloge(cycles - 1) < ns as u128, "retard evitable : hz={hz} ns={ns}");
        }
    }
}

#[test]
fn une_echeance_avant_le_quantum_est_armee() {
    let maintenant = 10_000_000;
    let borne = maintenant + 700_000; // dans 0,7 ms
    let quantum = t(maintenant + 4_000_000);
    assert_eq!(decide(true, borne, maintenant, t(maintenant), quantum, Some(t(borne)), p(maintenant)), Some(t(borne)));
}

#[test]
fn le_quantum_plus_proche_reste_arme() {
    let maintenant = 10_000_000;
    let borne = maintenant + 6_000_000;
    let quantum = t(maintenant + 4_000_000);
    assert_eq!(decide(true, borne, maintenant, t(maintenant), quantum, Some(t(borne)), p(maintenant)), None);
}

#[test]
fn rien_sans_echeance_ni_pendant_un_balayage() {
    let maintenant = 10_000_000;
    let quantum = t(maintenant + 4_000_000);
    assert_eq!(decide(true, JAMAIS, maintenant, t(maintenant), quantum, None, p(maintenant)), None);
    assert_eq!(decide(true, 0, maintenant, t(maintenant), quantum, Some(BOOT), p(maintenant)), None);
}

#[test]
fn une_echeance_dans_la_marge_est_armee_exactement() {
    // BOUCHAUD_REVEIL_DU_V1. Avant : refusee, et le coeur dormait jusqu'au
    // tic suivant (run 39308093631 : repos p95 851-955 us sous `on`).
    let maintenant = 10_000_000;
    let quantum = t(maintenant + 4_000_000);
    for borne in [maintenant + 1, maintenant + 5_000, maintenant + MARGE_NS] {
        assert_eq!(
            decide_motif(true, borne, maintenant, t(maintenant), quantum, Some(t(borne)), p(maintenant)),
            Ok(Armement { tsc: t(borne), due: false }),
            "borne {borne}"
        );
    }
}

#[test]
fn une_echeance_due_est_armee_a_une_marge_jamais_en_boucle() {
    // Due au moment d'armer (le temps a passe depuis le balayage) : servie
    // au plus une marge plus tard. Une borne perimee ne fait tirer le
    // minuteur qu'une fois par marge.
    let maintenant = 10_000_000;
    let quantum = t(maintenant + 4_000_000);
    for borne in [1, maintenant - 1_000_000, maintenant - 1, maintenant] {
        let a = decide_motif(true, borne, maintenant, t(maintenant), quantum, Some(t(borne)), p(maintenant)).unwrap();
        assert_eq!(a, Armement { tsc: t(maintenant + MARGE_NS), due: true }, "borne {borne}");
        assert!(a.tsc > t(maintenant), "jamais dans le passe : pas de tir immediat en boucle");
    }
}

#[test]
fn un_tsc_cible_deja_passe_est_arme_au_plancher() {
    // Ecart entre l'horloge monotone et le TSC de CE coeur : la cible
    // convertie est passee alors que la borne ne l'est pas. Avant : refus, et
    // le reveil attendait le tic. Desormais la cadence d'une echeance due.
    let maintenant = 10_000_000;
    let borne = maintenant + 500_000;
    let quantum = t(maintenant + 4_000_000);
    let tm = t(borne) + 10;
    let plancher = Some(tm + 40_000);
    assert_eq!(
        decide_motif(true, borne, maintenant, tm, quantum, Some(t(borne)), plancher),
        Ok(Armement { tsc: tm + 40_000, due: true })
    );
    // Plancher lui-meme passe : horloges incoherentes, rien d'arme.
    assert_eq!(
        decide_motif(true, borne, maintenant, tm, quantum, Some(t(borne)), Some(tm)),
        Err(Refus::DejaPasse)
    );
}

#[test]
fn une_echeance_due_ne_depasse_pas_le_quantum() {
    // Le quantum plus proche que la marge reste arme : il tirera plus tot.
    let maintenant = 10_000_000;
    let quantum = t(maintenant + 5_000);
    assert_eq!(
        decide_motif(true, maintenant - 1, maintenant, t(maintenant), quantum, Some(t(maintenant - 1)), p(maintenant)),
        Err(Refus::QuantumAvant)
    );
}

#[test]
fn la_politique_desactivee_n_arme_jamais() {
    let maintenant = 10_000_000;
    let borne = maintenant + 700_000;
    let quantum = t(maintenant + 4_000_000);
    assert_eq!(decide(false, borne, maintenant, t(maintenant), quantum, Some(t(borne)), p(maintenant)), None);
}

// -- mode periodique (QEMU TCG) ------------------------------------------------

const PAR_MS: u64 = 62_586; // ~62,6 MHz apres le diviseur 16

#[test]
fn periodique_une_echeance_avant_la_fin_du_compte_est_armee() {
    let maintenant = 10_000_000;
    // 0,7 ms -> 43 811 comptes (arrondi superieur) ; il en reste 250 000.
    assert_eq!(decide_compte(true, maintenant + 700_000, maintenant, 250_000, PAR_MS), Some(43_811));
}

#[test]
fn periodique_le_quantum_plus_proche_reste() {
    let maintenant = 10_000_000;
    assert_eq!(decide_compte(true, maintenant + 3_000_000, maintenant, 100_000, PAR_MS), None);
}

#[test]
fn periodique_rien_sans_echeance_due_ou_sans_frequence() {
    let maintenant = 10_000_000;
    assert_eq!(decide_compte(true, JAMAIS, maintenant, 250_000, PAR_MS), None);
    assert_eq!(decide_compte(true, maintenant, maintenant, 250_000, PAR_MS), None);
    assert_eq!(decide_compte(true, maintenant + MARGE_NS, maintenant, 250_000, PAR_MS), None);
    assert_eq!(decide_compte(true, maintenant + 700_000, maintenant, 250_000, 0), None);
    assert_eq!(decide_compte(false, maintenant + 700_000, maintenant, 250_000, PAR_MS), None);
}

#[test]
fn periodique_le_compte_ne_tire_jamais_avant_l_echeance() {
    // Arrondi superieur : compte / frequence >= delai.
    let maintenant = 0;
    for delai in [20_001u64, 333_333, 999_999, 1_500_007] {
        let c = decide_compte(true, maintenant + delai, maintenant, u32::MAX, PAR_MS).unwrap() as u128;
        assert!(c * 1_000_000 >= delai as u128 * PAR_MS as u128, "delai {delai}");
    }
}

#[test]
fn chaque_refus_porte_son_motif() {
    let maintenant = 1_000_000_000;
    let quantum = t(maintenant + 4_000_000);
    let borne = maintenant + 1_000_000;
    let tm = t(maintenant);
    let pl = p(maintenant);
    assert_eq!(decide_motif(false, borne, maintenant, tm, quantum, Some(t(borne)), pl), Err(Refus::Politique));
    assert_eq!(decide_motif(true, JAMAIS, maintenant, tm, quantum, None, pl), Err(Refus::SansBorne));
    assert_eq!(decide_motif(true, borne, maintenant, tm, quantum, None, pl), Err(Refus::CibleInconnue));
    assert_eq!(decide_motif(true, maintenant, maintenant, tm, quantum, Some(tm), None), Err(Refus::CibleInconnue));
    assert_eq!(decide_motif(true, borne, maintenant, t(borne) + 1, quantum, Some(t(borne)), Some(t(borne))), Err(Refus::DejaPasse));
    let loin = maintenant + 9_000_000;
    assert_eq!(decide_motif(true, loin, maintenant, tm, quantum, Some(t(loin)), pl), Err(Refus::QuantumAvant));
    assert_eq!(decide_motif(true, borne, maintenant, tm, quantum, Some(t(borne)), pl), Ok(Armement { tsc: t(borne), due: false }));
}

#[test]
fn decide_est_le_motif_sans_le_motif() {
    let maintenant = 1_000_000_000;
    let quantum = t(maintenant + 4_000_000);
    for borne in [0, maintenant, maintenant + 5_000, maintenant + 30_000, maintenant + 3_000_000, maintenant + 8_000_000, JAMAIS] {
        let c = if borne == JAMAIS { None } else { Some(t(borne)) };
        assert_eq!(decide(true, borne, maintenant, t(maintenant), quantum, c, p(maintenant)),
                   decide_motif(true, borne, maintenant, t(maintenant), quantum, c, p(maintenant)).ok().map(|a| a.tsc),
                   "borne {borne}");
    }
}

#[test]
fn l_echeance_propre_sert_quand_la_borne_globale_est_en_balayage() {
    // BOUCHAUD_REVEIL_ECHEANCE_PROPRE_V1 : pendant le balayage d'un autre
    // coeur, la borne globale vaut JAMAIS ; la tache installee ici garde la
    // sienne.
    use reveil_precis::borne_du_coeur;
    assert_eq!(borne_du_coeur(JAMAIS, 5_000_000), 5_000_000);
    assert_eq!(borne_du_coeur(0, 5_000_000), 5_000_000);
    assert_eq!(borne_du_coeur(3_000_000, 5_000_000), 3_000_000, "la plus proche des deux");
    assert_eq!(borne_du_coeur(7_000_000, 5_000_000), 5_000_000);
    assert_eq!(borne_du_coeur(7_000_000, 0), 7_000_000, "aucune tache installee");
    assert_eq!(borne_du_coeur(JAMAIS, 0), JAMAIS);
    assert_eq!(borne_du_coeur(0, 0), JAMAIS);
}

#[test]
fn coeur_occupe_borne_interactive() {
    // BOUCHAUD_REVEIL_PRECIS_OCCUPE_V1 : la borne, ou une marge si elle est due.
    use reveil_precis::echeance_occupee;
    let maintenant = 10_000_000;
    assert_eq!(echeance_occupee(JAMAIS, maintenant), None);
    assert_eq!(echeance_occupee(0, maintenant), None);
    assert_eq!(echeance_occupee(maintenant + 700_000, maintenant), Some(maintenant + 700_000));
    assert_eq!(echeance_occupee(maintenant, maintenant), Some(maintenant + MARGE_NS), "due : une marge, pas un tir immediat");
    assert_eq!(echeance_occupee(1, maintenant), Some(maintenant + MARGE_NS));
}
#[test]
fn interruptions_precoces_ne_consomment_pas_le_quantum() {
    use reveil_precis::{avant_quantum, reste_compte};
    let quantum = 4_000_000;
    // PIT wakes HLT at 1, 2 and 3 ms; old cancellation extended it to 7 ms.
    for ms in 1..4 {
        let now = ms * 1_000_000;
        assert!(avant_quantum(now, quantum));
        assert_eq!(reste_compte(quantum, now, 1000), ((4 - ms) * 1000) as u32);
    }
    assert!(!avant_quantum(quantum, quantum));
    assert!(!avant_quantum(0, 0));
    assert_eq!(reste_compte(quantum, quantum + 10, 1000), 1);
    assert_eq!(reste_compte(1001, 0, 1000), 2); // never round a deadline down
}

/// P13_QUANTUM_ECHU_PENDANT_TIR_V1 : la classe d'une entree du vecteur local
/// se decide au TSC d'entree, puis se REVISE au rearmement. Une entree
/// anticipee (tir interactif, IPI) dont le traitement depasse la fin du
/// quantum recoit un quantum neuf (`arm_local_scheduler_timer`) : elle est
/// alors une fin de quantum. La garder « anticipee » faisait enchainer deux
/// quanta a la tache courante sans imputation ni rotation.
fn classe_au_rearmement(entree: u64, rearmement: u64, quantum: u64) -> bool {
    use reveil_precis::avant_quantum;
    // `tir_anticipe` puis `rearme_reste_du_quantum` (TSC-deadline).
    avant_quantum(entree, quantum) && avant_quantum(rearmement, quantum)
}

#[test]
fn un_quantum_echu_pendant_le_traitement_redevient_une_fin_de_quantum() {
    let quantum = 4_000_000;
    // Tir interactif a 3,98 ms ; balayage de 30 us : le quantum expire.
    assert!(!classe_au_rearmement(3_980_000, 4_010_000, quantum));
    // Meme tir, traitement court : le reste du quantum est conserve.
    assert!(classe_au_rearmement(3_980_000, 3_990_000, quantum));
    // Rearmement a la borne exacte : echu (borne exclusive, comme l'entree).
    assert!(!classe_au_rearmement(3_980_000, quantum, quantum));
    // Une entree deja echue ne redevient jamais anticipee.
    assert!(!classe_au_rearmement(quantum, quantum - 1, quantum));
}

// P13_MINUTEUR_PERIME_V1 (C23) : confirmation stricte 40812095472, KVM SMP1,
// `deadline_tsc=0 arme_tsc=286824508404 quantum_tsc=286832699547` fige.

#[test]
fn une_echeance_passee_ne_porte_plus_rien() {
    assert_eq!(porte_vivante(1_000, 999), 1_000);
    assert_eq!(porte_vivante(1_000, 1_000), u64::MAX);
    assert_eq!(porte_vivante(1_000, 5_000), u64::MAX);
}

#[test]
fn le_cas_observe_est_arme_avec_la_porte_vivante_et_refuse_sans() {
    // Le releve fige du tour 4 : tout armement precis etait refuse.
    let arme = 286_824_508_404u64;
    let maintenant_tsc = arme + 2_000_000_000; // ~0,8 s plus tard
    let maintenant = (maintenant_tsc - BOOT) / 2; // en ns, horloge des tests
    let borne = maintenant + 700_000;
    let cible = t(borne);
    assert_eq!(
        decide_motif(true, borne, maintenant, maintenant_tsc, arme, Some(cible), p(maintenant)),
        Err(Refus::QuantumAvant),
        "le defaut : une cible passee refuse un armement futur"
    );
    let a = decide_motif(true, borne, maintenant, maintenant_tsc, porte_vivante(arme, maintenant_tsc), Some(cible), p(maintenant));
    assert_eq!(a, Ok(Armement { tsc: cible, due: false }));
}

#[test]
fn un_quantum_vivant_plus_proche_reste_arme() {
    let maintenant = 10_000_000;
    let quantum = t(maintenant + 4_000_000);
    let borne = maintenant + 6_000_000;
    assert_eq!(
        decide_motif(true, borne, maintenant, t(maintenant), porte_vivante(quantum, t(maintenant)), Some(t(borne)), p(maintenant)),
        Err(Refus::QuantumAvant)
    );
}

#[test]
fn minuteur_perime_seulement_au_dela_d_un_quantum_et_arme() {
    let q = 8_000_000;
    for etat in [Etat::Quantum, Etat::Interactif, Etat::Idle] {
        assert!(!minuteur_perime(etat, 1_000, 1_000 + q, q), "{etat:?} : a peine un quantum");
        assert!(minuteur_perime(etat, 1_000, 1_001 + q, q), "{etat:?}");
        assert!(!minuteur_perime(etat, 5_000, 1_000, q), "{etat:?} : futur");
    }
    for etat in [Etat::NonProgramme, Etat::Expire, Etat::Invalide] {
        assert!(!minuteur_perime(etat, 1_000, 1_000_000_000, q), "{etat:?} : rien d'arme");
    }
    assert!(!minuteur_perime(Etat::Quantum, 1_000, u64::MAX, 0), "frequence inconnue");
}

// BOUCHAUD_REVEIL_OCCUPE_PERIODIQUE_V1 : en mode LAPIC periodique, un coeur
// occupe n'arme qu'une borne interactive FUTURE ; une borne echue (service
// refuse au vecteur) n'est jamais rearmee a la marge -- pas de tempete d'IRQ.
#[test]
fn occupe_periodique_borne_future_seulement() {
    let t = 1_000_000_000u64;
    assert_eq!(echeance_occupee_periodique(JAMAIS, t), None);
    assert_eq!(echeance_occupee_periodique(0, t), None);
    assert_eq!(echeance_occupee_periodique(t - 1, t), None);
    assert_eq!(echeance_occupee_periodique(t, t), None);
    assert_eq!(echeance_occupee_periodique(t + MARGE_NS, t), Some(t + MARGE_NS));
    assert_eq!(echeance_occupee_periodique(t + MARGE_NS + 1, t), Some(t + MARGE_NS + 1));
    assert_eq!(echeance_occupee_periodique(t + 1_500_000, t), Some(t + 1_500_000));
}

// Le compte arme sur coeur occupe ne repousse jamais le compte en cours et
// n'arme rien au-dela du quantum conserve.
#[test]
fn occupe_periodique_ne_repousse_jamais() {
    let t = 1_000_000_000u64;
    let par_ms = 6_238u64; // Trigkey : 24 953 comptes pour 4 ms.
    // 1,5 ms avant la fin d'un quantum dont il reste 4 ms : arme.
    let c = reveil_precis::compte_occupe_periodique(t + 1_500_000, t, t + 4_000_000, 24_953, par_ms).unwrap();
    assert!(c < 24_953 && c >= 9_357 && c <= 9_358, "{c}");
    // Un compte deja plus proche (1 ms restante) n'est pas repousse a 1,5 ms.
    assert_eq!(reveil_precis::compte_occupe_periodique(t + 1_500_000, t, t + 4_000_000, 6_238, par_ms), None);
}

#[test]
fn une_borne_future_dans_la_marge_garde_un_tir_avant_le_quantum() {
    use reveil_precis::compte_occupe_periodique;
    let now = 1_000_000;
    let cible = echeance_occupee_periodique(now + 1, now).unwrap();
    // L'echeance passe entre la selection et la lecture du compte courant.
    let lecture = now + 80;
    let par_ms = 100_000;
    let plancher = (MARGE_NS * par_ms).div_ceil(1_000_000) as u32;
    assert_eq!(compte_occupe_periodique(cible, lecture, now + 4_000_000, 400_000, par_ms), Some(plancher));
    assert_eq!(compte_occupe_periodique(cible, lecture, lecture + MARGE_NS, 400_000, par_ms), None);
    assert_eq!(compte_occupe_periodique(cible, lecture, now + 4_000_000, plancher, par_ms), None);
    assert_eq!(echeance_occupee_periodique(cible, lecture), None);
}

#[test]
fn retour_idle_transmet_seulement_le_compte_interactif_encore_vivant() {
    use reveil_precis::conserve_compte_interactif;
    assert!(conserve_compte_interactif(100, 100, 99));
    assert!(!conserve_compte_interactif(100, 101, 99));
    assert!(!conserve_compte_interactif(100, 100, 100));
    assert!(!conserve_compte_interactif(JAMAIS, JAMAIS, 99));
    assert!(!conserve_compte_interactif(0, 0, 99));
}
