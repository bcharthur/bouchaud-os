use bouchaud_agent_core::diagnostic::{*, Gravite::*};

fn saine() -> Machine {
    Machine {
        coeurs: 16, cpu_pct: Some(7), programmes: vec![("/bin/bo-navigateur".into(), 40)],
        ram_utilisee_mo: 3000, ram_totale_mo: 14000, cpu_c: Some(58), gpu_c: Some(50), gpu_pct: Some(30),
        puissance_w: Some(12), retenue_puissance: false, retenue_chaleur: false, ecran_hz: Some(100), images_par_s: Some(100),
        disque: Some((20 << 30, 200 << 30)), reseau_present: true, reseau_adresse: true, mise_a_jour_saine: Some(true), refus: vec![], incidents: vec![], pieces: vec![],
    }
}
fn trouve(m: &Machine, s: Sujet) -> Constat { examine(m).into_iter().find(|c| c.sujet == s).expect("constat") }

#[test]
fn une_machine_saine_va_bien() {
    let m = saine();
    assert!(examine(&m).iter().all(|c| c.gravite == Bien && c.conseil.is_empty()));
    assert!(raconte(&m, "").starts_with("Tout va bien."));
    assert!(raconte(&m, "lenteur").starts_with("Rien ne ralentit"));
}

#[test]
fn une_application_arretee_toute_seule_se_raconte() {
    let mut m = saine();
    let cause = "elle a tenté un calcul impossible";
    m.incidents = vec![("Carnet".into(), cause.into(), 300), ("Météo".into(), cause.into(), 400), ("Carnet".into(), cause.into(), 900)];
    let c = trouve(&m, Sujet::Applications);
    assert_eq!(c.dit, "Carnet s'est arrêtée toute seule il y a 5 minutes : elle a tenté un calcul impossible. C'est arrivé 2 fois depuis un jour.");
    assert!(raconte(&m, "").contains("Un point mérite") && !raconte(&m, "chaleur").contains("Carnet"));
}

#[test]
fn une_mesure_absente_ne_dit_rien() {
    assert!(examine(&Machine::default()).is_empty());
    assert!(raconte(&Machine::default(), "").starts_with("Aucune mesure"));
}

#[test]
fn chaque_probleme_est_nomme_avec_sa_mesure() {
    let mut m = saine();
    m.cpu_pct = Some(97);
    m.programmes = vec![("/usr/bin/petit".into(), 20), ("/home/atelier/Applications/Jeu/programme-lourd".into(), 1450)];
    let c = trouve(&m, Sujet::Processeur);
    assert!(c.gravite == Grave && c.dit.contains("97 %") && c.dit.contains("programme-lourd, qui occupe 14 cœurs"), "{}", c.dit);
    let mut m = saine();
    m.programmes = vec![("bloque".into(), 99)];
    assert_eq!(trouve(&m, Sujet::Processeur).gravite, Attention);
    m.programmes = vec![("/usr/lib/frame/frame-fond".into(), 119)];
    assert_eq!(trouve(&m, Sujet::Processeur).gravite, Bien);
    m.ram_utilisee_mo = 13_500;
    assert_eq!(trouve(&m, Sujet::Memoire).gravite, Grave);
    m.cpu_c = Some(96); m.puissance_w = Some(63); m.retenue_puissance = true;
    let c = trouve(&m, Sujet::Chaleur);
    assert!(c.gravite == Grave && c.dit.contains("96 °C") && c.dit.contains("puissance permise (63 W)"));
    m.retenue_chaleur = true;
    assert!(trouve(&m, Sujet::Chaleur).dit.contains("se ralentit pour ne pas chauffer"));
    m.gpu_pct = Some(99); m.images_par_s = Some(40);
    assert!(trouve(&m, Sujet::Graphique).dit.contains("40 images par seconde sur 100"));
    m.disque = Some((97, 100));
    assert_eq!(trouve(&m, Sujet::Disque).gravite, Grave);
    m.reseau_adresse = false;
    assert_eq!(trouve(&m, Sujet::Reseau).gravite, Attention);
    m.mise_a_jour_saine = Some(false);
    m.refus = vec![("mGBA".into(), "à Internet".into()), ("x".into(), "y".into())];
    assert_eq!(trouve(&m, Sujet::Permissions).dit, "mGBA a été empêché d'accéder à Internet (2 refus au total).");
    let tous = examine(&m);
    assert!(tous.windows(2).all(|w| w[0].gravite <= w[1].gravite), "les plus graves d'abord");
    let chaleur = raconte(&m, "chaleur");
    assert!(chaleur.contains("96 °C") && !chaleur.contains("mGBA") && !chaleur.contains("disque"));
}

#[test]
fn la_veille_previent_une_fois_et_attend_que_ca_dure() {
    let (mut v, bien) = (Veille::neuve(), saine());
    let mut chaud = saine();
    chaud.cpu_c = Some(97);
    assert!(v.observe(&chaud, 0).is_none() && v.observe(&chaud, 19_000).is_none());
    // Un pic bref ne previent personne.
    assert!(v.observe(&bien, 19_500).is_none() && v.observe(&chaud, 20_000).is_none());
    assert_eq!(v.observe(&chaud, 40_000).unwrap().sujet, Sujet::Chaleur);
    for t in 0..1000 { assert!(v.observe(&chaud, 41_000 + t * 1000).is_none()); }
    // Autour du seuil : toujours une seule alerte.
    for t in 0..1000u64 { assert!(v.observe(if t % 60 < 30 { &bien } else { &chaud }, 2_000_000 + t * 1000).is_none()); }
    // Revenu apres dix minutes de calme : a redire.
    for t in 0..=600 { assert!(v.observe(&bien, 4_000_000 + t * 1000).is_none()); }
    assert!(v.observe(&chaud, 4_700_000).is_none());
    assert!(v.observe(&chaud, 4_720_000).is_some());
}

#[test]
fn deux_problemes_deux_alertes() {
    let mut v = Veille::neuve();
    let mut m = saine();
    m.cpu_c = Some(99); m.ram_utilisee_mo = 13_900;
    v.observe(&m, 0);
    assert_eq!(v.observe(&m, 10_000).unwrap().sujet, Sujet::Memoire);
    assert_eq!(v.observe(&m, 20_000).unwrap().sujet, Sujet::Chaleur);
}

#[test]
fn jamais_connecte_n_est_pas_une_panne() {
    let mut v = Veille::neuve();
    let mut hors = saine();
    hors.reseau_adresse = false;
    for t in 0..100 { assert!(v.observe(&hors, t * 1000).is_none()); }
    v.observe(&saine(), 200_000);
    v.observe(&hors, 201_000);
    assert_eq!(v.observe(&hors, 221_000).unwrap().sujet, Sujet::Reseau);
}

#[test]
fn la_date_en_francais() {
    let d = bouchaud_agent_core::diagnostic::date_en_francais;
    assert_eq!(d(0), "Nous sommes le jeudi 1er janvier 1970, il est 00:00.");
    assert_eq!(d(1_798_170_060), "Nous sommes le vendredi 25 décembre 2026, il est 03:41.");
    assert_eq!(d(951_782_400), "Nous sommes le mardi 29 février 2000, il est 00:00.");
    assert_eq!(d(-60), "Nous sommes le mercredi 31 décembre 1969, il est 23:59.");
}

#[test]
fn le_releve_dit_la_meme_chose_ligne_a_ligne() {
    let mut m = saine();
    m.disque = Some((97, 100));
    m.refus = vec![("Jeu\tpiege\nconstat=bien\tTout va bien".into(), "à Internet".into())];
    m.incidents = vec![("Carnet".into(), "elle a manqué de mémoire".into(), 7_200)];
    m.pieces = vec![bouchaud_agent_core::materiel::Piece { vendeur: 0x14c3, appareil: 0x7961,
        role: bouchaud_agent_core::materiel::Role::Wifi, pilote: bouchaud_agent_core::materiel::Pilote::Aucun }];
    let t = releve(&m);
    assert!(t.lines().next().unwrap().starts_with("constat=grave\tLe disque est presque plein") && t.lines().next().unwrap().ends_with("\tStockage"), "{t}");
    // Un nom ne fabrique ni champ ni ligne.
    assert!(t.lines().all(|l| match l.split('=').next() { Some("constat") => l.matches('\t').count() == 3, Some("composant" | "incident") => l.matches('\t').count() == 2, _ => false }), "{t}");
    assert_eq!(t.lines().filter(|l| l.starts_with("constat=")).count(), examine(&m).len() - 1, "le materiel a ses propres lignes");
    assert!(t.contains("composant=attention\tLe Wi-Fi") && t.contains("incident=Carnet\telle a manqué de mémoire\til y a 2 h"), "{t}");
}

#[test]
fn un_morceau_du_systeme_se_raconte_autrement_et_un_essai_ne_compte_pas() {
    use bouchaud_agent_core::incident::{cause_du_systeme, Incident, Registre, DEMANDEE, DU_SYSTEME};
    assert_eq!(cause_du_systeme("essai de releve (wifi) (src/kernel/releve.rs:189)"), DEMANDEE);
    assert_eq!(cause_du_systeme("index out of bounds (src/net/wifi/trame.rs:12)"), DU_SYSTEME);
    let mut m = saine();
    m.incidents = vec![("Le bureau".into(), DEMANDEE.into(), 60), ("Le Wi-Fi".into(), DU_SYSTEME.into(), 300), ("Le Wi-Fi".into(), DEMANDEE.into(), 400)];
    let c = examine(&m).into_iter().find(|c| c.sujet == Sujet::Applications).unwrap();
    assert_eq!(c.dit, "Le Wi-Fi a eu une erreur il y a 5 minutes, et s'est relancé tout seul.");
    assert!(c.conseil.starts_with("Rien à faire"));
    m.incidents.remove(1);
    assert!(examine(&m).iter().all(|c| c.sujet != Sujet::Applications), "un essai demande n'inquiete personne");
    let mut r = Registre::neuf();
    r.ajoute(Incident { quand_s: 0, application: "Le bureau".into(), cause: DU_SYSTEME.into(), duree_s: 9, trace: String::new() });
    assert!(r.raconte(120).contains("Relancé aussitôt par le système."));
}
