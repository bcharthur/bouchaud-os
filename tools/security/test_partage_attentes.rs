//! Les partages abandonnes rendent leur place (revue de #632).
//! `rustc --edition 2021 --test tools/security/test_partage_attentes.rs`
extern crate alloc;
#[path = "../../src/kernel/native/partage_attentes.rs"]
mod partage_attentes;
use partage_attentes::{Attentes, DUREE_MS, MAX};

fn pose(a: &mut Attentes<usize>, chemin: &str, n: usize, t: u64) -> Result<(), usize> { a.ajoute(chemin.into(), "texte".into(), "Alice".into(), n, t) }

#[test]
fn une_application_qui_s_arrete_rend_ses_places() {
    let mut a = Attentes::neuves();
    for n in 0..MAX { pose(&mut a, "/A/Bob.bo", n, 0).unwrap(); assert_eq!(a.a_ouvrir().as_deref(), Some("/A/Bob.bo")); }
    assert_eq!(pose(&mut a, "/A/Carnet.bo", 99, 0), Err(99), "pleine, elle rend le bout");
    assert_eq!(a.renonce("/A/Bob.bo").len(), MAX);
    pose(&mut a, "/A/Carnet.bo", 99, 0).unwrap();
    a.a_ouvrir();
    assert_eq!(a.prend("/A/Carnet.bo").map(|x| x.bout), Some(99));
}

#[test]
fn elle_n_emporte_que_les_siennes() {
    let mut a = Attentes::neuves();
    pose(&mut a, "/A/Bob.bo", 1, 0).unwrap();
    pose(&mut a, "/A/Carnet.bo", 2, 0).unwrap();
    a.a_ouvrir();
    a.a_ouvrir();
    // Arrive pendant qu'elle se ferme : il la fera rouvrir.
    pose(&mut a, "/A/Bob.bo", 3, 0).unwrap();
    assert_eq!(a.renonce("/A/Bob.bo").iter().map(|x| x.bout).collect::<Vec<_>>(), [1]);
    assert_eq!(a.a_ouvrir().as_deref(), Some("/A/Bob.bo"));
    assert_eq!((a.prend("/A/Bob.bo").unwrap().bout, a.prend("/A/Carnet.bo").unwrap().bout), (3, 2));
}

#[test]
fn une_application_figee_ne_garde_pas_sa_place() {
    let mut a = Attentes::neuves();
    pose(&mut a, "/A/Bob.bo", 1, 1_000).unwrap();
    a.a_ouvrir();
    pose(&mut a, "/A/Bob.bo", 2, 50_000).unwrap();
    assert!(a.perimees(1_000 + DUREE_MS - 1).is_empty());
    assert_eq!(a.perimees(1_000 + DUREE_MS).iter().map(|x| x.bout).collect::<Vec<_>>(), [1]);
    assert_eq!(a.a_ouvrir().as_deref(), Some("/A/Bob.bo"), "le plus recent reste");
}
