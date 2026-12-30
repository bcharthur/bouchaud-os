//! Ou le demarrage courant commence a ecrire dans l'anneau de la boite noire.
//! BOUCHAUD_BLACKBOX_DEPART_V1
//!
//! Chaque demarrage numerote ses enregistrements depuis 1 et les posait a la
//! place `numero % places` : il ecrasait donc le debut du volume, ou se trouve,
//! des que le precedent a fait le tour, la FIN de sa trace. Releve sur le
//! Trigkey le 2026-12-23 : redemarrage inexplique a 13 h 56, et les cinq
//! dernieres minutes deja recouvertes a 14 h 02.
//!
//! Sans dependance : `tools/blackbox/test_blackbox_depart.rs` l'exerce sur l'hote.

/// La place qui suit le dernier enregistrement du dernier demarrage. `lit` rend
/// (demarrage, numero) d'une place, ou rien si elle est vide ou illisible.
///
/// Un demarrage occupe des places consecutives aux numeros consecutifs : la fin
/// de chaque suite se trouve par dichotomie, une quinzaine de lectures.
pub fn place_de_depart(places: u64, mut lit: impl FnMut(u64) -> Option<(u64, u64)>) -> u64 {
    const SUITES_MAX: usize = 64;
    let mut place = 0;
    let mut derniere = (0, 0);
    let mut depart = 0;
    for _ in 0..SUITES_MAX {
        if place >= places { break; }
        let Some((demarrage, numero)) = lit(place) else { break };
        // [dedans, dehors[ : le premier appartient a la suite, pas le second.
        let (mut dedans, mut dehors) = (0, places - place);
        while dehors - dedans > 1 {
            let milieu = dedans + (dehors - dedans) / 2;
            if lit(place + milieu) == Some((demarrage, numero.wrapping_add(milieu))) {
                dedans = milieu;
            } else {
                dehors = milieu;
            }
        }
        place += dehors;
        let fin = (demarrage, numero.wrapping_add(dedans));
        if fin > derniere {
            derniere = fin;
            depart = place % places;
        }
    }
    depart
}

/// BOUCHAUD_BLACKBOX_COFFRE_V1 : les dernieres places du volume, hors de
/// l'anneau. Un demarrage recouvre l'anneau en une dizaine de minutes : la
/// panique qui l'a precede y etait perdue (Trigkey, 30 decembre 2026).
pub const COFFRE: u64 = 64;

/// Les places de l'anneau, coffre retire. Un volume minuscule n'a pas de coffre.
pub fn places_anneau(places: u64) -> u64 {
    if places > 4 * COFFRE { places - COFFRE } else { places }
}

/// Combien d'enregistrements garder, juste avant `depart`, si le demarrage
/// precedent a fini par une erreur fatale ; zero sinon. `lit` rend
/// (demarrage, fatal) d'une place de l'anneau.
pub fn fin_a_garder(anneau: u64, depart: u64, mut lit: impl FnMut(u64) -> Option<(u64, bool)>) -> u64 {
    if anneau <= COFFRE { return 0; }
    let (mut dernier, mut n, mut fatal) = (None, 0, false);
    for k in 1..=COFFRE {
        let Some((demarrage, f)) = lit((depart + anneau - k) % anneau) else { break };
        if *dernier.get_or_insert(demarrage) != demarrage { break; }
        fatal |= f;
        n = k;
    }
    if fatal { n } else { 0 }
}
