//! TLS 1.3 from-scratch (HTTPS) pour Bouchaud OS.
//!
//! Pile cryptographique ecrite a la main (aucune dependance externe) :
//!   - SHA-256 / HMAC / HKDF (`sha256`) et SHA-384/SHA-512 (`sha512`)
//!   - AES-128/256 + GCM AEAD (`aes`, `gcm`)
//!   - X25519 + ML-KEM-768 (`x25519`, `mlkem`, `sha3`), pour qu'une conversation
//!     enregistree aujourd'hui ne s'ouvre pas avec un ordinateur quantique
//!   - ECDHE et ECDSA P-256/P-384 (`p256`, `p384`)
//!   - RSA + bignum (`bignum`, `rsa`)
//!   - ASN.1/DER + X.509 + validation de chaine (`asn1`, `x509`, `roots`)
//!   - CSPRNG (`rng`)
//!   - handshake et couche record TLS 1.3 (`handshake`, `record`)

pub mod sha256;
pub mod sha512;
pub mod hash;
pub mod aes;
pub mod gcm;
pub mod chacha;
pub mod x25519;
pub mod sha3;
pub mod mlkem;
pub mod ec;
pub mod p256;
pub mod p384;
pub mod bignum;
pub mod rsa;
pub mod asn1;
pub mod x509;
pub mod roots;
pub mod validate;
pub mod record;
pub mod alert;
pub mod handshake;
pub mod rng;

use alloc::string::String;
use alloc::vec::Vec;

/// BOUCHAUD_TLS_PARTAGE_V1 -- la pile TLS est partagee avec l'anneau 3
/// (`system/tls-core`, agent OTA) : les modules ci-dessus n'empruntent rien au
/// noyau. Le noyau leur fournit son transport (TcpConn), son aleatoire et son
/// horloge ici.
impl handshake::Transport for crate::net::tcp::TcpConn {
    fn fill(&mut self, want: usize) -> bool { crate::net::tcp::TcpConn::fill(self, want) }
    fn rx(&self) -> &[u8] { crate::net::tcp::TcpConn::rx(self) }
    fn take(&mut self, n: usize) -> Vec<u8> { crate::net::tcp::TcpConn::take(self, n) }
    fn send(&mut self, data: &[u8]) -> bool { crate::net::tcp::TcpConn::send(self, data) }
    fn send_no_pump(&mut self, data: &[u8]) -> bool { crate::net::tcp::TcpConn::send_no_pump(self, data) }
    fn etat(&self) -> handshake::EtatFlux {
        handshake::EtatFlux { peer_fin: self.peer_fin, closed: self.closed, rst_seen: self.rst_seen, fin_seen: self.fin_seen }
    }
    fn close(&mut self) { crate::net::tcp::TcpConn::close(self) }
}

/// Une session TLS du noyau.
pub type Session = handshake::Session<crate::net::tcp::TcpConn>;

/// Date RTC courante, en AAAAMMJJhhmmss (`validate::stamp`).
pub fn now_stamp() -> u64 {
    let dt = crate::arch::x86_64::rtc::now_utc();
    validate::stamp(dt.year as u64, dt.month as u64, dt.day as u64, dt.hour as u64, dt.minute as u64, dt.second as u64)
}

/// L'aleatoire et l'heure du noyau, pour un handshake.
pub fn plateforme() -> handshake::Plateforme {
    handshake::Plateforme { aleatoire: rng::fill, maintenant: now_stamp() }
}

/// Handshake client sur une connexion TCP du noyau.
pub fn connecte(conn: crate::net::tcp::TcpConn, hostname: &str) -> Result<Session, &'static str> {
    use crate::net::tableau::Mesure::*;
    let resultat = handshake::connect(conn, hostname, &plateforme());
    if let Ok(s) = &resultat {
        TlsOk.note();
        if confiance_ok(&s.report) { Confiance.note(); }
        if s.alpn == "h2" { H2.note(); }
    } else { TlsErreur.note(); }
    resultat
}

/// Versions TLS.
pub const TLS_1_2: u16 = 0x0303;
pub const TLS_1_3: u16 = 0x0304;

/// Lance tous les auto-tests crypto et renvoie le nombre de tests OK / total.
/// Affiche le detail (commande `tls-selftest`).
pub fn selftest() {
    let tests: &[(&str, fn() -> Result<(), &'static str>)] = &[
        ("SHA-256/HMAC/HKDF", sha256::selftest),
        ("SHA-384/SHA-512", sha512::selftest),
        ("HMAC/HKDF SHA-256/SHA-384", hash::selftest),
        ("AES-128/256", aes::selftest),
        ("AES-GCM", gcm::selftest),
        ("ChaCha20-Poly1305", chacha::selftest),
        ("X25519", x25519::selftest),
        ("SHA-3", sha3::selftest),
        ("ML-KEM-768 (FIPS 203)", mlkem::selftest),
        ("P-256/ECDSA", p256::selftest),
        ("P-384/ECDSA", p384::selftest),
        ("RSA PKCS#1v1.5 + PSS", rsa::selftest),
        ("Alertes TLS (RFC 8446)", alert::selftest),
        ("HPACK (RFC 7541)", crate::net::hpack::selftest),
        ("X.509 (parsing racines)", x509_selftest),
    ];
    let mut ok = 0;
    for (name, f) in tests {
        match f() {
            Ok(()) => { println!("  [OK]   {}", name); ok += 1; }
            Err(e) => { println!("  [FAIL] {} : {}", name, e); }
        }
    }
    println!("tls-selftest : {}/{} modules crypto valides", ok, tests.len());
}

// Verifie que les racines embarquees se parsent et qu'au moins une racine
// auto-signee verifie sa propre signature (preuve du chemin RSA/ECDSA + X.509).
fn x509_selftest() -> Result<(), &'static str> {
    let parsed = roots::parsed();
    if parsed.len() != roots::count() {
        return Err("racine non parsable");
    }
    let mut self_signed_ok = 0;
    for c in &parsed {
        if c.subject == c.issuer && x509::verify_signed_by(c, &c.pubkey) {
            self_signed_ok += 1;
        }
    }
    if self_signed_ok == 0 {
        return Err("aucune racine auto-signee verifiee");
    }
    Ok(())
}

/// Etat d'implementation, pour les messages utilisateur.
pub fn status() -> &'static str {
    "TLS 1.3 (X25519/AES-128/256-GCM/ChaCha20-Poly1305 + SHA-256/384 + X.509 RSA/ECDSA P-256/P-384)"
}

/// Reponse HTTPS brute : banniere TLS + octets HTTP dechiffres.
pub struct HttpsFetchResult {
    pub banner: Vec<String>,
    pub raw: Vec<u8>,
}

/// Resultat d'une requete HTTPS : lignes a afficher.
pub fn https_get(hostname: &str, port: u16, path: &str) -> Vec<String> {
    let r = https_fetch(hostname, port, path);
    let mut out = r.banner;
    if r.raw.is_empty() {
        if !out.iter().any(|l| l.contains("reponse vide")) {
            out.push("reponse vide (chiffree)".into());
        }
        return out;
    }

    // Decode la reponse (dechunk + decompression gzip/deflate) via net::http.
    let (status, body) = match crate::net::http::parse_response(&r.raw) {
        Some(resp) => (resp.status_line, resp.body),
        None => {
            let mut s = String::new();
            for &b in r.raw.iter().take_while(|&&b| b != b'\r' && b != b'\n') { s.push(b as char); }
            (s, r.raw.clone())
        }
    };
    out.push(status);
    let mut line = String::new();
    for &b in &body {
        match b {
            b'\n' => { out.push(core::mem::take(&mut line)); if out.len() > 200 { break; } }
            b'\r' => {}
            0x20..=0x7e => line.push(b as char),
            _ => line.push('.'),
        }
    }
    if !line.is_empty() { out.push(line); }
    out
}

/// Recupere une URL HTTPS et renvoie les octets HTTP dechiffres.
/// Utilise par `wget`/`https` et par le navigateur, pour permettre le suivi
/// des redirections et le decodage `chunked` dans `net::http`.
pub fn https_fetch(hostname: &str, port: u16, path: &str) -> HttpsFetchResult {
    let first = https_fetch_once(hostname, port, path, false);
    if !first.raw.is_empty() || hostname.starts_with("www.") || hostname.matches('.').count() != 1 {
        return first;
    }

    // Petit comportement navigateur : si l'apex reste muet apres un TLS valide,
    // retente www.<host>. Cela aide google.com -> www.google.com sans casser
    // les domaines avec plusieurs labels.
    use alloc::format;
    let www = format!("www.{}", hostname);
    let retry = https_fetch_once(&www, port, path, false);
    if !retry.raw.is_empty() { return retry; }
    first
}

// ── Pool keep-alive HTTPS ─────────────────────────────────────────────────────
// Une page moderne charge des dizaines de sous-ressources, souvent reparties
// sur PLUSIEURS hotes (ex. Google sert son HTML depuis www.google.com mais
// ses scripts/CSS depuis www.gstatic.com — un choix deliberement fait pour
// paralleliser les telechargements dans un vrai navigateur). Chaque handshake
// TLS coute plusieurs milliers de Mc (DH + signatures + AEAD) ; avec un pool a
// UNE seule place, chaque bascule d'hote fermait la session de l'hote
// precedent et repayait un handshake complet a son retour — sur une page
// html+xjs+gstatic+css+gstatic, ca fait un handshake par sous-ressource au
// lieu d'un seul par hote. On garde desormais plusieurs sessions vivantes en
// parallele (une par hote:port recent), evincees en FIFO seulement si le pool
// est plein. Mono-thread (boucle GUI).
struct Pooled { host: String, port: u16, sess: Session }
static mut HTTPS_POOL: Option<Vec<Pooled>> = None;
const HTTPS_POOL_MAX: usize = 4;

fn pool_take(host: &str, port: u16) -> Option<Session> {
    unsafe {
        let slot = &mut *core::ptr::addr_of_mut!(HTTPS_POOL);
        let pool = slot.as_mut()?;
        let pos = pool.iter().position(|p| p.host == host && p.port == port)?;
        let p = pool.remove(pos);
        if p.sess.is_alive() { return Some(p.sess); }
    }
    None
}

fn pool_put(host: &str, port: u16, sess: Session) {
    use alloc::string::ToString;
    unsafe {
        let slot = &mut *core::ptr::addr_of_mut!(HTTPS_POOL);
        let pool = slot.get_or_insert_with(Vec::new);
        // Remplace une eventuelle session deja ouverte pour ce meme hote.
        if let Some(pos) = pool.iter().position(|p| p.host == host && p.port == port) {
            let mut old = pool.remove(pos);
            old.sess.close();
        }
        // N'evince que si le pool est plein (FIFO, le plus ancien d'abord) —
        // les autres hotes restent vivants pour etre reutilises juste apres.
        while pool.len() >= HTTPS_POOL_MAX {
            let mut old = pool.remove(0);
            old.sess.close();
        }
        pool.push(Pooled { host: host.to_string(), port, sess });
    }
}

/// Ferme et vide toutes les sessions keep-alive en attente (rechargement
/// force / arret).
pub fn pool_clear() {
    unsafe {
        let slot = &mut *core::ptr::addr_of_mut!(HTTPS_POOL);
        if let Some(pool) = slot.as_mut() { for mut old in pool.drain(..) { old.sess.close(); } }
    }
}

// Construit la requete GET HTTP/1.1 (keep-alive) pour le navigateur.
fn build_request(hostname: &str, path: &str) -> alloc::string::String {
    use alloc::format;
    format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36\r\nAccept: text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8\r\nAccept-Language: fr-FR,fr;q=0.9,en-US;q=0.8,en;q=0.7\r\nAccept-Encoding: gzip, deflate\r\nUpgrade-Insecure-Requests: 1\r\nSec-Fetch-Dest: document\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Site: none\r\nSec-Fetch-User: ?1\r\nConnection: keep-alive\r\n\r\n",
        path, hostname
    )
}

// Le serveur demande-t-il la fermeture de la connexion (HTTP/1.1) ?
fn wants_close(raw: &[u8]) -> bool {
    let head_len = crate::net::http::body_offset(raw).unwrap_or(raw.len());
    let head = &raw[..head_len];
    // Cherche "connection: close" (insensible a la casse) dans les en-tetes.
    let needle = b"connection:";
    let lower: Vec<u8> = head.iter().map(|b| b.to_ascii_lowercase()).collect();
    if let Some(pos) = lower.windows(needle.len()).position(|w| w == needle) {
        let rest = &lower[pos + needle.len()..];
        let eol = rest.iter().position(|&b| b == b'\r' || b == b'\n').unwrap_or(rest.len());
        return rest[..eol].windows(5).any(|w| w == b"close");
    }
    false
}

/// BOUCHAUD_TLS_CONFIANCE_V1 -- HTTPS qui EXIGE une chaine de confiance
/// complete, le nom d'hote couvert et un certificat non expire, AVANT d'envoyer
/// la moindre requete ; une session du pool keep-alive est soumise a la meme
/// exigence (elle a pu etre ouverte par le navigateur, qui accepte `[TLS !]`).
/// Pas de repli `www.` : l'appelant nomme exactement l'hote qu'il veut.
/// Refus : `raw` vide et une ligne `TLS_REFUS ...` dans `banner`.
pub fn https_fetch_confiance(hostname: &str, port: u16, path: &str) -> HttpsFetchResult {
    https_fetch_once(hostname, port, path, true)
}

fn confiance_ok(r: &handshake::CertReport) -> bool {
    r.trusted && r.hostname_ok && !r.expired
}

fn https_fetch_once(hostname: &str, port: u16, path: &str, exige_confiance: bool) -> HttpsFetchResult {
    use crate::net::tableau::Mesure::*;
    let r = requete_https(hostname, port, path, exige_confiance);
    Https.note();
    if r.raw.is_empty() { VideHttps.note(); }
    OctetsHttps.ajoute(r.raw.len() as u64);
    r
}

fn requete_https(hostname: &str, port: u16, path: &str, exige_confiance: bool) -> HttpsFetchResult {
    use alloc::format;
    use alloc::string::ToString;

    let mut banner: Vec<String> = Vec::new();

    // 1) Reutilisation keep-alive : si une session vivante existe pour cet hote,
    //    on envoie directement la requete sans refaire de handshake TLS.
    if let Some(mut sess) = pool_take(hostname, port) {
        // Une session non fiable n'est jamais reutilisee quand la confiance est exigee.
        if !exige_confiance || confiance_ok(&sess.report) {
            let req = build_request(hostname, path);
            if sess.send_app(req.as_bytes()) {
                let raw = sess.recv_http(8_000_000, crate::net::http::is_complete);
                if !raw.is_empty() && crate::net::http::is_complete(&raw) {
                    crate::net::tableau::Mesure::Reemploi.note();
                    crate::dlog!(crate::diag::Cat::Net, "keep-alive HIT {} ({}o)", hostname, raw.len());
                    if sess.is_alive() && !wants_close(&raw) { pool_put(hostname, port, sess); }
                    else { sess.close(); }
                    banner.push(format!("[keep-alive] {} {}o", hostname, raw.len()));
                    return HttpsFetchResult { banner, raw };
                }
            }
        }
        // Connexion morte/incomplete (ou non fiable) : on l'abandonne et on rouvre proprement.
        sess.close();
    }

    let ip = match crate::net::resolve(hostname) {
        Some(ip) => ip,
        None => {
            banner.push(format!("DNS: echec pour {}", hostname));
            return HttpsFetchResult { banner, raw: Vec::new() };
        }
    };

    let conn = match crate::net::tcp::TcpConn::connect(ip, port) {
        Some(c) => c,
        None => {
            banner.push(format!("connexion TCP echouee vers {}:{}", hostname, port));
            return HttpsFetchResult { banner, raw: Vec::new() };
        }
    };

    let mut sess = match connecte(conn, hostname) {
        Ok(s) => s,
        Err(e) => {
            banner.push(format!("handshake TLS echoue: {}", e));
            return HttpsFetchResult { banner, raw: Vec::new() };
        }
    };

    if exige_confiance && !confiance_ok(&sess.report) {
        let r = &sess.report;
        banner.push(format!(
            "TLS_REFUS confiance={} nom={} expire={} ({}, CN={})",
            r.trusted, r.hostname_ok, r.expired, r.detail, r.subject_cn,
        ));
        sess.close();
        return HttpsFetchResult { banner, raw: Vec::new() };
    }
    let r = &sess.report;
    let lock = if confiance_ok(r) { "[TLS OK]" } else { "[TLS !]" };
    let alpn = sess.alpn.clone();
    banner.push(format!(
        "{} {} (CN={}, suite={}, groupe={}, alpn={})",
        lock, r.detail, r.subject_cn, r.cipher_suite, r.kx_group,
        if alpn.is_empty() { "http/1.1" } else { alpn.as_str() },
    ));

    // Si le serveur a choisi HTTP/2 via ALPN, on parle h2 (frames + HPACK) et on
    // re-synthetise une reponse HTTP/1.1 brute pour le decodage commun.
    if alpn == "h2" {
        let mut trace: Vec<String> = Vec::new();
        let raw = crate::net::http2::fetch(&mut sess, hostname, path, &mut trace);
        sess.close();
        match raw {
            Some(raw) if !raw.is_empty() => return HttpsFetchResult { banner, raw },
            _ => {
                banner.push("HTTP/2 : reponse vide".to_string());
                for line in trace {
                    banner.push(format!("  {}", line));
                    if banner.len() >= 24 { break; }
                }
                return HttpsFetchResult { banner, raw: Vec::new() };
            }
        }
    }

    let req = build_request(hostname, path);

    let mut trace: Vec<String> = Vec::new();
    trace.push(format!(
        "post_finished: rx={} peer_fin={} closed={} rst={} fin_seen={}",
        sess.post_finished_rx, sess.post_finished_peer_fin, sess.post_finished_closed,
        sess.post_finished_rst, sess.post_finished_fin_seen,
    ));
    let sent = sess.send_app(req.as_bytes());
    trace.push(format!(
        "send_app: sent={} rx={} peer_fin={} closed={} rst={} fin_seen={}",
        sent, sess.conn.rx().len(), sess.conn.peer_fin, sess.conn.closed, sess.conn.rst_seen, sess.conn.fin_seen,
    ));
    // Lit une reponse HTTP complete (cadree) puis CONSERVE la session pour les
    // sous-ressources suivantes du meme hote, si le serveur garde la connexion.
    let raw = sess.recv_http(8_000_000, crate::net::http::is_complete);
    if !raw.is_empty() && crate::net::http::is_complete(&raw) && sess.is_alive() && !wants_close(&raw) {
        pool_put(hostname, port, sess);
    } else {
        sess.close();
    }

    if raw.is_empty() {
        banner.push("reponse vide (chiffree)".to_string());
        for line in trace {
            banner.push(format!("  {}", line));
            if banner.len() >= 24 { break; }
        }
    }

    HttpsFetchResult { banner, raw }
}

fn find_body(resp: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i + 3 < resp.len() {
        if resp[i] == b'\r' && resp[i + 1] == b'\n' && resp[i + 2] == b'\r' && resp[i + 3] == b'\n' {
            return Some(i + 4);
        }
        i += 1;
    }
    None
}
