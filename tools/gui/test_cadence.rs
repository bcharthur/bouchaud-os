//! Preuve hote de la cadence a phase fixe (`src/gui/cadence.rs`, inclus tel
//! quel). Lance par `tools/gui/test-cadence.sh`.

#[path = "../../src/gui/cadence.rs"]
mod cadence;

use cadence::*;

const P60: u64 = periode_ns_mhz(60_000);
const P120: u64 = periode_ns_mhz(120_000);

/// Ancienne regle : periode entiere en ms, comptee depuis la trame precedente.
fn ancienne_cadence(retard_reveil_ns: u64, duree_ns: u64) -> u64 {
    let (mut t, mut derniere_ms, mut trames) = (0u64, 0u64, 0u64);
    while t < duree_ns {
        let ms = t / 1_000_000;
        if trames == 0 || ms - derniere_ms >= 16 {
            trames += 1;
            derniere_ms = ms;
            // reveil demande a la ms pleine suivante + retard de reveil
            t = (derniere_ms + 16) * 1_000_000 + retard_reveil_ns;
        } else {
            t += 1_000_000;
        }
    }
    trames
}

fn nouvelle_cadence(periode: u64, retard_reveil_ns: u64, duree_ns: u64) -> (u64, Bilan) {
    let mut c = Cadence::neuve(periode);
    let mut t = 1u64;
    while t < duree_ns {
        assert!(c.due(t));
        c.note_trame(t, true);
        t = c.echeance_ns(t).expect("echeance future") + retard_reveil_ns;
    }
    (c.bilan().trames, c.bilan())
}

#[test]
fn periodes_exactes() {
    assert_eq!(P60, 16_666_667);
    assert_eq!(P120, 8_333_333);
    assert_eq!(periode_ns_mhz(144_000), 6_944_444);
    assert_eq!(periode_ns_mhz(240_000), 4_166_667);
}

#[test]
fn soixante_stables_malgre_le_retard_de_reveil() {
    // Dix secondes, reveil systematiquement en retard de 0,7 ms.
    let (trames, bilan) = nouvelle_cadence(P60, 700_000, 10_000_000_000);
    assert!((599..=601).contains(&trames), "trames={trames}");
    assert_eq!(bilan.en_retard, 0);
    assert_eq!(bilan.creneaux_manques, 0);
    // L'ancienne regle derive : 16 ms + retard, arrondi a la ms pleine.
    let ancien = ancienne_cadence(700_000, 10_000_000_000);
    // 16 ms entieres : 62,5 trames/s, et non 60. Sur un ecran a 60 Hz, deux
    // trames et demie par seconde ne sont jamais vues : saccade periodique.
    assert_eq!(ancien, 625, "ancienne cadence={ancien}");
    println!("10 s, reveil +0,7 ms : ancienne={ancien} trames, phase fixe={trames} trames");
}

#[test]
fn cent_vingt_sans_derive() {
    let (trames, bilan) = nouvelle_cadence(P120, 300_000, 10_000_000_000);
    assert!((1199..=1201).contains(&trames), "trames={trames}");
    assert_eq!(bilan.en_retard, 0);
}

#[test]
fn reprise_apres_repos_immediate() {
    let mut c = Cadence::neuve(P60);
    c.note_trame(1_000, true);
    // Cinq secondes de repos, puis une entree : la trame part tout de suite.
    let t = 5_000_000_000;
    assert!(c.due(t));
    assert_eq!(c.echeance_ns(t), None);
    c.note_trame(t, false);
    assert_eq!(c.bilan().en_retard, 0, "un repos n'est pas un retard");
    assert_eq!(c.bilan().creneaux_manques, 0);
    // La grille repart de l'entree.
    assert_eq!(c.echeance_ns(t + 1), Some(t + P60));
}

#[test]
fn entree_au_milieu_d_un_creneau_attend_le_creneau() {
    let mut c = Cadence::neuve(P60);
    c.note_trame(1_000_000, true);
    let t = 1_000_000 + 5_000_000;
    assert!(!c.due(t));
    assert_eq!(c.echeance_ns(t), Some(1_000_000 + P60));
}

#[test]
fn retard_et_creneaux_manques_comptes() {
    let mut c = Cadence::neuve(P60);
    c.note_trame(0 + 1, true);
    let creneau = 1 + P60;
    // Trame attendue, composee 10 ms apres son creneau : en retard, pas manquee.
    c.note_trame(creneau + 10_000_000, true);
    assert_eq!(c.bilan().en_retard, 1);
    assert_eq!(c.bilan().creneaux_manques, 0);
    // Grille conservee : prochain creneau = creneau + P60.
    assert_eq!(c.echeance_ns(creneau + 10_000_001), Some(creneau + P60));
    // Blocage de 50 ms au-dela du creneau suivant : deux creneaux entiers sautes.
    c.note_trame(creneau + P60 + 50_000_000, true);
    assert_eq!(c.bilan().creneaux_manques, 2);
    assert_eq!(c.bilan().en_retard, 2);
    assert_eq!(c.bilan().retard_max_ns, 50_000_000);
}

#[test]
fn frequence_configuree_bornee() {
    assert_eq!(hz_depuis_texte("BO_ATELIER_HZ=120"), Some(120));
    assert_eq!(hz_depuis_texte("BO_ATELIER_HZ=144"), Some(144));
    assert_eq!(hz_depuis_texte("BO_ATELIER_HZ=1000"), None);
    assert_eq!(hz_depuis_texte("BO_ATELIER_HZ=0"), None);
    assert_eq!(hz_depuis_texte("BO_ATELIER_HZ=abc"), None);
    assert_eq!(hz_depuis_texte("AUTRE=60"), None);
}

#[test]
fn periode_reglee_sur_l_ecran_mesure() {
    // 59,951 Hz mesures : la grille garde son creneau, puis suit la mesure.
    let mut c = Cadence::neuve(P60);
    c.note_trame(1, true);
    let p = periode_ns_mhz(59_951);
    assert_eq!(p, 16_680_289);
    c.regle_periode(p);
    assert_eq!(c.echeance_ns(2), Some(1 + P60));
    c.note_trame(1 + P60, true);
    assert_eq!(c.echeance_ns(2 + P60), Some(1 + P60 + p));
    c.regle_periode(0);
    assert_eq!(c.periode_ns(), p, "une periode nulle est refusee");
}

#[test]
fn synchronisation_sur_le_front_mesure() {
    let mut c = Cadence::neuve(P60);
    let front = 123456;
    c.synchronise(front,front+3*P60+14);
    assert_eq!(c.echeance_ns(front+3*P60+15),Some(front+4*P60));
    c.synchronise(0,front+4*P60);
    assert!(c.due(front+4*P60));
}

#[test]
fn suit_un_front_qui_derive_sans_compter_de_fausse_trame() {
    let mut c = Cadence::neuve(P60);
    let debut = P60 * 3;
    c.synchronise(debut, debut);
    for i in 1..=6000 {
        let front = debut + i * (P60 + 1000);
        let t = c.echeance_ns(0).unwrap();
        assert!(t.abs_diff(front) < 5000);
        c.note_trame(t + 700_000, true);
        c.recale(front);
    }
    assert_eq!(c.bilan().creneaux_manques, 0);
    let avant = c.echeance_ns(0).unwrap();
    c.recale(avant - P60 / 3);
    assert_eq!(avant - c.echeance_ns(0).unwrap(), P60 / 64);
}
