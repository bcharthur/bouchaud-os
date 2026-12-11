#[path = "../../src/drivers/audio/hda_choix.rs"]
mod hda_choix;
use hda_choix::*;

/// Configuration : connectivite (31:30), type de peripherique (23:20).
fn broche(connectivite: u32, peripherique: u32, capacites: u32, branche: bool) -> Broche {
    Broche {
        config: connectivite << 30 | peripherique << 20,
        capacites,
        detection: (branche as u32) << 31,
    }
}
const SORTIE: u32 = 1 << 4;
const DETECTE: u32 = 1 << 2;
const HDMI: u32 = 1 << 7;

#[test]
fn une_broche_hdmi_n_est_jamais_choisie() {
    let hdmi = broche(0, 5, SORTIE | DETECTE | HDMI, true);
    assert_eq!(genre(hdmi), Genre::Numerique);
    assert_eq!(note(hdmi), None);
}

#[test]
fn une_entree_ou_une_broche_non_cablee_est_ignoree() {
    assert_eq!(note(broche(0, 0xA, SORTIE, true)), None);
    assert_eq!(note(broche(1, 2, SORTIE, true)), None);
    assert_eq!(note(broche(0, 2, 0, true)), None);
}

#[test]
fn la_prise_occupee_passe_avant_la_prise_vide() {
    let casque_vide = broche(0, 2, SORTIE | DETECTE, false);
    let ligne_occupee = broche(0, 0, SORTIE | DETECTE, true);
    assert!(note(ligne_occupee) < note(casque_vide));
    // Une prise vide reste utilisable : la detection peut mentir.
    assert!(note(casque_vide).is_some());
}

#[test]
fn a_presence_egale_le_casque_passe_avant_la_ligne() {
    let casque = broche(0, 2, SORTIE, false);
    let ligne = broche(0, 0, SORTIE, false);
    assert!(note(casque) < note(ligne));
    // Un haut-parleur soude est toujours present.
    assert_eq!(branchee(broche(2, 1, SORTIE, false)), Some(true));
}
