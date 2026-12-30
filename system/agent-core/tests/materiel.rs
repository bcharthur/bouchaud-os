use bouchaud_agent_core::materiel::*;

fn piece(vendeur: u16, appareil: u16, classe: (u8, u8), pilote: bool) -> Option<Piece> {
    let pilote = if pilote { Pilote::Oui } else { Pilote::Aucun };
    role(classe.0, classe.1).map(|role| Piece { vendeur, appareil, role, pilote })
}

/// Un portable recent : Wi-Fi inconnu, deux puces de son, disque en RAID.
fn portable() -> Vec<Piece> {
    [piece(0x8086, 0x46a6, (3, 0), false), piece(0x8086, 0x467f, (1, 4), false), piece(0x14c3, 0x7961, (2, 0x80), false),
     piece(0x10ec, 0x8168, (2, 0), true), piece(0x10de, 0x2291, (4, 3), false), piece(0x8086, 0x51c8, (4, 3), true),
     piece(0x8086, 0x51ed, (0xc, 3), true), piece(0x8086, 0x4641, (6, 0), false)].into_iter().flatten().collect()
}

#[test]
fn chaque_manque_est_nomme_avec_ce_qu_on_peut_faire() {
    let m = manques(&portable());
    assert_eq!(m.len(), 2, "{m:?}");
    assert!(m[0].0.contains("RAID (Intel 8086:467f)") && m[0].1.contains("AHCI") && m[0].1.contains("Windows"));
    assert!(m[1].0.contains("Le Wi-Fi de cet ordinateur") && m[1].0.contains("MediaTek 14c3:7961") && m[1].1.contains("câble"));
    let t = raconte(&portable());
    assert!(t.starts_with("Plusieurs composants") && t.contains("sans accélération (Intel 8086:46a6)"));
    assert!(t.contains("ok Le son a son pilote (Intel 8086:51c8)."), "une puce sur deux suffit, et c'est elle qu'on nomme : {t}");
    assert!(!t.contains("4641"), "un pont ne regarde personne");
}

#[test]
fn aucun_conseil_qui_ne_marcherait_pas() {
    let seul: Vec<Piece> = [piece(0x14c3, 0x7961, (2, 0x80), false), piece(0x8086, 0x15fc, (2, 0), false)].into_iter().flatten().collect();
    assert!(manques(&seul).iter().all(|m| m.1.is_empty()), "ni cable ni Wi-Fi : ne pas envoyer de l'un a l'autre");
    assert!(raconte(&[]).starts_with("Aucun composant"));
}

#[test]
fn une_machine_complete_va_bien() {
    let t: Vec<Piece> = [piece(0x1002, 0x1638, (3, 0), true), piece(0x8086, 0x2723, (2, 0x80), true), piece(0xabcd, 1, (1, 8), true)].into_iter().flatten().collect();
    assert!(manques(&t).is_empty());
    assert!(raconte(&t).starts_with("Tous les composants reconnus") && raconte(&t).contains("Le disque a son pilote (abcd:0001)."));
}

#[test]
fn un_pilote_jamais_essaye_n_est_ni_un_manque_ni_une_promesse() {
    let cable = Piece { vendeur: 0x8086, appareil: 0x15fc, role: Role::Cable, pilote: Pilote::JamaisEssaye };
    let t = raconte(&[cable]);
    assert!(t.contains("encore jamais essayé sur ce modèle (Intel 8086:15fc)") && !t.contains("a son pilote"), "{t}");
    let wifi = piece(0x14c3, 0x7961, (2, 0x80), false).unwrap();
    assert!(manques(&[cable, wifi])[0].1.is_empty(), "ne pas y envoyer quelqu'un sans Wi-Fi");
}
