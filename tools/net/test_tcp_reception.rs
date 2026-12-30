//! BOUCHAUD_TCP_RECEPTION_V1 : le module de production, inclus tel quel.
//!   rustc --edition 2021 --test tools/net/test_tcp_reception.rs -o /tmp/t && /tmp/t
extern crate alloc;
#[path = "../../src/net/transport/reception.rs"]
#[allow(dead_code)]
mod reception;
use reception::*;

const TOUT: Accord = Accord { mss: 1460, echelle: Some(5), sack: true };

fn flux(n: usize) -> Vec<u8> { (0..n).map(|i| (i * 31 + i / 251) as u8).collect() }

fn blocs(r: &Reception) -> Vec<(u32, u32)> {
    let mut o = [0u8; OPTIONS_MAX];
    let n = r.options(&mut o);
    if n == 0 { return vec![]; }
    assert_eq!((o[0], o[1], o[2], o[3] as usize), (1, 1, 5, n - 2));
    o[4..n].chunks(8).map(|b| (u32::from_be_bytes(b[..4].try_into().unwrap()), u32::from_be_bytes(b[4..].try_into().unwrap()))).collect()
}

#[test]
fn options_de_la_poignee() {
    assert_eq!(accord(&OPTIONS_SYN), TOUT);
    assert_eq!(accord(&[]), Accord { mss: 536, echelle: None, sack: false });
    // Linux : MSS, SACK, horodatage, NOP, echelle.
    let linux = [2, 4, 5, 0xb4, 4, 2, 8, 10, 0, 0, 0, 1, 0, 0, 0, 2, 1, 3, 3, 7];
    assert_eq!(accord(&linux), Accord { echelle: Some(7), ..TOUT });
    // RFC 7323 : quatorze au plus.
    assert_eq!(accord(&[3, 3, 200]).echelle, Some(14));
    // Longueurs mensongeres : rien n'est lu hors du segment, rien ne boucle.
    for o in [&[2u8][..], &[2, 0], &[3, 1, 0], &[2, 40, 5], &[5, 255, 1], &[0, 2, 4]] { let _ = accord(o); }
}

#[test]
fn desordre_pertes_doublons_et_tour_du_compteur() {
    let source = flux(700_000);
    // Le numero de sequence repasse par zero au milieu du flux.
    let depart = u32::MAX - 200_000;
    let mut r = Reception::neuve(depart, TOUT);
    let mut graine = 12345u64;
    let mut hasard = |n: usize| { graine = graine.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (graine >> 33) as usize % n };
    let mut lu = Vec::new();
    while lu.len() < source.len() {
        let base = lu.len() + r.rx.len();
        let d = base + hasard(60) * 1460;
        // Decoupes qui se chevauchent, et des segments deja recus.
        let d = d.saturating_sub(hasard(3000));
        let f = (d + 1 + hasard(1460)).min(source.len());
        if d < f { r.accepte(depart.wrapping_add(d as u32), &source[d..f]); }
        if hasard(4) == 0 { let f = (base + 1460).min(source.len()); r.accepte(depart.wrapping_add(base as u32), &source[base..f]); }
        if hasard(3) == 0 { let n = hasard(9000); lu.extend(r.rx.prend(n)); }
        assert_eq!(r.ack(), depart.wrapping_add((lu.len() + r.rx.len()) as u32));
    }
    assert!(lu == source);
}

#[test]
fn les_trous_sont_dits_au_pair() {
    let s = flux(20_000);
    let mut r = Reception::neuve(1000, TOUT);
    r.accepte(1000, &s[..1000]);
    assert!(blocs(&r).is_empty());
    r.accepte(3000, &s[2000..3000]);
    r.accepte(4000, &s[3000..4000]);
    r.accepte(6000, &s[5000..6000]);
    // Le bloc du dernier segment d'abord, les voisins reunis.
    assert_eq!(blocs(&r), [(6000, 7000), (3000, 5000)]);
    r.accepte(9000, &s[8000..9000]);
    r.accepte(12000, &s[11000..12000]);
    let b = blocs(&r);
    assert_eq!((b.len(), b[0]), (3, (12000, 13000)));
    r.accepte(2000, &s[1000..2000]);
    assert_eq!(r.ack(), 5000);
    let sans = Accord { sack: false, ..TOUT };
    let mut r = Reception::neuve(0, sans);
    r.accepte(10, &s[..10]);
    assert!(blocs(&r).is_empty());
}

#[test]
fn la_fenetre_dit_la_place_reelle_et_se_rouvre() {
    let mut r = Reception::neuve(0, TOUT);
    assert_eq!((r.fenetre() as usize) << 5, FENETRE);
    let bloc = flux(1024);
    for i in 0..1024u32 { r.accepte(i * 1024, &bloc); r.fenetre(); }
    assert_eq!((r.rx.len(), r.fenetre()), (FENETRE, 0));
    // Au-dela de la fenetre : refuse, la memoire ne grossit pas.
    r.accepte(FENETRE as u32, &bloc);
    assert_eq!(r.rx.len(), FENETRE);
    assert!(!r.a_rouvrir());
    r.rx.prend(4096);
    assert!(!r.a_rouvrir());
    r.rx.prend(FENETRE / 4);
    assert!(r.a_rouvrir());
    r.fenetre();
    assert!(!r.a_rouvrir());
    // Un pair sans echelle ne lit que seize bits.
    let mut r = Reception::neuve(0, Accord { echelle: None, ..TOUT });
    assert_eq!(r.fenetre(), 65535);
}

#[test]
fn la_place_du_pair_se_lit_a_son_echelle() {
    assert_eq!(Reception::neuve(0, Accord { echelle: Some(7), ..TOUT }).fenetre_pair(383), 383 * 128);
    assert_eq!(Reception::neuve(0, Accord { echelle: None, ..TOUT }).fenetre_pair(65_535), 65_535);
}
