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
fn une_broche_hdmi_sans_ecran_audio_n_est_jamais_choisie() {
    // Tant que l'affichage n'a pas ouvert sa voie audio, la broche ne signale
    // rien : y envoyer le son le ferait disparaitre.
    let muette = broche(0, 5, SORTIE | DETECTE | HDMI, false);
    assert_eq!(genre(muette), Genre::Numerique);
    assert_eq!(note(muette), None);
    assert_eq!(note(broche(0, 5, SORTIE | HDMI, true)), None);
}

#[test]
fn l_ecran_passe_apres_une_prise_occupee_et_avant_une_prise_vide() {
    let ecran = note(broche(0, 5, SORTIE | DETECTE | HDMI, true)).unwrap();
    let casque_branche = note(broche(0, 2, SORTIE | DETECTE, true)).unwrap();
    let casque_vide = note(broche(0, 2, SORTIE | DETECTE, false)).unwrap();
    let ligne_muette = note(broche(0, 0, SORTIE, false)).unwrap();
    assert!(casque_branche < ecran);
    assert!(ecran < casque_vide && ecran < ligne_muette);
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

#[test]
fn les_ecouteurs_du_trigkey_sont_trouves_une_fois_la_prise_mesuree() {
    // Valeurs relevees sur la machine (ALC897) : la sortie ligne arriere
    // (broche 0x14) porte les ecouteurs, la prise casque avant est vide.
    let ligne = Broche { config: 0x0101_4020, capacites: 0x1_003e, detection: 0x8000_0000 };
    let casque = Broche { config: 0x0221_4010, capacites: 0x1_373e, detection: 0 };
    assert!(detection_sur_demande(ligne.capacites));
    assert!(detection_sur_demande(casque.capacites));
    assert!(note(ligne) < note(casque));
    // Sans la mesure, la broche repond « vide » et la prise vide l'emportait.
    let sans_mesure = Broche { detection: 0, ..ligne };
    assert!(note(casque) < note(sans_mesure));
}

#[test]
fn jack_trigkey_a_chaud() {
    let mut prises = [(20, Broche{config:0x01014020,capacites:0x1003e,detection:0}),
                      (27, Broche{config:0x02214010,capacites:0x1373e,detection:0})];
    assert_eq!(cible(&prises,None),Some(27));
    prises[0].1.detection=1<<31;
    assert_eq!(cible(&prises,None),Some(20));
    prises[1].1.detection=1<<31;
    assert_eq!(cible(&prises,None),Some(27));
    assert_eq!(cible(&prises,Some(20)),Some(20));
    prises[0].1.detection=0;
    assert_eq!(cible(&prises,Some(20)),Some(27));
}
