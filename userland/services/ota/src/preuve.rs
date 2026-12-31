//! `bo-ota --preuve HOTE FICHIER` : la fin de la preuve Internet du noyau
//! (TLS verifie, puis HTTP), jouee en anneau 3. Le resultat est en lignes
//! `cle=nombre` ; `fin=1` clot le fichier.
use std::fmt::Write;
use std::time::Instant;

use bouchaud_tls::{handshake, http};

/// Les codes de `src/net/preuve_internet.rs`.
fn suite(nom: &str) -> u64 {
    match nom {
        "TLS_AES_128_GCM_SHA256" => 0x1301,
        "TLS_AES_256_GCM_SHA384" => 0x1302,
        "TLS_CHACHA20_POLY1305_SHA256" => 0x1303,
        _ => 0xffff,
    }
}
fn groupe(nom: &str) -> u64 { match nom { "x25519" => 1, "secp256r1" => 2, "x25519mlkem768" => 3, _ => 255 } }
fn alpn(nom: &str) -> u64 { match nom { "" => 0, "http/1.1" => 1, "h2" => 2, _ => 255 } }

fn erreur(e: &str) -> u64 {
    let dit = |mots: &[&str]| mots.iter().any(|m| e.contains(m));
    if dit(&["ServerHello", "timeout"]) { 1 }
    else if dit(&["alerte", "alert"]) { 2 }
    else if dit(&["groupe", "suite", "key_share", "ECDHE"]) { 3 }
    else if dit(&["dechiffrement", "flight", "record"]) { 4 }
    else if dit(&["Certificate", "certificat"]) { 5 }
    else if dit(&["Finished"]) { 6 }
    else { 255 }
}

fn mesure(hote: &str) -> String {
    let mut o = String::new();
    let mut dit = |cle: &str, v: u64| { let _ = writeln!(o, "{cle}={v}"); };
    let t = Instant::now();
    let session = crate::web::ouvre(hote).and_then(|flux| handshake::connect(flux, hote, &crate::web::plateforme()).map_err(String::from));
    dit("tls_ms", t.elapsed().as_millis() as u64);
    let mut s = match session {
        Ok(s) => s,
        Err(e) => { dit("tls_ok", 0); dit("tls_erreur", erreur(&e)); return o; }
    };
    dit("tls_ok", 1);
    dit("confiance", s.report.trusted as u64);
    dit("nom", s.report.hostname_ok as u64);
    dit("expire", s.report.expired as u64);
    dit("suite", suite(s.report.cipher_suite));
    dit("groupe", groupe(s.report.kx_group));
    dit("alpn", alpn(&s.alpn));
    let t = Instant::now();
    let requete = format!("GET / HTTP/1.1\r\nHost: {hote}\r\nUser-Agent: Bouchaud-Internet-Proof/1\r\nAccept: text/html,*/*\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n");
    let envoye = s.send_app(requete.as_bytes());
    dit("http_envoye", envoye as u64);
    let brut = if envoye { s.recv_http(1_000_000, http::http_complet) } else { Vec::new() };
    s.close();
    dit("http_ms", t.elapsed().as_millis() as u64);
    dit("http_brut", brut.len() as u64);
    dit("http_complet", http::http_complet(&brut) as u64);
    if let Some(r) = http::analyse(&brut) {
        dit("http_statut", r.statut as u64);
        dit("http_corps", r.corps.len() as u64);
        dit("http_html", r.entete("content-type").is_some_and(|v| v.contains("text/html")) as u64);
    }
    o
}

pub fn joue(hote: &str, fichier: &str) -> i32 {
    let mut o = mesure(hote);
    o.push_str("fin=1\n");
    if let Err(e) = std::fs::write(fichier, o) { println!("BO_OTA_PREUVE ecriture={e}"); return 1; }
    0
}
