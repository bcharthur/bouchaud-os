// BOUCHAUD_SOMMEIL_PROFOND_V1 -- jusqu'ou un coeur au repos doit dormir.
//
// `hlt` n'est que le premier etage (C1) : l'horloge du coeur s'arrete, pas sa
// tension. Quinze coeurs qui « dorment » ainsi mangent le budget de puissance du
// seizieme, qui calcule : Trigkey, 25/12/2026, puce a sa limite (34 W) bureau au
// repos, et un calcul seul a 3,8 GHz sur une puce qui monte a 4,4.
//
// Regle pure, sans materiel : `tools/smp/test_sommeil_profond.rs`.

/// Etages : 1 `hlt`, 2 (18 us pour en sortir), 3 (350 us).
const ETAGE_LEGER: u8 = 1;
/// Un etage ne rapporte que si le coeur dort nettement plus longtemps que ce
/// qu'il faut pour en sortir.
const SEUIL_C2_NS: u64 = 100_000;
const SEUIL_C3_NS: u64 = 2_000_000;

/// L'etage du prochain sommeil. `habitude_ns` : duree habituelle des derniers
/// ([`habitude`]) ; `echeance_ns` : ce qui reste avant l'echeance connue.
fn etage_sommeil(permis: u8, habitude_ns: u64, echeance_ns: u64) -> u8 {
    let attendu = habitude_ns.min(echeance_ns);
    if permis >= 3 && attendu >= SEUIL_C3_NS { 3 }
    else if permis >= 2 && attendu >= SEUIL_C2_NS { 2 }
    else { ETAGE_LEGER }
}

/// Moyenne glissante qui BAISSE vite et monte lentement : une rafale de courts
/// sommeils (une video, un reseau) ne doit pas payer 18 us a chacun.
fn habitude(avant_ns: u64, dernier_ns: u64) -> u64 {
    if dernier_ns < avant_ns { avant_ns / 2 + dernier_ns / 2 } else { avant_ns - avant_ns / 8 + dernier_ns / 8 }
}
