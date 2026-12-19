//! BOUCHAUD_EPOLL_FRONT_V1 -- la liste d'interet d'epoll, par le code du noyau.

extern crate alloc;
#[path = "../../src/kernel/object/epoll_core.rs"]
#[allow(dead_code)]
mod epoll;
use epoll::*;

const IN: u32 = 1;
const OUT: u32 = 4;
const HUP: u32 = 0x10;

fn e(entree: u64, sortie: u64) -> Empreinte {
    Empreinte { entree, sortie }
}

#[test]
fn niveau_tant_que_pret() {
    let mut l = Liste::new();
    l.ajoute(4, IN, 7, 'a').unwrap();
    assert_eq!((l.livre(4, &'a', IN, e(1, 0)), l.livre(4, &'a', IN, e(1, 0)), l.livre(4, &'a', 0, e(1, 0))), (IN, IN, 0));
}

#[test]
fn eventfd_de_bun_un_front_par_ecriture_sans_relecture() {
    let mut l = Liste::new();
    l.ajoute(4, IN, 7, 'a').unwrap();
    l.modifie(4, IN | EPOLLET, 7, 'a').unwrap();
    assert_eq!(l.livre(4, &'a', 0, e(0, 0)), 0);
    assert_eq!(l.livre(4, &'a', IN, e(1, 0)), IN);
    for _ in 0..1000 {
        assert_eq!(l.livre(4, &'a', IN, e(1, 0)), 0);
    }
    assert_eq!(l.livre(4, &'a', IN, e(2, 0)), IN, "nouvelle ecriture, compteur jamais relu");
    assert_eq!(l.livre(4, &'a', IN, e(2, 0)), 0);
}

#[test]
fn front_sur_transition_sans_empreinte() {
    let mut l = Liste::new();
    l.ajoute(4, IN | OUT | EPOLLET, 0, 'a').unwrap();
    assert_eq!(l.livre(4, &'a', OUT, e(0, 0)), OUT);
    assert_eq!(l.livre(4, &'a', OUT, e(0, 0)), 0);
    assert_eq!(l.livre(4, &'a', IN | OUT, e(0, 0)), IN | OUT);
    assert_eq!(l.livre(4, &'a', OUT, e(0, 0)), 0);
    assert_eq!(l.livre(4, &'a', IN | OUT, e(0, 0)), IN | OUT);
}

#[test]
fn modifie_rearme_le_front() {
    let mut l = Liste::new();
    l.ajoute(4, IN | EPOLLET, 0, 'a').unwrap();
    assert_eq!((l.livre(4, &'a', IN, e(1, 0)), l.livre(4, &'a', IN, e(1, 0))), (IN, 0));
    l.modifie(4, IN | EPOLLET, 0, 'a').unwrap();
    assert_eq!(l.livre(4, &'a', IN, e(1, 0)), IN);
}

#[test]
fn une_seule_fois_meme_pour_hup() {
    let mut l = Liste::new();
    l.ajoute(4, IN | EPOLLONESHOT, 0, 'a').unwrap();
    assert!(l.copie()[0].armee());
    assert_eq!((l.livre(4, &'a', 0, e(1, 0)), l.livre(4, &'a', IN, e(2, 0)), l.livre(4, &'a', HUP, e(3, 0))), (0, IN, 0));
    assert!(!l.copie()[0].armee());
    l.modifie(4, IN | EPOLLONESHOT, 0, 'a').unwrap();
    assert_eq!(l.livre(4, &'a', HUP, e(3, 0)), HUP);
}

#[test]
fn erreurs_de_ctl_et_version() {
    let mut l = Liste::new();
    assert_eq!(l.modifie(4, IN, 0, 'a'), Err(Refus::Absent));
    assert_eq!(l.retire(4, &'a'), Err(Refus::Absent));
    assert_eq!(l.version(), 0);
    l.ajoute(4, IN, 0, 'a').unwrap();
    assert_eq!(l.ajoute(4, IN, 0, 'a'), Err(Refus::Existe));
    assert_eq!(l.version(), 1);
}

#[test]
fn descripteur_ferme_puis_reutilise() {
    let mut l = Liste::new();
    l.ajoute(4, IN, 111, 'a').unwrap();
    assert_eq!(l.livre(4, &'b', IN, e(1, 0)), 0, "l'ancienne donnee n'est jamais rendue pour le nouvel objet");
    assert_eq!(l.modifie(4, IN, 0, 'b'), Err(Refus::Absent));
    l.ajoute(4, IN, 222, 'b').unwrap();
    let c = l.copie();
    assert_eq!((c.len(), c[0].donnee), (1, 222));
}

// tokio (Codex, Cargo) : ecrit jusqu'a EAGAIN, puis attend un front. La file
// s'est liberee avant l'examen suivant : personne n'a vu OUT tomber.
#[test]
fn front_apres_eagain_par_sens() {
    let mut l = Liste::new();
    l.ajoute(4, IN | OUT | EPOLLET, 0, 'a').unwrap();
    assert_eq!(l.livre(4, &'a', OUT, e(0, 0)), OUT);
    assert_eq!(l.livre(4, &'a', OUT, e(0, 1)), OUT, "ecriture refusee entre-temps");
    assert_eq!(l.livre(4, &'a', OUT, e(1, 1)), 0, "une lecture vide ne reveille pas l'ecrivain");
    assert_eq!(l.livre(4, &'a', IN | OUT, e(1, 1)), IN | OUT);
    assert_eq!(l.livre(4, &'a', IN | OUT, e(2, 1)), IN | OUT, "lu puis de nouveau rempli");
}
