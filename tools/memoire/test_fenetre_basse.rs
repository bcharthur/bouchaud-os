//! BOUCHAUD_FENETRE_BASSE_V1 : ce que la fenetre basse admet et ce qui la ferme.

#[path = "../../src/kernel/memory/fenetre_basse.rs"]
mod fenetre_basse;

use fenetre_basse::{plage_utilisateur, seulement_de_passage, DEBUT, FIN};

const HAUT: (u64, u64) = (0x4000_0000_0000, 0x6000_0000_0000);

#[test]
fn claude_natif_tient_dans_la_fenetre() {
    assert!(plage_utilisateur(0x20_0000, 0x1683_6000, true, HAUT));
    assert!(!plage_utilisateur(0x20_0000, 0x1683_6000, false, HAUT), "fenetre fermee : refus");
}

#[test]
fn le_voisinage_de_zero_est_interdit() {
    for debut in [0, 1, 0x1000, 0x1_0000, DEBUT - 1] {
        assert!(!plage_utilisateur(debut, 1, true, HAUT), "{debut:#x}");
    }
    assert!(!plage_utilisateur(DEBUT - 0x1000, 0x2000, true, HAUT));
    assert!(plage_utilisateur(DEBUT, 0x1000, true, HAUT));
}

#[test]
fn une_plage_ne_traverse_jamais_le_noyau() {
    // Deux bouts utilisateur, le noyau au milieu.
    assert!(!plage_utilisateur(0x20_0000, HAUT.0, true, HAUT));
    assert!(!plage_utilisateur(FIN - 0x1000, 0x2000, true, HAUT));
    assert!(!plage_utilisateur(FIN, 0x1000, true, HAUT));
    assert!(!plage_utilisateur(HAUT.1 - 0x1000, 0x2000, true, HAUT));
    assert!(plage_utilisateur(HAUT.1 - 0x1000, 0x1000, true, HAUT));
}

#[test]
fn longueurs_degenerees() {
    assert!(!plage_utilisateur(HAUT.0, 0, true, HAUT));
    assert!(!plage_utilisateur(HAUT.0, u64::MAX, true, HAUT));
    assert!(!plage_utilisateur(u64::MAX, 2, true, HAUT));
}

/// Trois tables chainees ; `feuille(i)` donne l'entree de dernier niveau.
fn passage(e3: u64, e2: u64, feuille: impl Fn(usize) -> u64) -> bool {
    let (mut pdpt, mut pd, mut pt) = ([0u64; 512], [0u64; 512], [0u64; 512]);
    pdpt[0] = e3;
    pd[1] = e2;
    for (i, e) in pt.iter_mut().enumerate() { *e = feuille(i); }
    let tables = [&pdpt, &pd, &pt];
    seulement_de_passage(0x1000 | 3, &|phys| tables[(phys >> 12) as usize - 1])
}

#[test]
fn entree_absente_ou_de_passage_ouvre() {
    assert!(seulement_de_passage(0, &|_| unreachable!()));
    assert!(passage(0x2003, 0x3003, |i| if i == 5 { 0x20_5003 } else { 0 }));
}

#[test]
fn noyau_grande_page_ou_page_utilisateur_ferment() {
    assert!(!passage(0x2003, 0x3003, |i| if i == 0 { 0x40_0003 } else { 0 }), "noyau BIOS");
    assert!(!passage(0x2003, 0x83, |_| 0), "grande page de 2 Mio");
    assert!(!passage(0x83, 0, |_| 0), "grande page de 1 Gio");
    assert!(!passage(0x2003, 0x3003, |i| if i == 5 { 0x20_5007 } else { 0 }), "page utilisateur");
}
