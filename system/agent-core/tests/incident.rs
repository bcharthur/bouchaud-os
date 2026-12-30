use bouchaud_agent_core::incident::*;

fn natif(code: i32) -> Option<String> { cause(Fin { code, memoire: false, native: true }) }
fn arrive(application: &str, quand_s: i64) -> Incident {
    Incident { quand_s, application: application.into(), cause: "elle a tenté un calcul impossible".into(), duree_s: 75, trace: "un\ndeux\tfin".into() }
}

#[test]
fn seule_une_fin_que_personne_n_a_voulue_est_un_incident() {
    for voulue in [0, 130, 137, 141, 143] { assert_eq!(natif(voulue), None, "{voulue}"); }
    for (code, mot) in [(139, "mémoire"), (135, "mémoire"), (136, "calcul"), (134, "cas"), (132, "cas"), (1, "code 1")] {
        assert!(natif(code).unwrap().contains(mot), "{code}");
    }
    assert!(cause(Fin { code: 137, memoire: true, native: false }).unwrap().contains("plus assez de mémoire"));
    // Un programme d'ailleurs rend 1 pour dire « rien trouve » ; une faute reste une faute.
    assert_eq!(cause(Fin { code: 1, memoire: false, native: false }), None);
    assert!(cause(Fin { code: 139, memoire: false, native: false }).is_some());
}

#[test]
fn le_registre_compte_se_garde_et_se_borne() {
    let mut r = Registre::neuf();
    assert!(r.raconte(0).starts_with("Aucune"));
    assert_eq!(r.ajoute(arrive("Carnet", 1_000)), 1);
    assert_eq!(r.ajoute(arrive("Météo", 1_100)), 1);
    assert_eq!(r.ajoute(arrive("Carnet", 90_000)), 1, "plus d'un jour apres, on repart a un");
    assert_eq!(r.ajoute(arrive("Carnet", 90_060)), 2);
    assert_eq!(r.recents(90_100).count(), 2);

    let garde = r.exporte();
    assert_eq!(garde.lines().count(), 4);
    let mut relu = Registre::neuf();
    relu.ajoute(arrive("Neuf", 95_000));
    relu.importe(&(garde + "abime\n12\t\tx\n"));
    let t = relu.raconte(95_000 + 7_200);
    assert!(t.find("Neuf, il y a 2 heures").unwrap() < t.find("Météo").unwrap(), "{t}");
    assert!(t.contains("ouverte depuis 1 minute.") && t.contains("| un\n    | deux fin"), "{t}");
    relu.oublie("Neuf");
    assert!(!relu.exporte().contains("Neuf") && relu.exporte().contains("Carnet"));
    for i in 0..99 { relu.ajoute(arrive("Boucle", 100_000 + i)); }
    assert_eq!(relu.exporte().lines().count(), 30);
}

#[test]
fn le_temps_se_dit_avec_des_mots() {
    assert_eq!((il_y_a(-5), il_y_a(59)), ("à l'instant".into(), "à l'instant".into()));
    assert_eq!((il_y_a(60), il_y_a(7_300), il_y_a(200_000)), ("il y a 1 minute".into(), "il y a 2 heures".into(), "il y a 2 jours".into()));
}

#[test]
fn les_derniers_mots_sont_ceux_du_programme() {
    let mut p = Paroles::neuves();
    p.ecoute(7, b"thread 'main' panicked at ");
    p.ecoute(8, b"autre chose\n");
    p.ecoute(7, b"src/main.rs:12:5:\n\x1b[31mindex hors bornes\n\n");
    assert_eq!(p.prend(7), "thread 'main' panicked at src/main.rs:12:5:\n[31mindex hors bornes");
    assert_eq!(p.prend(7), "");
    // Un bavard ne garde que la fin, a partir d'une ligne entiere, et ne chasse personne.
    for i in 0..5_000 { p.ecoute(9, format!("ligne {i}\n").as_bytes()); }
    assert_eq!(p.prend(9).lines().collect::<Vec<_>>(), (4_992..5_000).map(|i| format!("ligne {i}")).collect::<Vec<_>>());
    p.ecoute(9, &[0xff; 100_000]);
    assert!(p.prend(9).chars().all(|c| c == '\u{fffd}'));
    assert_eq!(p.prend(8), "autre chose");
    for pid in 100..200 { p.ecoute(pid, b"x\n"); }
    assert_eq!((p.prend(100), p.prend(199)), (String::new(), "x".into()));
}
