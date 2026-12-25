//! Preuve hote de `dns::nom_et_adresses` : le nom montre par Connexions vient
//! d'un paquet ecrit par quelqu'un d'autre. Il ne doit ni lire hors du tampon,
//! ni laisser passer un caractere qui se dessinerait autrement qu'il ne s'ecrit.
#![allow(dead_code)]
extern crate alloc;

mod net {
    pub mod ipv4 {
        pub type Ipv4Addr = [u8; 4];
    }
}
#[path = "../../src/net/application/dns.rs"]
mod dns;
use dns::nom_et_adresses;

fn reponse(labels: &[&[u8]], reponses: &[(u16, &[u8])]) -> Vec<u8> {
    let mut b = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, reponses.len() as u8, 0, 0, 0, 0];
    for l in labels {
        b.push(l.len() as u8);
        b.extend_from_slice(l);
    }
    b.extend_from_slice(&[0, 0, 1, 0, 1]);
    for (genre, donnees) in reponses {
        b.extend_from_slice(&[0xC0, 12]);
        b.extend_from_slice(&genre.to_be_bytes());
        b.extend_from_slice(&[0, 1, 0, 0, 0, 60, 0, donnees.len() as u8]);
        b.extend_from_slice(donnees);
    }
    b
}

#[test]
fn le_nom_demande_et_toutes_ses_adresses() {
    // Un alias (type 5) precede deux adresses : le nom reste celui demande.
    let r = reponse(&[b"WWW", b"exemple", b"fr"], &[(5, &[0xC0, 12]), (1, &[1, 2, 3, 4]), (1, &[5, 6, 7, 8])]);
    assert_eq!(nom_et_adresses(&r), Some(("www.exemple.fr".into(), vec![[1, 2, 3, 4], [5, 6, 7, 8]])));
}

#[test]
fn une_question_ou_un_echec_n_apprend_rien() {
    let bonne = reponse(&[b"a", b"fr"], &[(1, &[1, 2, 3, 4])]);
    for (octet, valeur) in [(2, 0x01), (3, 0x83), (5, 2), (5, 0)] {
        let mut r = bonne.clone();
        r[octet] = valeur;
        assert_eq!(nom_et_adresses(&r), None, "octet {octet}");
    }
    assert_eq!(nom_et_adresses(&reponse(&[b"a", b"fr"], &[])), None);
    assert_eq!(nom_et_adresses(&reponse(&[], &[(1, &[1, 2, 3, 4])])), None);
}

#[test]
fn aucun_caractere_trompeur_ne_passe() {
    for mauvais in [&b"a\tb"[..], b"a\nb", b"a.b", b"a b", b"\xc3\xa9", b"\x1b[31m", b"a\0"] {
        assert_eq!(nom_et_adresses(&reponse(&[mauvais, b"fr"], &[(1, &[1, 2, 3, 4])])), None, "{mauvais:?}");
    }
}

#[test]
fn un_paquet_tronque_ou_menteur_ne_sort_pas_du_tampon() {
    let bonne = reponse(&[b"exemple", b"fr"], &[(5, &[0xC0, 12]), (1, &[1, 2, 3, 4])]);
    for fin in 0..bonne.len() {
        assert_eq!(nom_et_adresses(&bonne[..fin]), None, "coupe a {fin}");
    }
    // Chaque octet pris pour toutes les valeurs : jamais de panique.
    for i in 0..bonne.len() {
        for v in 0..=255u8 {
            let mut r = bonne.clone();
            r[i] = v;
            let _ = nom_et_adresses(&r);
        }
    }
}
