//! HTTP(S) de l'agent : la pile TLS du depot (`bouchaud-tls`, les fichiers du
//! noyau), sur un socket Linux, en mode STRICT (BOUCHAUD_TLS_CONFIANCE_V1) :
//! chaine de confiance, nom couvert, certificat valide, a CHAQUE saut, avant
//! l'envoi de toute requete. Jamais de repli de https vers http. Une source
//! declaree `http` (miroir local) reste permise : la decision ne repose que
//! sur la signature du manifeste.
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::fd::AsRawFd;
use std::time::Duration;

use bouchaud_tls::handshake::{self, EtatFlux, Plateforme, Transport};
pub use bouchaud_tls::http::{analyse, date_utc, http_complet, Reponse};

/// Sans un octet recu pendant ce delai, la requete echoue (le lien est
/// coupe) : la reprise de la partie decide de la suite.
const SANS_PROGRES_MS: i32 = 20_000;
const REDIRECTIONS_MAX: usize = 5;

/// Un socket TCP vu comme le transport du handshake.
pub struct Flux {
    s: TcpStream,
    rx: Vec<u8>,
    fin: bool,
    ferme: bool,
}

impl Flux {
    fn lit_un_peu(&mut self) -> bool {
        if self.fin || self.ferme { return false; }
        if !crate::natif::attend_lisible(self.s.as_raw_fd(), SANS_PROGRES_MS) {
            self.ferme = true;
            return false;
        }
        let mut b = [0u8; 16384];
        match self.s.read(&mut b) {
            Ok(0) => { self.fin = true; false }
            Ok(n) => { self.rx.extend_from_slice(&b[..n]); true }
            Err(_) => { self.ferme = true; false }
        }
    }
}

impl Transport for Flux {
    fn fill(&mut self, want: usize) -> bool {
        while self.rx.len() < want {
            if !self.lit_un_peu() { return false; }
        }
        true
    }
    fn rx(&self) -> &[u8] { &self.rx }
    fn take(&mut self, n: usize) -> Vec<u8> {
        let n = n.min(self.rx.len());
        self.rx.drain(..n).collect()
    }
    fn send(&mut self, data: &[u8]) -> bool {
        if self.s.write_all(data).is_err() { self.ferme = true; return false; }
        true
    }
    fn etat(&self) -> EtatFlux {
        EtatFlux { peer_fin: self.fin, closed: self.ferme, rst_seen: false, fin_seen: self.fin }
    }
    fn close(&mut self) {
        let _ = self.s.shutdown(std::net::Shutdown::Both);
        self.ferme = true;
    }
}

/// Pourquoi une requete n'a pas abouti.
#[derive(Debug)]
pub enum Echec {
    /// Le certificat n'a pas ete accepte : la ligne `TLS_REFUS ...`.
    Confiance(String),
    /// DNS, connexion, handshake, lecture : le transport.
    Transport(String),
    /// Reponse illisible ou redirection refusee.
    Protocole(String),
}

struct Url { https: bool, hote: String, port: u16, chemin: String }

fn decoupe(url: &str) -> Option<Url> {
    let (https, reste) = if let Some(r) = url.strip_prefix("https://") { (true, r) }
        else if let Some(r) = url.strip_prefix("http://") { (false, r) } else { return None };
    let (autorite, chemin) = match reste.find('/') { Some(i) => (&reste[..i], &reste[i..]), None => (reste, "/") };
    let (hote, port) = match autorite.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (autorite, if https { 443 } else { 80 }),
    };
    if hote.is_empty() { return None; }
    Some(Url { https, hote: hote.to_string(), port, chemin: chemin.to_string() })
}

/// L'horloge de la validation X.509 : `clock_gettime(CLOCK_REALTIME)` (le
/// noyau la tient de la RTC), en AAAAMMJJhhmmss UTC.
pub fn maintenant_stamp() -> u64 {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    bouchaud_tls::http::stamp_unix(s)
}

fn connecte(u: &Url) -> Result<Flux, Echec> {
    let adresse = (u.hote.as_str(), u.port).to_socket_addrs()
        .map_err(|e| Echec::Transport(format!("dns hote={} erreur={}", u.hote, e)))?
        .find(|a| a.is_ipv4())
        .ok_or_else(|| Echec::Transport(format!("dns hote={} aucune_adresse_ipv4", u.hote)))?;
    let s = TcpStream::connect_timeout(&adresse, Duration::from_secs(20))
        .map_err(|e| Echec::Transport(format!("connexion {}:{} erreur={}", u.hote, u.port, e)))?;
    let _ = s.set_nodelay(true);
    Ok(Flux { s, rx: Vec::new(), fin: false, ferme: false })
}

pub fn plateforme() -> Plateforme {
    Plateforme { aleatoire: crate::natif::aleatoire, maintenant: maintenant_stamp() }
}

/// Une connexion nue vers le port 443 de `hote`.
pub fn ouvre(hote: &str) -> Result<Flux, String> {
    connecte(&Url { https: true, hote: hote.into(), port: 443, chemin: "/".into() }).map_err(|e| format!("{e:?}"))
}

/// `plage` : premier et dernier octet voulus.
fn requete(u: &Url, plage: Option<(u64, u64)>) -> String {
    let plage = plage.map(|(a, b)| format!("Range: bytes={}-{}\r\n", a, b)).unwrap_or_default();
    format!("GET {} HTTP/1.1\r\nHost: {}\r\n{plage}User-Agent: bouchaud-ota/1\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n",
        u.chemin, u.hote)
}

/// Une requete, une connexion (`Connection: close`) : la fin du corps est
/// soit Content-Length, soit chunked, soit la fermeture.
fn une_requete(u: &Url, max: usize, plage: Option<(u64, u64)>) -> Result<Reponse, Echec> {
    let mut flux = connecte(u)?;
    let brut = if u.https {
        let mut sess = handshake::connect(flux, &u.hote,
            &plateforme())
            .map_err(|e| Echec::Transport(format!("handshake hote={} erreur={}", u.hote, e)))?;
        let r = &sess.report;
        if !(r.trusted && r.hostname_ok && !r.expired) {
            let ligne = format!("TLS_REFUS confiance={} nom={} expire={} ({}, CN={})",
                r.trusted, r.hostname_ok, r.expired, r.detail, r.subject_cn);
            sess.close();
            return Err(Echec::Confiance(ligne));
        }
        if !sess.send_app(requete(u, plage).as_bytes()) {
            return Err(Echec::Transport("envoi_requete".into()));
        }
        // Borne : en-tetes + corps maximal + marge de cadrage chunked.
        let r = sess.recv_http(max + 64 * 1024, http_complet);
        sess.close();
        r
    } else {
        if !flux.send(requete(u, plage).as_bytes()) { return Err(Echec::Transport("envoi_requete".into())); }
        while !http_complet(&flux.rx) && flux.rx.len() <= max + 64 * 1024 {
            if !flux.lit_un_peu() { break; }
        }
        std::mem::take(&mut flux.rx)
    };
    if brut.is_empty() { return Err(Echec::Transport("reponse_vide".into())); }
    analyse(&brut).ok_or_else(|| Echec::Protocole("reponse_illisible".into()))
}

/// GET avec redirections (chacune repasse par la confiance stricte ; https
/// vers http est refuse).
pub fn get(url: &str, max: usize) -> Result<Reponse, Echec> { get_plage(url, max, None) }

pub fn get_plage(url: &str, max: usize, plage: Option<(u64, u64)>) -> Result<Reponse, Echec> {
    let mut courante = url.to_string();
    for _ in 0..=REDIRECTIONS_MAX {
        let u = decoupe(&courante).ok_or_else(|| Echec::Protocole(format!("url_invalide {}", courante)))?;
        let r = une_requete(&u, max, plage)?;
        if matches!(r.statut, 301 | 302 | 303 | 307 | 308) {
            let cible = r.entete("location").ok_or_else(|| Echec::Protocole("redirection_sans_location".into()))?.to_string();
            let suivante = if cible.starts_with("http://") || cible.starts_with("https://") {
                cible
            } else if cible.starts_with('/') {
                format!("{}://{}:{}{}", if u.https { "https" } else { "http" }, u.hote, u.port, cible)
            } else {
                return Err(Echec::Protocole("redirection_relative_non_geree".into()));
            };
            if u.https && suivante.starts_with("http://") {
                return Err(Echec::Protocole("redirection_https_vers_http_refusee".into()));
            }
            courante = suivante;
            continue;
        }
        return Ok(r);
    }
    Err(Echec::Protocole("trop_de_redirections".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        let u = decoupe("https://10.0.2.2:8443/rel/manifest").unwrap();
        assert!(u.https && u.hote == "10.0.2.2" && u.port == 8443 && u.chemin == "/rel/manifest");
        let u = decoupe("https://github.com/o/r/releases/latest/download").unwrap();
        assert_eq!((u.port, u.chemin.as_str()), (443, "/o/r/releases/latest/download"));
        assert!(decoupe("ftp://x/y").is_none());
    }
}
