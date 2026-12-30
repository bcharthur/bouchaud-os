//! Ce que voit le telephone : une page, un fichier a prendre, un a donner. HTTP/1.1
//! nu, une demande par connexion.

use std::io::{self, Read, Write};

pub const ENVOI_MAX: u64 = 2 << 30;
const TETE_MAX: usize = 16 << 10;

#[derive(Debug, PartialEq, Eq)]
pub enum Demande { Page, Prendre, Donner { nom: String, taille: u64 }, Rien }

/// La demande, et les premiers octets du corps deja arrives.
pub fn lis(s: &mut impl Read, code: &str) -> io::Result<(Demande, Vec<u8>)> {
    let mut tout = Vec::new();
    let fin = loop {
        if let Some(i) = tout.windows(4).position(|w| w == b"\r\n\r\n") { break i; }
        if tout.len() > TETE_MAX { return Err(io::ErrorKind::InvalidData.into()); }
        let mut b = [0; 4096];
        let n = s.read(&mut b)?;
        if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
        tout.extend_from_slice(&b[..n]);
    };
    let corps = tout.split_off(fin + 4);
    Ok((comprend(&String::from_utf8_lossy(&tout), code), corps))
}

fn comprend(tete: &str, code: &str) -> Demande {
    let mut lignes = tete.split("\r\n");
    let mut mots = lignes.next().unwrap_or("").split(' ');
    let (methode, chemin) = (mots.next().unwrap_or(""), mots.next().unwrap_or(""));
    // Sans le code, rien ne dit seulement qu'il y a quelque chose ici.
    let Some(suite) = chemin.strip_prefix('/').and_then(|c| c.strip_prefix(code)) else { return Demande::Rien };
    match (methode, suite) {
        ("GET", "" | "/") => Demande::Page,
        ("GET", "/prendre") => Demande::Prendre,
        ("POST", s) => {
            let taille = lignes.filter_map(|l| l.split_once(':')).find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse().ok()).filter(|&t| t <= ENVOI_MAX);
            match (s.strip_prefix("/donner?nom="), taille) {
                (Some(nom), Some(taille)) => Demande::Donner { nom: nom_sur(&decode(nom)), taille },
                _ => Demande::Rien,
            }
        }
        _ => Demande::Rien,
    }
}

fn decode(t: &str) -> String {
    let (mut o, b) = (Vec::new(), t.as_bytes());
    let mut i = 0;
    while i < b.len() {
        let hexa = (b[i] == b'%').then(|| t.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        o.push(hexa.unwrap_or(b[i]));
        i += if hexa.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&o).into_owned()
}

fn encode(t: &str) -> String {
    t.bytes().map(|c| if c.is_ascii_alphanumeric() || b"-._".contains(&c) { (c as char).to_string() } else { format!("%{c:02X}") }).collect()
}

/// Un nom propose par un autre appareil : jamais un chemin, jamais cache.
pub fn nom_sur(t: &str) -> String {
    let n: String = t.rsplit(['/', '\\']).next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
    let mut n = n.trim().trim_start_matches('.').to_string();
    while n.len() > 120 { n.remove(n.char_indices().nth(n.chars().count() / 2).map_or(0, |(i, _)| i)); }
    if n.is_empty() { "Fichier reçu".into() } else { n }
}

pub fn taille(o: u64) -> String {
    match o {
        0..1000 => format!("{o} octets"),
        1000..1_000_000 => format!("{} Ko", o / 1000),
        1_000_000..1_000_000_000 => format!("{},{} Mo", o / 1_000_000, o / 100_000 % 10),
        _ => format!("{},{} Go", o / 1_000_000_000, o / 100_000_000 % 10),
    }
}

fn html(t: &str) -> String { t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

const COMMUN: &str = "Connection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n";

pub fn repond(s: &mut impl Write, statut: &str, genre: &str, corps: &[u8]) -> io::Result<()> {
    s.write_all(format!("HTTP/1.1 {statut}\r\nContent-Type: {genre}; charset=utf-8\r\nContent-Length: {}\r\n{COMMUN}\r\n", corps.len()).as_bytes())?;
    s.write_all(corps)
}

pub fn tete_fichier(nom: &str, taille: u64) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {taille}\r\n\
        Content-Disposition: attachment; filename*=UTF-8''{}\r\n{COMMUN}\r\n", encode(nom))
}

/// `a_prendre` : le fichier pose par la personne devant l'ordinateur.
pub fn page(code: &str, a_prendre: Option<(&str, u64)>) -> String {
    let prendre = a_prendre.map_or(String::new(), |(nom, octets)| format!(
        "<a class=b href=\"/{code}/prendre\">Prendre « {} »<small>{}</small></a>", html(nom), taille(octets)));
    PAGE.replace("@PRENDRE", &prendre).replace("@CODE", code)
}

const PAGE: &str = r##"<!doctype html><html lang=fr><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<title>Relais</title><style>
*{box-sizing:border-box}body{margin:0;min-height:100vh;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:16px;padding:24px;
font:17px system-ui,sans-serif;background:#1a1218;color:#f4eef2}h1{margin:0;font-size:28px}p{margin:0;color:#b9adb6;text-align:center;max-width:22em}
.b{display:block;width:100%;max-width:360px;padding:18px;border:0;border-radius:16px;background:#c455d4;color:#1a1218;font-weight:600;font-size:17px;text-align:center;text-decoration:none;cursor:pointer;overflow-wrap:anywhere}
.b small{display:block;font-weight:400;margin-top:4px}label.b{background:#3a2f38;color:#f4eef2}input{position:absolute;opacity:0;width:1px;height:1px}input:focus+span{text-decoration:underline}
progress{width:100%;max-width:360px;height:8px;accent-color:#c455d4}</style>
<h1>Relais</h1><p>Entre ce téléphone et votre ordinateur, sur votre réseau. Rien ne passe par Internet, mais rien n'est chiffré : évitez les Wi-Fi publics.</p>@PRENDRE
<label class=b><input type=file id=f multiple><span>Donner des fichiers à l'ordinateur</span></label><progress id=p max=1 value=0 hidden></progress><p id=m role=status></p>
<script>
const f=document.getElementById('f'),p=document.getElementById('p'),m=document.getElementById('m');
function donne(x){return new Promise((ok,non)=>{const r=new XMLHttpRequest;r.open('POST','/@CODE/donner?nom='+encodeURIComponent(x.name));
r.upload.onprogress=e=>{if(e.lengthComputable)p.value=e.loaded/e.total};r.onload=()=>r.status==200?ok():non(r.responseText);r.onerror=non;r.send(x)})}
f.onchange=async()=>{p.hidden=false;let n=0,t=[...f.files];try{for(const x of t){m.textContent='Envoi de '+x.name;p.value=0;await donne(x);n++}
m.textContent=n>1?n+' fichiers arrivés.':'Fichier arrivé.'}catch(e){m.textContent="L'envoi s'est interrompu"+(typeof e=='string'?' : '+e+'.':". L'ordinateur dit peut-être pourquoi.")}p.hidden=true;f.value=''}
</script></html>"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seul_le_code_ouvre() {
        let c = |t: &str| comprend(t, "abcd2345");
        assert_eq!(c("GET /abcd2345 HTTP/1.1\r\nHost: x"), Demande::Page);
        assert_eq!(c("GET /abcd2345/prendre HTTP/1.1"), Demande::Prendre);
        for t in ["GET / HTTP/1.1", "GET /abcd234 HTTP/1.1", "GET /abcd2345x HTTP/1.1", "GET /ABCD2345 HTTP/1.1", "PUT /abcd2345 HTTP/1.1", "", "GET", "GET /abcd2345/../etc HTTP/1.1"] {
            assert_eq!(c(t), Demande::Rien, "{t}");
        }
        assert_eq!(c("POST /abcd2345/donner?nom=%C3%A9t%C3%A9.jpg HTTP/1.1\r\ncontent-LENGTH: 12"), Demande::Donner { nom: "été.jpg".into(), taille: 12 });
        // Sans longueur, ou trop long : refuse avant d'en lire un octet.
        assert_eq!(c("POST /abcd2345/donner?nom=a HTTP/1.1"), Demande::Rien);
        assert_eq!(c("POST /abcd2345/donner?nom=a HTTP/1.1\r\nContent-Length: 99999999999"), Demande::Rien);
    }

    #[test]
    fn un_nom_recu_n_est_jamais_un_chemin() {
        for (t, n) in [("../../etc/passwd", "passwd"), ("C:\\a\\b.txt", "b.txt"), (".cache", "cache"), ("...", "Fichier reçu"), ("a/", "Fichier reçu"), ("a\n\0b", "ab"), (" x ", "x")] {
            assert_eq!(nom_sur(t), n);
        }
        assert!(nom_sur(&"é".repeat(500)).len() <= 120);
        assert_eq!(decode("%"), "%");
        assert_eq!(decode("%zz%41é%4"), "%zzAé%4");
        assert_eq!(decode(&encode("l'été/à 100%.txt")), "l'été/à 100%.txt");
    }

    #[test]
    fn la_page_ne_laisse_pas_un_nom_devenir_du_code() {
        let p = page("k", Some(("<script>\"&", 1_234_567)));
        assert!(p.contains("&lt;script&gt;&quot;&amp;") && p.contains("1,2 Mo") && !p.contains('@'));
        assert!(!page("k", None).contains("href=\"/k/prendre\""));
        assert!(!tete_fichier("a\r\nX: y\".txt", 3).contains("X: y"));
    }

    #[test]
    fn une_tete_coupee_ou_sans_fin_s_arrete() {
        assert!(lis(&mut &b"GET /k HTTP/1.1\r\n"[..], "k").is_err());
        assert!(lis(&mut &vec![b'a'; 1 << 20][..], "k").is_err());
        let (d, corps) = lis(&mut &b"POST /k/donner?nom=a HTTP/1.1\r\nContent-Length: 3\r\n\r\nab"[..], "k").unwrap();
        assert_eq!((d, corps), (Demande::Donner { nom: "a".into(), taille: 3 }, b"ab".to_vec()));
    }
}
