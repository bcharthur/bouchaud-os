//! BOUCHAUD_SITE_V1 : parler a un site sans s'occuper des couches.
//!
//! * session : une connexion chiffree sert a toutes les demandes ; le serveur
//!   l'a refermee entre-temps, elle se rouvre ;
//! * presentation : une reponse compressee arrive decompressee, controlee, et
//!   jamais plus grande que la limite demandee ;
//! * application : lire et envoyer, sans jamais envoyer deux fois.

use crate::capacite::{Error, Result};
use crate::encodage::inflate;
use crate::reseau::{Network, Reponse, Secure};
use bouchaud_tls::http;
use std::io::Write;
use std::time::{Duration, Instant};

/// Au-dela, un serveur a pu raccrocher : un envoi prend une connexion neuve.
const FRAICHE: Duration = Duration::from_secs(4);

pub struct Site { reseau: Network, ouverte: Option<(Secure, Instant)>, max: usize }

impl Site {
    /// La reponse a une redirection est rendue telle quelle : elle mene peut-etre
    /// ou la personne n'a rien permis. `destination` est au manifeste ; la personne est interrogee la premiere fois.
    pub fn vers(destination: &str) -> Result<Site> { Ok(Site { reseau: Network::vers(destination)?, ouverte: None, max: 8 << 20 }) }

    /// La taille au-dela de laquelle une reponse est refusee, decompressee (8 Mio au depart).
    pub fn max(mut self, octets: usize) -> Site { self.max = octets; self }

    pub fn lis(&mut self, chemin: &str) -> Result<Reponse> { self.demande("GET", chemin, &[], None) }

    /// Envoie `corps`. Une panne apres l'envoi est rendue, jamais retentee : le
    /// serveur l'a peut-etre recu.
    pub fn envoie(&mut self, chemin: &str, genre: &str, corps: &[u8]) -> Result<Reponse> {
        self.demande("POST", chemin, &[("Content-Type", genre)], Some(corps))
    }

    /// `entetes` : en plus de ceux que la bibliotheque pose.
    pub fn demande(&mut self, methode: &str, chemin: &str, entetes: &[(&str, &str)], corps: Option<&[u8]>) -> Result<Reponse> {
        let demande = requete(&self.reseau.hote, methode, chemin, entetes, corps).ok_or(Error::Invalide)?;
        // Lire deux fois ne change rien ; envoyer deux fois, si.
        let repetable = matches!(methode, "GET" | "HEAD") && corps.is_none();
        if let Some((mut s, quand)) = self.ouverte.take() {
            if repetable || quand.elapsed() < FRAICHE {
                match self.echange(&mut s, &demande, methode == "HEAD") {
                    Ok((r, suite)) => { if suite { self.ouverte = Some((s, Instant::now())); } return Ok(r); }
                    Err((Error::Ferme, true)) if repetable => {}
                    Err((e, _)) => return Err(e),
                }
            }
        }
        let mut s = self.reseau.securise()?;
        let (r, suite) = self.echange(&mut s, &demande, methode == "HEAD").map_err(|(e, _)| e)?;
        if suite { self.ouverte = Some((s, Instant::now())); }
        Ok(r)
    }

    /// La reponse, et si la connexion peut resservir. L'erreur dit si RIEN n'etait
    /// encore arrive. `tete` : la reponse annonce un corps qu'elle n'envoie pas.
    fn echange(&self, s: &mut Secure, demande: &[u8], tete: bool) -> std::result::Result<(Reponse, bool), (Error, bool)> {
        s.write_all(demande).map_err(|_| (s.panne(), true))?;
        let mut brut = Vec::new();
        let complete = loop {
            match s.bloc() {
                Ok(Some(b)) => brut.extend_from_slice(&b),
                Ok(None) if brut.is_empty() => return Err((Error::Ferme, true)),
                Ok(None) => break false,
                Err(e) => return Err((e, brut.is_empty())),
            }
            if brut.len() > self.max.saturating_add(64 << 10) { return Err((Error::TropGrand, false)); }
            if if tete { http::entetes_complets(&brut) } else { http::http_complet(&brut) } { break true; }
        };
        lue(&brut, complete, tete, self.max).map_err(|e| (e, false))
    }
}

fn propre(t: &str) -> bool { !t.chars().any(|c| c.is_control()) }
fn mot(t: &str) -> bool { !t.is_empty() && t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') }

/// La demande, ou rien si l'un de ses morceaux pouvait en glisser une autre.
fn requete(hote: &str, methode: &str, chemin: &str, entetes: &[(&str, &str)], corps: Option<&[u8]>) -> Option<Vec<u8>> {
    if !mot(methode) || !chemin.starts_with('/') || !propre(chemin) || chemin.contains(' ') { return None; }
    const POSES: [&str; 7] = ["accept", "host", "connection", "content-length", "transfer-encoding", "accept-encoding", "user-agent"];
    if entetes.iter().any(|(n, v)| !mot(n) || !propre(v) || POSES.contains(&n.to_ascii_lowercase().as_str())) { return None; }
    let mut t = format!("{methode} {chemin} HTTP/1.1\r\nHost: {hote}\r\nUser-Agent: bo/1\r\nAccept: */*\r\nAccept-Encoding: gzip\r\nConnection: keep-alive\r\n");
    for (n, v) in entetes { t += &format!("{n}: {v}\r\n"); }
    if let Some(c) = corps { t += &format!("Content-Length: {}\r\n", c.len()); }
    t += "\r\n";
    let mut o = t.into_bytes();
    o.extend_from_slice(corps.unwrap_or_default());
    Some(o)
}

/// `complete` : le cadrage dit que tout est la ; sinon le serveur a DIT sa fin.
fn lue(brut: &[u8], complete: bool, tete: bool, max: usize) -> Result<(Reponse, bool)> {
    let mut r = http::analyse(brut).ok_or(Error::Invalide)?;
    let annoncee = r.entete("content-length").is_some() || r.entete("transfer-encoding").is_some();
    if !complete && annoncee { return Err(Error::Ferme); }
    match r.entete("content-encoding").map(str::to_ascii_lowercase).as_deref() {
        // Rien n'est venu, et rien ne devait venir.
        _ if tete || matches!(r.statut, 204 | 304) => r.corps.clear(),
        None | Some("identity") => {}
        Some("gzip" | "x-gzip") => {
            if r.corps.is_empty() { return Err(Error::Invalide); }
            r.corps = inflate::gzip_decode_verifie(&r.corps, max).map_err(|e| if e == "gzip_trop_grand" { Error::TropGrand } else { Error::Invalide })?;
        }
        Some(_) => return Err(Error::Invalide),
    }
    if r.corps.len() > max { return Err(Error::TropGrand); }
    let garde = complete && brut.starts_with(b"HTTP/1.1") && !r.entete("connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
    Ok((r, garde))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rien_ne_se_glisse_dans_une_demande() {
        let r = requete("exemple.org", "POST", "/a?b=c", &[("X-Cle", "1")], Some(b"corps")).unwrap();
        let t = String::from_utf8(r).unwrap();
        assert!(t.starts_with("POST /a?b=c HTTP/1.1\r\nHost: exemple.org\r\n") && t.ends_with("X-Cle: 1\r\nContent-Length: 5\r\n\r\ncorps"));
        for (m, c) in [("GET /x", "/"), ("", "/"), ("GET", "x"), ("GET", "/a b"), ("GET", "/a\r\nX: y")] {
            assert!(requete("h", m, c, &[], None).is_none(), "{m} {c}");
        }
        for e in [("X y", "1"), ("X", "1\r\nY: 2"), ("Host", "autre"), ("content-length", "0"), ("Transfer-Encoding", "chunked")] {
            assert!(requete("h", "GET", "/", &[e], None).is_none(), "{e:?}");
        }
    }

    #[test]
    fn la_connexion_ne_ressert_que_si_tout_est_dit() {
        let ok = |r: &[u8], complete| lue(r, complete, false, 100).map(|(r, garde)| (r.corps, garde));
        let (r, garde) = lue(b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 900\r\n\r\n", true, true, 100).unwrap();
        assert!(r.corps.is_empty() && garde && r.entete("content-length") == Some("900"), "HEAD");
        assert_eq!(ok(b"HTTP/1.1 304 Not Modified\r\nContent-Encoding: gzip\r\n\r\n", true), Ok((vec![], true)));
        assert_eq!(ok(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nab", true), Ok((b"ab".to_vec(), true)));
        assert_eq!(ok(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: Close\r\n\r\nab", true), Ok((b"ab".to_vec(), false)));
        assert_eq!(ok(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nab", true), Ok((b"ab".to_vec(), false)));
        assert_eq!(ok(b"HTTP/1.1 200 OK\r\n\r\nab", false), Ok((b"ab".to_vec(), false)));
        assert_eq!(ok(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nab", false), Err(Error::Ferme));
        assert_eq!(ok(b"HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: 2\r\n\r\nab", true), Err(Error::Invalide));
        assert_eq!(ok(b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 2\r\n\r\nab", true), Err(Error::Invalide));
    }
}
