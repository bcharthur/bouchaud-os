//! Lire une reponse HTTP/1.1, et l'heure qu'attend la validation X.509. PUR ;
//! sert l'agent de mise a jour et les applications natives (`bo`).
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Une reponse HTTP : code, en-tetes (noms en minuscules), corps.
pub struct Reponse {
    pub statut: u16,
    pub entetes: Vec<(String, String)>,
    pub corps: Vec<u8>,
}

impl Reponse {
    /// `nom` en minuscules.
    pub fn entete(&self, nom: &str) -> Option<&str> {
        self.entetes.iter().find(|(k, _)| k == nom).map(|(_, v)| v.as_str())
    }
}

/// Secondes Unix -> (annee, mois, jour, heure, minute, seconde), UTC.
pub fn date_utc(s: u64) -> (u64, u64, u64, u64, u64, u64) {
    let jours = (s / 86_400) as i64;
    let r = s % 86_400;
    // Algorithme « civil from days » (H. Hinnant).
    let z = jours + 719_468;
    let ere = z.div_euclid(146_097);
    let doe = z - ere * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let jour = doy - (153 * mp + 2) / 5 + 1;
    let mois = if mp < 10 { mp + 3 } else { mp - 9 };
    let annee = yoe + ere * 400 + if mois <= 2 { 1 } else { 0 };
    (annee as u64, mois as u64, jour as u64, r / 3600, (r / 60) % 60, r % 60)
}

/// `date_utc`, en AAAAMMJJhhmmss (`validate::stamp`).
pub fn stamp_unix(s: u64) -> u64 {
    let (a, mo, j, h, mi, se) = date_utc(s);
    super::validate::stamp(a, mo, j, h, mi, se)
}

/// Les en-tetes sont-ils tous la ? Une reponse a HEAD s'arrete avec eux.
pub fn entetes_complets(r: &[u8]) -> bool { fin_entetes(r).is_some() }

/// Une reponse HTTP/1.1 est-elle complete ?
pub fn http_complet(r: &[u8]) -> bool {
    let Some(fin) = fin_entetes(r) else { return false };
    let tete = String::from_utf8_lossy(&r[..fin]).to_ascii_lowercase();
    // Ces reponses-la n'ont jamais de corps.
    if matches!(tete.split_whitespace().nth(1), Some("204" | "304")) { return true; }
    // Les morceaux l'emportent sur une longueur annoncee en plus (RFC 9112, 6.3),
    // comme dans `analyse` : sinon un corps coupe passerait pour entier.
    if tete.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked")) {
        return dechunk(&r[fin + 4..]).map(|(_, complet)| complet).unwrap_or(false);
    }
    if let Some(n) = tete.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()) {
        return r.len() - (fin + 4) >= n;
    }
    false
}

fn fin_entetes(r: &[u8]) -> Option<usize> {
    r.windows(4).position(|w| w == b"\r\n\r\n")
}

/// (corps, complet) d'un corps chunked ; None : mal forme.
fn dechunk(mut d: &[u8]) -> Option<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    loop {
        let Some(eol) = d.windows(2).position(|w| w == b"\r\n") else { return Some((out, false)) };
        let taille = core::str::from_utf8(&d[..eol]).ok()?.split(';').next()?.trim();
        let n = usize::from_str_radix(taille, 16).ok()?;
        d = &d[eol + 2..];
        // Les lignes de fin, puis une vide : la reponse suivante commence apres elles.
        if n == 0 { return Some((out, d.starts_with(b"\r\n") || fin_entetes(d).is_some())); }
        if d.len().saturating_sub(2) < n { out.extend_from_slice(&d[..d.len().min(n)]); return Some((out, false)); }
        out.extend_from_slice(&d[..n]);
        d = &d[n + 2..];
    }
}

pub fn analyse(brut: &[u8]) -> Option<Reponse> {
    let fin = fin_entetes(brut)?;
    let tete = core::str::from_utf8(&brut[..fin]).ok()?;
    let mut lignes = tete.split("\r\n");
    let statut: u16 = lignes.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let entetes: Vec<(String, String)> = lignes
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())))
        .collect();
    let reste = &brut[fin + 4..];
    let chunked = entetes.iter().any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"));
    let corps = if chunked {
        dechunk(reste)?.0
    } else if let Some(n) = entetes.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<usize>().ok()) {
        // Un corps COURT (fermeture avant Content-Length) est rendu tel quel :
        // l'appelant le voit tronque et reprend la partie.
        reste[..reste.len().min(n)].to_vec()
    } else {
        reste.to_vec()
    };
    Some(Reponse { statut, entetes, corps })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_utc_connue() {
        assert_eq!(date_utc(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(date_utc(1_763_000_000), (2025, 11, 13, 2, 13, 20));
        assert_eq!(date_utc(951_782_400), (2000, 2, 29, 0, 0, 0));
    }

    #[test]
    fn cadrage_http() {
        let r = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nabcde";
        assert!(http_complet(r));
        assert!(!http_complet(&r[..r.len() - 1]));
        assert!(http_complet(b"HTTP/1.1 204 No Content\r\nServer: x\r\n\r\n"));
        let c = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert!(http_complet(c));
        assert_eq!(analyse(c).unwrap().corps, b"abcde");
        // Le dernier morceau est vide, mais sa fin n'est pas encore la.
        for manque in 1..=2 { assert!(!http_complet(&c[..c.len() - manque]), "{manque}"); }
        let suite = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n0\r\nX: 1\r\n\r\n";
        assert!(http_complet(suite) && !http_complet(&suite[..suite.len() - 2]));
        // Une taille demesuree n'est ni complete ni une panique.
        assert!(!http_complet(b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\nabc"));
        assert!(!http_complet(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nabc"));
        // Corps tronque : rendu court, jamais complete d'octets inventes.
        let t = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc";
        assert_eq!(analyse(t).unwrap().corps, b"abc");
    }

    #[test]
    fn une_taille_de_morceau_demesuree_est_un_morceau_incomplet() {
        for taille in ["ffffffffffffffff", "fffffffffffffff0", "1ffffffffffffffffffff", "7fffffffffffffff"] {
            let brut = alloc::format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{taille}\r\nabc\r\n0\r\n\r\n");
            assert!(!http_complet(brut.as_bytes()));
            assert!(analyse(brut.as_bytes()).map_or(true, |r| r.corps.len() < brut.len()));
        }
    }

    #[test]
    fn une_reponse_abimee_rend_la_main() {
        let mut e = 0x1234_5678_9abc_def1u64;
        let mut r = move || { e ^= e << 13; e ^= e >> 7; e ^= e << 17; e as usize };
        let saines: [&[u8]; 3] = [
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;e=1\r\n<html\r\n1\r\n>\r\n0\r\n\r\n",
            b"HTTP/1.1 302 Found\r\nLocation: //a/b\r\nSet-Cookie: a=b\r\nContent-Length: 9\r\n\r\nabcdefghi",
            "HTTP/1.1 200 OK\r\nabcdefghij\u{e9}: 1\r\nContent-Type: text/html\r\n\r\n<p>".as_bytes(),
        ];
        for _ in 0..60_000 {
            let mut o = saines[r() % saines.len()].to_vec();
            for _ in 0..1 + r() % 5 {
                let i = r() % o.len();
                match r() % 3 {
                    0 => o[i] = r() as u8,
                    1 => o[i] = [0, 255, b':', b' ', b';', b'\n', b'f', 0xc3][r() % 8],
                    _ => o.insert(i, r() as u8),
                }
            }
            if r() % 8 == 0 { let l = r() % o.len(); o.truncate(l); }
            let _ = http_complet(&o);
            let _ = analyse(&o).map(|r| r.entete("location").is_some());
        }
    }
}
