//! La session face a un vrai serveur (`openssl s_server`) : changement de cle,
//! coupure, record falsifie. La fin dite : `tools/ci/banc_reseau_sur.py`.
use bouchaud_tls::handshake::{connect, EtatFlux, Plateforme, Session, Transport};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::Duration;

struct Prise { s: TcpStream, rx: Vec<u8>, fin: bool }
impl Transport for Prise {
    fn fill(&mut self, n: usize) -> bool {
        while self.rx.len() < n && !self.fin {
            let mut b = [0; 4096];
            match self.s.read(&mut b) { Ok(n) if n > 0 => self.rx.extend(&b[..n]), _ => self.fin = true }
        }
        self.rx.len() >= n
    }
    fn rx(&self) -> &[u8] { &self.rx }
    fn take(&mut self, n: usize) -> Vec<u8> { self.rx.drain(..n).collect() }
    fn send(&mut self, d: &[u8]) -> bool { self.s.write_all(d).is_ok() }
    fn etat(&self) -> EtatFlux { EtatFlux { peer_fin: self.fin, closed: self.fin, ..Default::default() } }
    fn close(&mut self) { let _ = self.s.shutdown(Shutdown::Both); }
}

struct Serveur { p: Child, dit: ChildStdin, port: u16, d: PathBuf }
impl Drop for Serveur { fn drop(&mut self) { let _ = self.p.kill(); let _ = self.p.wait(); let _ = std::fs::remove_dir_all(&self.d); } }

/// `suite` : chacune des trois que la pile connait.
fn serveur(nom: &str, suite: &str) -> Serveur {
    let d = std::env::temp_dir().join(format!("bo-tls-{}-{nom}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let (cle, cert) = (d.join("cle"), d.join("cert"));
    assert!(Command::new("openssl").args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2",
        "-subj", "/CN=localhost", "-keyout"]).arg(&cle).arg("-out").arg(&cert).stderr(Stdio::null()).status().unwrap().success());
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut p = Command::new("openssl").args(["s_server", "-tls1_3", "-ciphersuites", suite, "-accept", &port.to_string(), "-key"]).arg(&cle)
        .arg("-cert").arg(&cert).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let dit = p.stdin.take().unwrap();
    Serveur { p, dit, port, d }
}

fn joint(port: u16) -> Session<Prise> {
    let s = (0..100).find_map(|_| TcpStream::connect(("127.0.0.1", port)).ok().or_else(|| { std::thread::sleep(Duration::from_millis(50)); None })).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let hasard = |o: &mut [u8]| std::fs::File::open("/dev/urandom").unwrap().read_exact(o).unwrap();
    let s = connect(Prise { s, rx: Vec::new(), fin: false }, "localhost", &Plateforme { aleatoire: hasard, maintenant: 20300101000000 }).unwrap();
    assert!(!s.report.trusted, "un certificat signe par lui-meme n'est pas de confiance");
    s
}

fn lis(s: &mut Session<Prise>, attendu: &str) {
    let mut vu = Vec::new();
    while vu.len() < attendu.len() { vu.extend(s.recois().unwrap().expect("fin prematuree")); }
    assert_eq!(String::from_utf8_lossy(&vu), attendu);
}

#[test]
fn le_serveur_change_de_cle_et_la_conversation_continue() {
    for suite in ["TLS_AES_128_GCM_SHA256", "TLS_AES_256_GCM_SHA384", "TLS_CHACHA20_POLY1305_SHA256"] {
        let mut o = serveur(suite, suite);
        let mut s = joint(o.port);
        o.dit.write_all(b"avant\n").unwrap();
        lis(&mut s, "avant\n");
        // `k` : la sienne ; `K` : la sienne, et il demande la notre.
        for (ordre, ligne) in [("k\n", "un\n"), ("K\n", "deux\n"), ("K\n", "trois\n")] {
            o.dit.write_all(ordre.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            o.dit.write_all(ligne.as_bytes()).unwrap();
            lis(&mut s, ligne);
        }
        assert!(s.send_app(b"le client aussi\n"));
        let (mut sortie, mut b) = (Vec::new(), [0; 4096]);
        while !String::from_utf8_lossy(&sortie).contains("le client aussi") {
            let n = o.p.stdout.as_mut().unwrap().read(&mut b).unwrap();
            assert!(n > 0, "le serveur n'a pas pu lire : {}", String::from_utf8_lossy(&sortie));
            sortie.extend(&b[..n]);
        }
    }
}

#[test]
fn une_coupure_n_est_pas_une_fin() {
    let mut o = serveur("coupure", "TLS_AES_128_GCM_SHA256");
    let mut s = joint(o.port);
    o.dit.write_all(b"debut\n").unwrap();
    lis(&mut s, "debut\n");
    o.p.kill().unwrap();
    assert_eq!(s.recois(), Err("connexion perdue"));
}

#[test]
fn un_record_falsifie_arrete_tout() {
    let mut o = serveur("faux", "TLS_AES_128_GCM_SHA256");
    let mut s = joint(o.port);
    o.dit.write_all(b"debut\n").unwrap();
    lis(&mut s, "debut\n");
    s.conn.rx.extend([0x17, 3, 3, 0, 32]);
    s.conn.rx.extend([7; 32]);
    assert_eq!(s.recois(), Err("record falsifie"));
    // Et rien de ce qui suit n'est lu.
    o.dit.write_all(b"suite\n").unwrap();
    assert_eq!(s.recv_some(), None);
}
