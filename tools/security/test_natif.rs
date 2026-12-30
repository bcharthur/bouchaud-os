//! Applications natives (BOUCHAUD_API_NATIVE_V1) : manifeste, destinations, noms
//! et appels laisses. `rustc --edition 2021 --test tools/security/test_natif.rs`
extern crate alloc;
#[path = "../../src/kernel/security/natif.rs"]
mod natif;
use natif::*;

const BASE: &str = "api=1.10\nnom=Carnet\nversion=1.0\n";

fn lit(suite: &str) -> Result<Manifeste, &'static str> { Manifeste::lit(format!("{BASE}{suite}").as_bytes()) }

fn note_elf(proprietaire: &[u8], genre: u32, contenu: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    for n in [proprietaire.len() as u32, contenu.len() as u32, genre] { o.extend(n.to_le_bytes()); }
    for morceau in [proprietaire, contenu] {
        o.extend(morceau);
        o.resize(o.len().next_multiple_of(4), 0);
    }
    o
}

#[test]
fn la_note_se_trouve_apres_d_autres() {
    let mut o = note_elf(b"GNU\0", 3, &[1; 20]);
    o.extend(note_elf(b"Bouchaud\0", 7, b"autre"));
    o.extend(note_elf(NOTE_PROPRIETAIRE, NOTE_GENRE, BASE.as_bytes()));
    assert_eq!(note(&o, NOTE_GENRE), Some(BASE.as_bytes()));
    assert_eq!(note(&o, NOTE_ICONE), None);
    o.extend(note_elf(NOTE_PROPRIETAIRE, NOTE_ICONE, &[7; ICONE_OCTETS]));
    assert_eq!(note(&o, NOTE_ICONE).map(<[u8]>::len), Some(ICONE_OCTETS));
}

#[test]
fn la_signature_est_en_queue_du_fichier() {
    let mut f = b"un programme".to_vec();
    assert_eq!(signature(&f), None);
    f.extend([1; 32]);
    f.extend([2; 64]);
    f.extend(SIGNATURE_MAGIE);
    assert_eq!(signature(&f), Some(([1; 32], [2; 64])));
    assert_eq!(signature(&f[f.len() - SIGNATURE_OCTETS..]), Some(([1; 32], [2; 64])));
    assert_eq!(signature(&f[f.len() - SIGNATURE_OCTETS + 1..]), None);
    f.push(0);
    assert_eq!(signature(&f), None);
}

#[test]
fn une_note_coupee_ou_menteuse_ne_se_lit_pas() {
    let o = note_elf(NOTE_PROPRIETAIRE, NOTE_GENRE, BASE.as_bytes());
    let entier = 12 + 12 + BASE.len();
    for n in 0..entier { assert_eq!(note(&o[..n], NOTE_GENRE), None, "{n}"); }
    for i in 0..8 {
        let mut m = o.clone();
        m[i] = 0xFF;
        assert_eq!(note(&m, NOTE_GENRE), None, "octet {i}");
    }
    assert_eq!(note(&[0xFF; 64], NOTE_GENRE), None);
    assert_eq!(note(&[0; 64], NOTE_GENRE), None);
}

#[test]
fn le_manifeste_dit_tout_ou_ne_se_lit_pas() {
    let m = lit("acces=documents\nreseau=exemple.org:443\nreseau=exemple.org:443\n").unwrap();
    assert_eq!((m.nom.as_str(), m.version.as_str(), m.api), ("Carnet", "1.0", (1, 10)));
    assert!(m.documents && !m.cles);
    assert_eq!(m.reseau, ["exemple.org:443"]);
    for mauvais in ["acces=tout\n", "acces=documents \n", "racine=oui\n", "nom=Autre\n", "api=1.1\n", "sans-valeur\n",
        "reseau=*:80\n", "reseau=exemple.org\n"] {
        assert!(lit(mauvais).is_err(), "{mauvais}");
    }
    for mauvais in ["", "nom=A\nversion=1\n", "api=1.10\nversion=1\n", "api=1.10\nnom=A\n", "api=110\nnom=A\nversion=1\n",
        "api=1.10\nnom=\nversion=1\n", "api=1.10\nnom= A\nversion=1\n", "api=1.10\nnom=A\u{7}\nversion=1\n"] {
        assert!(Manifeste::lit(mauvais.as_bytes()).is_err(), "{mauvais:?}");
    }
    assert!(Manifeste::lit(&[0xFF, b'=']).is_err());
    let beaucoup: String = (0..17).map(|i| format!("reseau=h{i}.org:80\n")).collect();
    assert!(lit(&beaucoup).is_err());
    assert!(lit(&"\n".repeat(MANIFESTE_MAX)).is_err());
}

#[test]
fn un_genre_partage_est_un_mot() {
    assert!(lit("").unwrap().recoit.is_empty());
    assert_eq!(lit("recoit=texte\nrecoit=image-png\nrecoit=texte\n").unwrap().recoit, ["texte", "image-png"]);
    for mauvais in ["", "Texte", "-a", "a b", "tout*", "été", "a/b", "abcdefghijklmnopqrstuvwxy"] {
        assert!(lit(&format!("recoit={mauvais}\n")).is_err(), "{mauvais}");
    }
    let beaucoup: String = (0..9).map(|i| format!("recoit=g{i}\n")).collect();
    assert!(lit(&beaucoup).is_err());
}

#[test]
fn une_application_d_hier_marche_demain_pas_l_inverse() {
    let m = lit("").unwrap();
    for (noyau, servie) in [((1, 10), true), ((1, 42), true), ((1, 9), false), ((2, 0), false), ((2, 10), false), ((0, 99), false)] {
        assert_eq!(m.servie_par(noyau), servie, "{noyau:?}");
    }
}

#[test]
fn la_question_nomme_ou_compte_chaque_destination() {
    let l = |d: &[&str]| lieux(&d.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(l(&["a.fr:443"]), "a.fr");
    assert_eq!(l(&["a.fr:443", "b.fr:80", "c.fr:443"]), "a.fr, b.fr:80, c.fr");
    assert_eq!(l(&["a.fr:443", "b.fr:443", "c.fr:443", "d.fr:443"]), "a.fr, b.fr et 2 autres adresses");
}

#[test]
fn une_destination_est_un_hote_et_un_port_ailleurs() {
    assert_eq!(destination("exemple.org:443"), Some(("exemple.org", 443)));
    assert_eq!(destination("10.0.2.2:9"), Some(("10.0.2.2", 9)));
    for d in ["", ":80", "a", "a:", "a:0", "a:65536", "a:-1", "A.org:80", "a b:80", "a/b:80", "*.org:80", "a..b:80", ".a:80",
        "a.:80", "-a:80", "localhost:80", "x.localhost:80", "[::1]:80", "a:80:80", "é.fr:80"] {
        assert_eq!(destination(d), None, "{d}");
    }
}

#[test]
fn un_nom_n_est_jamais_un_chemin() {
    for n in ["a", "été 2026.txt", "...", ".cache", "a..b"] { assert!(nom_valide(n), "{n}"); }
    for n in ["", ".", "..", "/", "a/b", "../a", "/etc", "a\0", "a\n"] { assert!(!nom_valide(n), "{n:?}"); }
    assert!(!nom_valide(&"a".repeat(256)));
}

#[test]
fn seules_les_polices_et_l_apparence_s_ouvrent_par_un_chemin() {
    for c in ["/usr/share/fonts/a.ttf", "/usr/share/atelier/12", "/proc/bouchaud/apparence"] { assert!(ressource_publique(c), "{c}"); }
    for c in ["/", "/usr/share", "/usr/share/fonts", "/usr/share/fontsecret", "/etc/passwd", "/home/atelier/Documents/a",
        "/proc/bouchaud/apparences", "/proc/self/maps", "/persist/.donnees/Autre/a"] {
        assert!(!ressource_publique(c), "{c}");
    }
}

#[test]
fn il_ne_reste_de_posix_que_soi_meme() {
    let permis = |n, a0| appel_permis(n, &[a0, 0, 0, 0, 0, 0], 7, 9);
    // socket, connect, accept, sendto, sendmsg, recvmsg, bind, listen, socketpair ;
    // fork, vfork, execve, kill ; chemins ; ptrace, mount, io_uring, clone3, unshare.
    for n in [41, 42, 43, 44, 46, 47, 49, 50, 53, 57, 58, 59, 62, 322, 435, 4, 6, 21, 80, 82, 83, 84, 85, 86, 87, 88, 89, 90, 92,
        133, 161, 217, 258, 259, 262, 263, 264, 265, 266, 267, 268, 269, 316, 332, 437, 439, 101, 165, 272, 308, 310, 311, 424,
        425, 426, 427, 434, 438, 16, 32, 33, 77, 248, 250, 317, 321, 105, 106, 117, 126] {
        assert!(!permis(n, 7), "{n}");
    }
    for n in [0, 1, 3, 9, 10, 11, 12, 60, 202, 228, 231, 318] { assert!(permis(n, 0), "{n}"); }
    // Tout numero inconnu ou futur est refuse.
    for n in 436..2000 { assert!(!permis(n, 7), "{n}"); }
    // Un fil, jamais un processus.
    assert!(permis(56, 0x7D0F00));
    for d in [0, 17, 0x100, 0x1_0000, 0x4100] { assert!(!permis(56, d), "{d:#x}"); }
    // Un signal a soi-meme, jamais a un autre.
    assert!(permis(234, 7) && !permis(234, 1));
    assert!(permis(200, 9) && !permis(200, 7));
    assert!(permis(157, 15) && !permis(157, 22) && !permis(157, 38));
}

/// BOUCHAUD_MAJ_APPLICATIONS_V1
#[test]
fn les_mises_a_jour_viennent_d_une_adresse_sure() {
    assert_eq!(lit("maj=https://exemple.org/a/Mon%20app.bo\n").unwrap().maj.as_deref(), Some("https://exemple.org/a/Mon%20app.bo"));
    assert!(lit("maj=https://exemple.org:8443/a.bo\n").is_ok() && lit("").unwrap().maj.is_none());
    for refuse in ["", "http://exemple.org/a.bo", "https://exemple.org", "https://exemple.org/.bo", "https://exemple.org/a", "https://localhost/a.bo",
        "https://a@exemple.org/a.bo", "https://exemple.org/a.bo?x=.bo", "https://exemple.org/../a.bo", "https://exemple.org/a b.bo", "https:///a.bo"] {
        assert!(lit(&format!("maj={refuse}\n")).is_err(), "{refuse}");
    }
    assert!(lit("maj=https://a.org/a.bo\nmaj=https://b.org/a.bo\n").is_err());
}

#[test]
fn une_version_qui_demande_davantage_se_voit() {
    let base = "reseau=a.org:443\nreseau=b.org:443\necoute=8080\nacces=cles\n";
    let ancienne = lit(base).unwrap();
    for pareil in ["", "reseau=b.org:443\n", "ecoute=8080\n", base, "recoit=texte\n"] { assert!(lit(pareil).unwrap().n_ajoute_rien(&ancienne), "{pareil}"); }
    for plus in ["reseau=c.org:443\n", "reseau=a.org:80\n", "ecoute=8081\n", "acces=documents\n"] { assert!(!lit(plus).unwrap().n_ajoute_rien(&ancienne), "{plus}"); }
}

/// BOUCHAUD_SERVICE_V1 : un seul port, ni reserve, ni celui du diagnostic.
#[test]
fn le_port_ecoute_est_un_port_ordinaire() {
    let lit = |p: &str| Manifeste::lit(format!("api=1.14\nnom=a\nversion=1\n{p}").as_bytes()).map(|m| m.ecoute);
    assert_eq!(lit("ecoute=8080\n"), Ok(Some(8080)));
    assert_eq!(lit(""), Ok(None));
    for refuse in ["", "0", "80", "1023", "2222", "2223", "2224", "65536", "+8080", "-1", "8080 ", "a"] {
        assert!(lit(&format!("ecoute={refuse}\n")).is_err(), "{refuse}");
    }
    assert!(lit("ecoute=8080\necoute=8081\n").is_err());
}
