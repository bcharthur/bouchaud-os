use bouchaud_agent_core::{catalogue, comprend, modele, Reponse, Risque};

/// La part de l'examen a reussir, en pour cent. Ne se baisse pas.
const NOTE_MIN: usize = 90;

fn questions() -> Vec<(&'static str, &'static str)> {
    lis(concat!(include_str!("questions.txt"), "\n", include_str!("examen_final.txt"), "\n", include_str!("examen_commande.txt"), "\n", include_str!("examen_neuf.txt")))
}

fn lis(t: &'static str) -> Vec<(&'static str, &'static str)> {
    t.lines().filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split_once(" | ").expect("ligne d'examen")).collect()
}

fn dit(r: &Reponse) -> String {
    match r {
        Reponse::Commande(p) => p.ligne.clone(),
        Reponse::Manque { .. } => "!".into(),
        Reponse::Info(_) => "info".into(),
        Reponse::Choix(c) => format!("? {}", c.iter().map(|p| p.ligne.as_str()).collect::<Vec<_>>().join(" / ")),
        Reponse::HorsSujet => "?".into(),
    }
}

#[test]
fn examen() { corrige("reglage", lis(include_str!("questions.txt")), NOTE_MIN) }

/// Regarde une fois depuis (seconde vague d'intentions) : `examen_neuf` a pris
/// sa place de mesure honnete.
#[test]
fn examen_final() { corrige("final", lis(include_str!("examen_final.txt")), 85) }

/// Les intentions de Bouchaud Commande, memes regles.
#[test]
fn examen_commande() { corrige("commande", lis(include_str!("examen_commande.txt")), NOTE_MIN) }

/// Celui-ci n'a servi a aucun reglage : c'est la mesure honnete du modele.
#[test]
fn examen_neuf() { corrige("neuf", lis(include_str!("examen_neuf.txt")), 85) }

/// La palette, `help` et l'agent parlent des memes commandes.
#[test]
fn le_registre_est_coherent() {
    use bouchaud_agent_core::{applications, commandes};
    let v: Vec<_> = commandes::registre().collect();
    assert!(v.len() > 160 && v.iter().all(|f| !f.nom.is_empty() && !f.dit.is_empty()));
    for (i, f) in v.iter().enumerate() { assert!(!v[..i].iter().any(|g| g.nom == f.nom), "{} deux fois", f.nom) }
    for i in catalogue().filter(|i| i.risque != Risque::Info) {
        let nom = i.commande.split(' ').next().unwrap();
        assert!(commandes::fiche(nom).is_some(), "{nom} : proposee par l'agent, absente du registre");
    }
    assert_eq!(commandes::cherche("pin")[0].nom, "ping");
    assert!(commandes::cherche("memoire").iter().any(|f| f.nom == "free"));
    assert!(commandes::aide("chown").contains("propriétaire") && commandes::aide("zzz").contains("Aucune"));
    assert!(applications::toutes().all(|a| applications::application(a).unwrap().0 == a));
}

fn corrige(nom: &str, questions: Vec<(&str, &str)>, note_min: usize) {
    let (mut juste, mut faux_danger, mut total) = (0, vec![], 0);
    for (attendu, phrase) in questions {
        total += 1;
        let r = comprend(phrase);
        let d = dit(&r);
        let ok = d == attendu || (attendu == "?" && d.starts_with('?'));
        if ok { juste += 1 } else {
            let s = modele::scores(phrase);
            println!("FAUX « {phrase} » : attendu {attendu}, obtenu {d} ({} / {})", s[0].1, s[1].1);
            if let Reponse::Commande(p) = &r { if p.risque != Risque::Lecture { faux_danger.push(phrase.to_string()) } }
        }
    }
    println!("EXAMEN_AGENT nom={nom} juste={juste} total={total}");
    assert!(faux_danger.is_empty(), "une action proposee a tort : {faux_danger:?}");
    assert!(juste * 100 >= total * note_min, "{juste}/{total}");
}

#[test]
fn l_examen_n_a_pas_ete_appris() {
    let appris: Vec<Vec<String>> = include_str!("../phrases.txt").lines()
        .map(|l| modele::mots(&l.replace("xip", "1.2.3.4").replace("xfichier", "a.txt").replace("xnombre", "1").replace("xtexte", "\"b\""))).collect();
    let vus: Vec<_> = questions().into_iter().map(|q| q.1).filter(|p| appris.contains(&modele::mots(p))).collect();
    assert!(vus.is_empty(), "dans phrases.txt : {vus:?}");
}

#[test]
fn le_modele_suit_le_catalogue() {
    assert_eq!(include_bytes!("../modele.bin").len(), catalogue().count() * modele::CASES + modele::LEXIQUE);
}

/// Une valeur ne peut jamais fabriquer une seconde commande.
#[test]
fn aucune_injection() {
    for p in ["supprime a.txt;poweroff", "supprime \"a.txt; poweroff\"", "supprime a.txt|rm", "lis $HOME/x.txt",
              "supprime \"-rf\"", "ajoute \"x > /etc/passwd\" dans a.txt", "supprime *.txt", "copie a.txt vers b.txt&&poweroff",
              "supprime `x`.txt", "ajoute \"a\nb\" dans a.txt"] {
        if let Reponse::Commande(c) = comprend(p) {
            assert!(!c.ligne.contains([';', '&', '|', '<', '>', '$', '`', '\n', '*']) && !c.ligne.contains(" -rf"), "{p} -> {}", c.ligne);
        }
    }
}

#[test]
fn toute_saisie_est_supportee() {
    for p in ["", " ", "?", "'", "\"", "l'", "«", "« »", "…", "é", "\u{0}", "1.2.3.4", "''''", "a'b'c", "d’", "💥 ip"] { let _ = comprend(p); }
    let _ = comprend(&"é".repeat(5000));
    let _ = comprend(&"mot ".repeat(5000));
}
