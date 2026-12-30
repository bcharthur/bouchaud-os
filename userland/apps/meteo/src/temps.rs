//! Ce que dit le service, et comment on le dit a une personne. PUR.

use crate::json::Json;

#[derive(Clone, Debug, PartialEq)]
pub struct Lieu { pub nom: String, pub precision: String, pub latitude: f64, pub longitude: f64 }

#[derive(Clone, Debug, PartialEq)]
pub struct Jour { pub date: String, pub code: u8, pub max: f64, pub min: f64 }

#[derive(Clone, Debug, PartialEq)]
pub struct Temps { pub quand: String, pub degres: f64, pub code: u8, pub vent: f64, pub jour: bool, pub jours: Vec<Jour> }

/// Ce qu'on dessine d'un ciel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ciel { Clair, Voile, Couvert, Brouillard, Pluie, Neige, Orage }

/// Les codes de l'Organisation meteorologique mondiale.
pub fn ciel(code: u8) -> (Ciel, &'static str) {
    match code {
        0 => (Ciel::Clair, "Ciel clair"),
        1 | 2 => (Ciel::Voile, "Peu nuageux"),
        3 => (Ciel::Couvert, "Couvert"),
        45 | 48 => (Ciel::Brouillard, "Brouillard"),
        51..=57 => (Ciel::Pluie, "Bruine"),
        61..=67 => (Ciel::Pluie, "Pluie"),
        71..=77 => (Ciel::Neige, "Neige"),
        80..=82 => (Ciel::Pluie, "Averses"),
        85 | 86 => (Ciel::Neige, "Averses de neige"),
        95..=99 => (Ciel::Orage, "Orage"),
        _ => (Ciel::Couvert, "Temps inconnu"),
    }
}

/// Une ville peut porter n'importe quel nom : dans une adresse, tout octet qui
/// n'est pas une lettre ou un chiffre s'ecrit en hexadecimal.
pub fn cherche(ville: &str) -> String {
    let nom: String = ville.trim().bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("/v1/search?name={nom}&count=6&language=fr&format=json")
}

/// Deux decimales, un kilometre : assez pour le temps qu'il fait.
pub fn demande(l: &Lieu) -> String {
    format!("/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,weather_code,wind_speed_10m,is_day\
        &daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=5", l.latitude, l.longitude)
}

/// Un texte venu d'Internet s'affiche sur une ligne, et court.
fn propre(t: &str) -> String { t.chars().filter(|c| !c.is_control()).take(80).collect() }

pub fn lieux(o: &[u8]) -> Option<Vec<Lieu>> {
    let j = Json::lit(o)?;
    // Sans resultat, le service ne met pas de liste.
    Some(j.champ("results").map_or(&[][..], Json::liste).iter().filter_map(|r| {
        let texte = |n: &str| r.champ(n).and_then(Json::texte).map(propre).filter(|t| !t.is_empty());
        let nombre = |n: &str, max: f64| r.champ(n).and_then(Json::nombre).filter(|v| v.abs() <= max);
        Some(Lieu {
            nom: texte("name")?,
            precision: [texte("admin1"), texte("country")].into_iter().flatten().collect::<Vec<_>>().join(", "),
            latitude: nombre("latitude", 90.0)?,
            longitude: nombre("longitude", 180.0)?,
        })
    }).take(6).collect())
}

pub fn temps(o: &[u8]) -> Option<Temps> {
    let j = Json::lit(o)?;
    let (c, d) = (j.champ("current")?, j.champ("daily")?);
    let code = |v: &Json| v.nombre().filter(|n| (0.0..256.0).contains(n)).map(|n| n as u8);
    let degres = |v: &Json| v.nombre().filter(|n| n.abs() < 100.0);
    let colonne = |n: &str| d.champ(n).map_or(&[][..], Json::liste);
    let jours = colonne("time").iter().zip(colonne("weather_code")).zip(colonne("temperature_2m_max")).zip(colonne("temperature_2m_min"))
        .filter_map(|(((t, w), max), min)| Some(Jour {
            date: t.texte().filter(|t| date(t).is_some())?.into(), code: code(w)?, max: degres(max)?, min: degres(min)?,
        })).take(5).collect();
    Some(Temps {
        quand: c.champ("time")?.texte().filter(|t| date(t).is_some() && t.len() == 16 && t.is_ascii())?.into(),
        degres: degres(c.champ("temperature_2m")?)?,
        code: code(c.champ("weather_code")?)?,
        vent: c.champ("wind_speed_10m")?.nombre().filter(|v| (0.0..1000.0).contains(v))?,
        jour: c.champ("is_day").and_then(Json::nombre) != Some(0.0),
        jours,
    })
}

/// `2026-12-30...` : (annee, mois, jour).
fn date(t: &str) -> Option<(u32, u32, u32)> {
    let n = |a: usize, b: usize| t.get(a..b).filter(|s| s.bytes().all(|c| c.is_ascii_digit())).and_then(|s| s.parse::<u32>().ok());
    let (a, m, j) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    ((1..=12).contains(&m) && (1..=31).contains(&j) && a > 0).then_some((a, m, j))
}

pub fn jour_de_semaine(t: &str) -> &'static str {
    let Some((a, m, j)) = date(t) else { return "" };
    // Sakamoto.
    let a = if m < 3 { a - 1 } else { a };
    let decalage = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][m as usize - 1];
    ["Dim.", "Lun.", "Mar.", "Mer.", "Jeu.", "Ven.", "Sam."][((a + a / 4 - a / 100 + a / 400 + decalage + j) % 7) as usize]
}

/// « 30 déc. à 10:15 ».
pub fn quand_lisible(t: &str) -> String {
    let Some((_, m, j)) = date(t) else { return String::new() };
    let mois = ["janv.", "févr.", "mars", "avril", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."][m as usize - 1];
    format!("{j} {mois} à {}", t.get(11..).unwrap_or(""))
}

/// Au degre : personne ne sent un dixieme. Jamais « -0° ».
pub fn degres(d: f64) -> String { format!("{}°", d.round() as i32) }

pub fn range(l: &Lieu) -> Vec<u8> { format!("{}\n{}\n{}\n{}\n", l.nom, l.precision, l.latitude, l.longitude).into_bytes() }

pub fn relit(o: &[u8]) -> Option<Lieu> {
    let mut l = std::str::from_utf8(o).ok()?.lines();
    let (nom, precision) = (l.next().filter(|n| !n.is_empty())?, l.next()?);
    let mut nombre = |max: f64| l.next()?.parse::<f64>().ok().filter(|v| v.abs() <= max);
    Some(Lieu { nom: nom.into(), precision: precision.into(), latitude: nombre(90.0)?, longitude: nombre(180.0)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREVISION: &str = r#"{"latitude":48.85,"current":{"time":"2026-12-30T10:15","temperature_2m":-0.4,"weather_code":61,"wind_speed_10m":16.1,"is_day":1},
        "daily":{"time":["2026-12-30","2026-12-31","2027-01-01"],"weather_code":[80,3,95],"temperature_2m_max":[10.4,8.4,null],"temperature_2m_min":[8.4,5.5,4.5]}}"#;

    #[test]
    fn la_prevision_se_lit_et_un_jour_incomplet_se_tait() {
        let t = temps(PREVISION.as_bytes()).unwrap();
        assert_eq!((t.quand.as_str(), t.code, t.jour, t.jours.len()), ("2026-12-30T10:15", 61, true, 2));
        assert_eq!((degres(t.degres), degres(t.jours[0].max)), ("0°".into(), "10°".into()));
        assert_eq!(quand_lisible(&t.quand), "30 déc. à 10:15");
        for (a, b) in [("10:15", "é"), ("-0.4", "\"chaud\""), ("-0.4", "4000"), ("\"current\"", "\"x\""), ("2026-12-30T", "2026-99-30T")] {
            assert!(temps(PREVISION.replacen(a, b, 1).as_bytes()).is_none(), "{b}");
        }
    }

    #[test]
    fn les_villes_se_cherchent_et_se_gardent() {
        assert_eq!(cherche(" Saint-Étienne&count=99 "), "/v1/search?name=Saint%2D%C3%89tienne%26count%3D99&count=6&language=fr&format=json");
        let v = lieux(br#"{"results":[{"name":"Paris","latitude":48.85341,"longitude":2.3488,"admin1":"Ile\nde","country":"France"},
            {"name":"","latitude":1,"longitude":1},{"name":"Loin","latitude":948,"longitude":2}]}"#).unwrap();
        assert_eq!(v, [Lieu { nom: "Paris".into(), precision: "Ilede, France".into(), latitude: 48.85341, longitude: 2.3488 }]);
        assert!(demande(&v[0]).starts_with("/v1/forecast?latitude=48.85&longitude=2.35&"));
        assert_eq!(relit(&range(&v[0])).as_ref(), Some(&v[0]));
        assert!(relit(b"abime").is_none() && relit(b"a\nb\n1\nNaN\n").is_none());
        assert_eq!(lieux(br#"{"generationtime_ms":0.4}"#), Some(vec![]));
        assert_eq!(lieux(b"<html>"), None);
    }

    #[test]
    fn les_jours_ont_le_bon_nom() {
        for (d, n) in [("2026-12-30", "Mer."), ("2027-01-01", "Ven."), ("2024-02-29", "Jeu."), ("2000-01-01", "Sam."), ("x", "")] {
            assert_eq!(jour_de_semaine(d), n);
        }
        assert!((0..=255).all(|c| !ciel(c).1.is_empty()));
    }
}
