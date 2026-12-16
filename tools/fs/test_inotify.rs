//! BOUCHAUD_INOTIFY_V1 -- le coeur d'une instance inotify, par le code du noyau.

extern crate alloc;
#[path = "../../src/fs/inotify_core.rs"]
mod inotify;
use inotify::*;

fn decode(o: &[u8]) -> Vec<(i32, u32, u32, String)> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < o.len() {
        let u = |a: usize| u32::from_le_bytes(o[a..a + 4].try_into().unwrap());
        let (wd, masque, cookie, len) = (u(i) as i32, u(i + 4), u(i + 8), u(i + 12) as usize);
        let nom = &o[i + 16..i + 16 + len];
        let fin = nom.iter().position(|&b| b == 0).unwrap_or(len);
        v.push((wd, masque, cookie, String::from_utf8(nom[..fin].to_vec()).unwrap()));
        i += 16 + len;
    }
    v
}

#[test]
fn montre_evenement_nom_et_alignement() {
    let mut i = Instance::new();
    let wd = i.ajoute(7, IN_CREATE | IN_DELETE).unwrap();
    assert_eq!(wd, 1);
    i.notifie(7, IN_CREATE, 0, b"fichier.rs", false);
    i.notifie(7, IN_DELETE, 0, b"d", true);
    i.notifie(7, IN_MODIFY, 0, b"x", false); // pas dans le masque
    i.notifie(8, IN_CREATE, 0, b"y", false); // autre noeud
    let o = i.lit(4096).unwrap();
    assert_eq!(o.len() % 16, 0);
    assert_eq!(decode(&o), vec![(1, IN_CREATE, 0, "fichier.rs".into()), (1, IN_DELETE | IN_ISDIR, 0, "d".into())]);
    assert!(!i.lisible());
}

#[test]
fn nom_de_15_octets_prend_16_et_celui_de_16_prend_32() {
    let mut i = Instance::new();
    i.ajoute(1, IN_CREATE).unwrap();
    i.notifie(1, IN_CREATE, 0, &[b'a'; 15], false);
    assert_eq!(i.octets_disponibles(), 16 + 16);
    i.notifie(1, IN_CREATE, 0, &[b'b'; 16], false);
    assert_eq!(i.octets_disponibles(), 32 + 16 + 32);
}

#[test]
fn doublons_consecutifs_fusionnes() {
    let mut i = Instance::new();
    i.ajoute(3, IN_MODIFY).unwrap();
    for _ in 0..100 {
        i.notifie(3, IN_MODIFY, 0, b"", false);
    }
    assert_eq!(decode(&i.lit(4096).unwrap()).len(), 1);
}

#[test]
fn tampon_trop_petit_einval_sinon_evenements_entiers() {
    let mut i = Instance::new();
    i.ajoute(1, IN_CREATE).unwrap();
    i.notifie(1, IN_CREATE, 0, b"un", false);
    i.notifie(1, IN_CREATE, 0, b"deux", false);
    assert_eq!(i.lit(31), Err(-EINVAL));
    assert_eq!(decode(&i.lit(32).unwrap()).len(), 1); // pas de demi-evenement
    assert_eq!(decode(&i.lit(4096).unwrap()).len(), 1);
    assert_eq!(i.lit(4096).unwrap(), Vec::<u8>::new());
}

#[test]
fn masques_add_create_oneshot_et_refus() {
    let mut i = Instance::new();
    assert_eq!(i.ajoute(1, 0), Err(-EINVAL));
    assert_eq!(i.ajoute(1, IN_CREATE | 0x0001_0000), Err(-EINVAL)); // bit inconnu
    assert_eq!(i.ajoute(1, IN_CREATE | IN_MASK_ADD | IN_MASK_CREATE), Err(-EINVAL));
    let wd = i.ajoute(1, IN_CREATE).unwrap();
    assert_eq!(i.ajoute(1, IN_DELETE).unwrap(), wd); // meme noeud, meme wd, masque REMPLACE
    i.notifie(1, IN_CREATE, 0, b"a", false);
    assert!(!i.lisible());
    assert_eq!(i.ajoute(1, IN_MODIFY | IN_MASK_ADD).unwrap(), wd);
    i.notifie(1, IN_DELETE, 0, b"a", false);
    i.notifie(1, IN_MODIFY, 0, b"", false);
    assert_eq!(decode(&i.lit(4096).unwrap()).len(), 2);
    assert_eq!(i.ajoute(1, IN_CREATE | IN_MASK_CREATE), Err(-EEXIST));
    let wd2 = i.ajoute(2, IN_CREATE | IN_ONESHOT).unwrap();
    i.notifie(2, IN_CREATE, 0, b"z", false);
    let ev = decode(&i.lit(4096).unwrap());
    assert_eq!(ev, vec![(wd2, IN_CREATE, 0, "z".into()), (wd2, IN_IGNORED, 0, "".into())]);
    assert_eq!(i.nombre_montres(), 1);
}

#[test]
fn retrait_et_suppression_du_noeud_emettent_ignored_et_les_wd_ne_reviennent_pas() {
    let mut i = Instance::new();
    let a = i.ajoute(1, IN_DELETE_SELF).unwrap();
    assert!(i.retire(a));
    assert!(!i.retire(a));
    assert_eq!(decode(&i.lit(64).unwrap()), vec![(a, IN_IGNORED, 0, "".into())]);
    let b = i.ajoute(1, IN_DELETE_SELF).unwrap();
    assert!(b > a);
    i.notifie(1, IN_DELETE_SELF, 0, b"", false);
    i.oublie_noeud(1);
    let ev = decode(&i.lit(4096).unwrap());
    assert_eq!(ev, vec![(b, IN_DELETE_SELF, 0, "".into()), (b, IN_IGNORED, 0, "".into())]);
    assert_eq!(i.nombre_montres(), 0);
}

#[test]
fn cookie_de_renommage_conserve() {
    let mut i = Instance::new();
    i.ajoute(1, IN_MOVED_FROM | IN_MOVED_TO).unwrap();
    i.ajoute(2, IN_MOVED_FROM | IN_MOVED_TO).unwrap();
    i.notifie(1, IN_MOVED_FROM, 42, b"a", false);
    i.notifie(2, IN_MOVED_TO, 42, b"b", false);
    let ev = decode(&i.lit(4096).unwrap());
    assert_eq!(ev, vec![(1, IN_MOVED_FROM, 42, "a".into()), (2, IN_MOVED_TO, 42, "b".into())]);
}

#[test]
fn file_bornee_puis_un_seul_debordement() {
    let mut i = Instance::new();
    i.ajoute(1, IN_CREATE).unwrap();
    for n in 0..(EVENEMENTS_MAX + 500) {
        i.notifie(1, IN_CREATE, 0, format!("f{n}").as_bytes(), false);
    }
    let mut total = Vec::new();
    loop {
        let o = i.lit(1 << 20).unwrap();
        if o.is_empty() { break; }
        total.extend(decode(&o));
    }
    assert_eq!(total.len(), EVENEMENTS_MAX + 1);
    assert_eq!(total.last().unwrap().1, IN_Q_OVERFLOW);
    assert_eq!(total.last().unwrap().0, -1);
    // Vide : la file reaccepte.
    i.notifie(1, IN_CREATE, 0, b"apres", false);
    assert!(i.lisible());
}

#[test]
fn limite_de_montres() {
    let mut i = Instance::new();
    for n in 0..MONTRES_MAX {
        i.ajoute(n, IN_CREATE).unwrap();
    }
    assert_eq!(i.ajoute(MONTRES_MAX, IN_CREATE), Err(-ENOSPC));
    assert_eq!(i.ajoute(5, IN_DELETE).is_ok(), true); // une montre existante se modifie encore
}
