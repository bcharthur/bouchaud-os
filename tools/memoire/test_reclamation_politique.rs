//! Banc hote de la politique de recuperation en arriere-plan (BOUCHAUD_MEM_KRECLAIMD_V1).
#[path = "../../src/kernel/memory/reclamation_politique.rs"]
mod politique;
use politique::*;

#[test]
fn les_filigranes_suivent_la_formule_de_linux() {
    // 1 Gio = 262 144 pages : sqrt(1 048 576 * 16) = 4096 Kio = 1024 pages ; + 1 % / 2 % de la memoire.
    let f = filigranes(262_144);
    assert_eq!(f.min, 1024);
    assert_eq!((f.bas, f.haut), (1024 + 2621, 1024 + 5242));
    // 16 Gio : sqrt(16 777 216 * 16) = 16 384 Kio = 4096 pages.
    assert_eq!(filigranes(4_194_304).min, 4096);
    // Plancher pour une toute petite machine.
    assert_eq!(filigranes(1000).min, 128);
}

#[test]
fn la_racine_entiere_est_exacte() {
    for n in [0u64, 1, 2, 3, 4, 15, 16, 17, 1 << 20, (1 << 40) + 12345, u64::MAX >> 2] {
        let r = racine_entiere(n);
        assert!(r * r <= n && (r + 1).checked_mul(r + 1).map_or(true, |c| c > n), "n={n} r={r}");
    }
}

#[test]
fn on_ne_recupere_rien_tant_que_la_reserve_est_au_dessus_du_seuil_bas() {
    let f = filigranes(262_144);
    assert_eq!(decide(f.bas, f, false), (Decision::Dormir, false));
    assert_eq!(decide(100_000, f, false), (Decision::Dormir, false));
}

#[test]
fn sous_le_seuil_bas_une_campagne_demarre_et_dure_jusqu_au_seuil_haut() {
    let f = filigranes(262_144);
    let (d, actif) = decide(f.bas - 1, f, false);
    assert!(actif);
    assert_eq!(d, Decision::Recuperer((f.haut - (f.bas - 1)).min(LOT_MAX)));
    // Hysteresis : entre bas et haut, une campagne active continue ...
    assert!(matches!(decide(f.bas + 10, f, true), (Decision::Recuperer(_), true)));
    // ... mais une campagne inactive ne demarre pas.
    assert_eq!(decide(f.bas + 10, f, false), (Decision::Dormir, false));
    // Au seuil haut, elle s'arrete.
    assert_eq!(decide(f.haut, f, true), (Decision::Dormir, false));
}

#[test]
fn un_lot_ne_depasse_jamais_la_borne() {
    let f = filigranes(4_194_304);
    match decide(0, f, false) {
        (Decision::Recuperer(n), true) => assert_eq!(n, LOT_MAX),
        autre => panic!("{autre:?}"),
    }
}

#[test]
fn simulation_la_reserve_remonte_sans_depasser_le_seuil_haut_de_plus_d_un_lot() {
    let f = filigranes(262_144);
    let mut libres = 200u64;
    let mut actif = false;
    let mut tours = 0;
    loop {
        let (d, a) = decide(libres, f, actif);
        actif = a;
        match d {
            Decision::Dormir => break,
            Decision::Recuperer(n) => libres += n,
        }
        tours += 1;
        assert!(tours < 100, "ne converge pas");
    }
    assert!(libres >= f.haut && libres <= f.haut + LOT_MAX, "libres={libres}");
}

#[test]
fn la_periode_se_raccourcit_a_l_approche_du_seuil() {
    let f = filigranes(262_144);
    assert_eq!(periode_tics(f.haut * 10, f), 250);
    assert_eq!(periode_tics(f.haut * 4, f), 50);
    assert_eq!(periode_tics(f.haut, f), 10);
    assert_eq!(periode_tics(0, f), 2);
    assert!(periode_tics(0, f) < periode_tics(f.haut * 10, f));
}
