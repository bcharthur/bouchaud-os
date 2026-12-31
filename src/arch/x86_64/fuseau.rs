//! BOUCHAUD_FUSEAU_PARIS_V1 -- l'heure LOCALE affichee : Europe/Paris.
//!
//! L'affichage ajoutait une constante (UTC+2) : juste l'ete, une heure
//! d'avance tout l'hiver (Trigkey, 8 decembre 2026 : 18:52 affiche a 17:52).
//! Regle de l'Union europeenne : heure d'ete (UTC+2) du dernier dimanche de
//! mars 01:00 UTC au dernier dimanche d'octobre 01:00 UTC, sinon UTC+1.
//!
//! Pur, sans dependance : teste seul (`tools/perf/test_fuseau.rs`).

/// Jours depuis 1970-01-01 (H. Hinnant, « days from civil »).
pub const fn jours_depuis_1970(annee: i64, mois: u32, jour: u32) -> i64 {
    let y = if mois <= 2 { annee - 1 } else { annee };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let m = mois as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + jour as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// (annee, mois, jour) du jour `z` depuis 1970-01-01 : l'inverse.
pub const fn date_de(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// Annee civile (UTC) d'un instant Unix.
const fn annee_de(unix_s: i64) -> i64 {
    date_de(unix_s.div_euclid(86_400)).0
}

/// Instant Unix du dernier dimanche du mois, 01:00 UTC.
const fn dernier_dimanche_1h_utc(annee: i64, mois: u32) -> i64 {
    // Le 31 (mars et octobre en ont 31), puis on recule jusqu'au dimanche.
    let j = jours_depuis_1970(annee, mois, 31);
    let jour_semaine = (j + 4).rem_euclid(7); // 0 = dimanche (1970-01-01 : jeudi)
    (j - jour_semaine) * 86_400 + 3600
}

/// Decalage de Paris par rapport a UTC, en secondes, a l'instant `unix_s`.
pub const fn decalage_paris_s(unix_s: i64) -> i64 {
    let a = annee_de(unix_s);
    if unix_s >= dernier_dimanche_1h_utc(a, 3) && unix_s < dernier_dimanche_1h_utc(a, 10) {
        7200
    } else {
        3600
    }
}
