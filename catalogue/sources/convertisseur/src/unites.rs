//! Les unites et leur calcul : rien ici ne touche a la fenetre.

/// Nom, symbole, facteur vers l'unite de base du genre, decalage (degres).
pub type Unite = (&'static str, &'static str, f64, f64);

pub const GENRES: [(&str, &[Unite]); 6] = [
    ("Longueur", &[("Mètre", "m", 1.0, 0.0), ("Kilomètre", "km", 1000.0, 0.0), ("Centimètre", "cm", 0.01, 0.0), ("Pouce", "po", 0.0254, 0.0), ("Pied", "pi", 0.3048, 0.0), ("Mille", "mi", 1609.344, 0.0)]),
    ("Masse", &[("Kilogramme", "kg", 1.0, 0.0), ("Gramme", "g", 0.001, 0.0), ("Tonne", "t", 1000.0, 0.0), ("Livre", "lb", 0.45359237, 0.0), ("Once", "oz", 0.028349523125, 0.0)]),
    ("Degrés", &[("Celsius", "°C", 1.0, 273.15), ("Fahrenheit", "°F", 5.0 / 9.0, 459.67), ("Kelvin", "K", 1.0, 0.0)]),
    ("Volume", &[("Litre", "l", 1.0, 0.0), ("Millilitre", "ml", 0.001, 0.0), ("Mètre cube", "m³", 1000.0, 0.0), ("Tasse", "tasse", 0.25, 0.0), ("Gallon américain", "gal", 3.785411784, 0.0)]),
    ("Vitesse", &[("Kilomètre par heure", "km/h", 1.0 / 3.6, 0.0), ("Mètre par seconde", "m/s", 1.0, 0.0), ("Mille par heure", "mi/h", 0.44704, 0.0), ("Nœud", "nd", 1852.0 / 3600.0, 0.0)]),
    ("Données", &[("Mégaoctet", "Mo", 1e6, 0.0), ("Gigaoctet", "Go", 1e9, 0.0), ("Téraoctet", "To", 1e12, 0.0), ("Gibioctet", "Gio", 1073741824.0, 0.0), ("Mégabit", "Mbit", 125000.0, 0.0)]),
];

pub fn convertis(genre: usize, de: usize, vers: usize, v: f64) -> f64 {
    let (a, b) = (GENRES[genre].1[de], GENRES[genre].1[vers]);
    if de == vers { v } else { (v + a.3) * a.2 / b.2 - b.3 }
}

/// « 1 234,5 » comme « 1234.5 ».
pub fn lis(t: &str) -> Option<f64> {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).map(|c| if c == ',' { '.' } else { c }).collect();
    let forme = !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'-');
    t.parse().ok().filter(|v: &f64| forme && v.is_finite())
}

/// Sept chiffres utiles, une virgule, et des milliers qui se lisent.
pub fn ecris(v: f64) -> String {
    if v == 0.0 { return "0".into(); }
    if !(1e-6..1e15).contains(&v.abs()) { return format!("{v:.3e}").replace('.', ","); }
    let avant = v.abs().log10().floor() as i32 + 1;
    let t = format!("{:.*}", (7 - avant).clamp(0, 12) as usize, v.abs());
    let (entier, reste) = t.split_once('.').unwrap_or((&t, ""));
    let mut s = String::from(if v < 0.0 { "-" } else { "" });
    for (i, c) in entier.chars().enumerate() {
        if i > 0 && (entier.len() - i) % 3 == 0 { s.push('\u{202f}'); }
        s.push(c);
    }
    let reste = reste.trim_end_matches('0');
    if !reste.is_empty() { s.push(','); s.push_str(reste); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trouve(genre: &str, de: &str, vers: &str, v: f64) -> String {
        let g = GENRES.iter().position(|g| g.0 == genre).unwrap();
        let u = |s: &str| GENRES[g].1.iter().position(|u| u.1 == s).unwrap();
        ecris(convertis(g, u(de), u(vers), v))
    }

    #[test]
    fn des_valeurs_connues() {
        assert_eq!(trouve("Longueur", "mi", "km", 1.0), "1,609344");
        assert_eq!(trouve("Longueur", "po", "cm", 1.0), "2,54");
        assert_eq!(trouve("Masse", "lb", "g", 1.0), "453,5924");
        assert_eq!(trouve("Degrés", "°C", "°F", 100.0), "212");
        assert_eq!(trouve("Degrés", "°F", "°C", -40.0), "-40");
        assert_eq!(trouve("Degrés", "K", "°C", 0.0), "-273,15");
        assert_eq!(trouve("Vitesse", "nd", "km/h", 10.0), "18,52");
        assert_eq!(trouve("Données", "Gio", "Mo", 1.0), "1\u{202f}073,742");
    }

    #[test]
    fn aller_et_retour() {
        for (g, (nom, unites)) in GENRES.iter().enumerate() {
            for a in 0..unites.len() { for b in 0..unites.len() {
                let r = convertis(g, b, a, convertis(g, a, b, 12.5));
                assert!((r - 12.5).abs() < 1e-9, "{nom} {a} {b} : {r}");
            } }
        }
    }

    #[test]
    fn on_lit_ce_que_la_personne_ecrit() {
        assert_eq!((lis("1 234,5"), lis("-3"), lis("0.5")), (Some(1234.5), Some(-3.0), Some(0.5)));
        for non in ["", "abc", "1e9", "nan", "inf", "1,2,3", "-"] { assert_eq!(lis(non), None, "{non}"); }
    }
}
