//! Bibliotheque d'applications : signature, versions, dependances, etat, recherche.
use bouchaud_pkg_core::depot::{plan_desinstallation, Depot, Erreur, Statut};
use bouchaud_pkg_core::etat::Etat;
use bouchaud_pkg_core::manifeste::{analyse, verifie_charge, verifie_signe, Refus};
use bouchaud_pkg_core::version::Version;
use bouchaud_pkg_core::CleDeConfiance;

fn man(id: &str, nom: &str, v: &str, deps: &[&str]) -> Vec<u8> {
    let mut s = format!("bouchaud-paquet-v1\nid={id}\nnom={nom}\nversion={v}\ntaille=1000\ncharge_sha256={}\ncharge_octets=42\nicone=icones/{id}.png\nlance=-\n", "ab".repeat(32));
    for d in deps { s += &format!("depend={d}\n"); }
    s.into_bytes()
}
fn p(id: &str, v: &str, deps: &[&str]) -> bouchaud_pkg_core::manifeste::Paquet {
    analyse(&man(id, id, v, deps)).unwrap()
}

#[test]
fn versions_numeriques() {
    let v = |t| Version::analyse(t).unwrap();
    assert!(v("2026.10") > v("2026.9"));
    assert_eq!(v("1.2"), v("1.2.0"));
    assert!(Version::analyse("01.2").is_none() && Version::analyse("1..2").is_none());
    assert!(Version::analyse("1.2-beta").is_none() && Version::analyse("").is_none());
}

#[test]
fn manifeste_strict() {
    let ok = p("rustrover", "2026.1.2", &["jbr", "libx>=1.2"]);
    assert_eq!(ok.icone.as_deref(), Some("icones/rustrover.png"));
    assert_eq!(ok.dependances.len(), 2);
    let s = String::from_utf8(man("a", "A", "1", &[])).unwrap();
    for (mauvais, quoi) in [
        (s.replace("id=a", "id=A"), "id majuscule"),
        (s.replace("icone=icones/a.png", "icone=../a.png"), "icone hors paquet"),
        (s.replace("icone=icones/a.png", "icone=/etc/passwd"), "icone absolue"),
        (s.replace("taille=1000", "taille=0"), "taille nulle"),
        (s.trim_end().to_string(), "pas de LF final"),
        (s.replace("nom=A", "nom=A|B"), "pipe dans le nom"),
        (format!("{s}depend=b\ndepend=a\n"), "deps non triees"),
        (format!("{s}depend=b\ndepend=b\n"), "doublon"),
        (format!("x{s}"), "prefixe"),
    ] {
        assert!(analyse(mauvais.as_bytes()).is_err(), "{quoi}");
    }
}

#[test]
fn signature_et_charge() {
    // La signature est verifiee par le vrai Ed25519 de update-core.
    let m = man("a", "A", "1", &[]);
    assert_eq!(verifie_signe(&m, &[0; 64], &[]).unwrap_err(), Refus::AucuneCle);
    let cle = CleDeConfiance { nom: "test", publique: [7; 32], quantique: None, developpement: true };
    assert_eq!(verifie_signe(&m, &[0; 64], &[cle]).unwrap_err(), Refus::SignatureNonFiable);
    let pq = analyse(&m).unwrap();
    assert_eq!(verifie_charge(&pq, 41, &[0xab; 32]), Err(Refus::ChargeLongueur));
    assert_eq!(verifie_charge(&pq, 42, &[0xac; 32]), Err(Refus::ChargeEmpreinte));
    assert_eq!(verifie_charge(&pq, 42, &[0xab; 32]), Ok(()));
}

fn depot() -> Depot {
    let mut d = Depot::default();
    d.ajoute(p("rustrover", "2", &["jbr", "libx>=1.2"]));
    d.ajoute(p("jbr", "17", &["libx"]));
    d.ajoute(p("libx", "1.5", &[]));
    d.ajoute(p("libx", "1.1", &[])); // plus ancienne : ignoree
    d.ajoute(p("cyc-a", "1", &["cyc-b"]));
    d.ajoute(p("cyc-b", "1", &["cyc-a"]));
    d.ajoute(p("vieille", "1", &["libx>=9"]));
    d.ajoute(p("orph", "1", &["manque"]));
    d
}

#[test]
fn plans_installation() {
    let d = depot();
    let e = Etat::default();
    assert_eq!(d.plan_installation(&e, "rustrover").unwrap(), ["libx", "jbr", "rustrover"]);
    assert_eq!(d.plan_installation(&e, "cyc-a").unwrap_err(), Erreur::Cycle("cyc-a".into()));
    assert_eq!(d.plan_installation(&e, "vieille").unwrap_err(), Erreur::VersionInsuffisante("libx".into()));
    assert_eq!(d.plan_installation(&e, "orph").unwrap_err(), Erreur::Absent("manque".into()));
    assert_eq!(d.plan_installation(&e, "zzz").unwrap_err(), Erreur::Inconnu("zzz".into()));
    let mut e2 = Etat::default();
    e2.ajoute(&p("libx", "1.5", &[]), false);
    assert_eq!(d.plan_installation(&e2, "rustrover").unwrap(), ["jbr", "rustrover"]);
}

#[test]
fn mise_a_jour_et_anti_retour() {
    let d = depot();
    let mut e = Etat::default();
    e.ajoute(&p("libx", "1.0", &[]), true);
    assert_eq!(d.statut(&e, "libx"), Statut::MiseAJourDisponible);
    assert_eq!(d.mises_a_jour(&e), [("libx".to_string(), "1.0".to_string(), "1.5".to_string())]);
    assert_eq!(d.plan_installation(&e, "libx").unwrap(), ["libx"]);
    e.ajoute(&p("libx", "1.5", &[]), false);
    assert!(e.get("libx").unwrap().explicite, "une mise a jour garde le choix de l'utilisateur");
    assert_eq!(d.plan_installation(&e, "libx").unwrap_err(), Erreur::DejaAJour("libx".into()));
    e.ajoute(&p("libx", "2.0", &[]), false);
    assert_eq!(d.plan_installation(&e, "libx").unwrap_err(), Erreur::Retour("libx".into()));
    assert_eq!(d.statut(&e, "absent"), Statut::NonInstalle);
}

#[test]
fn desinstallation_et_orphelins() {
    let d = depot();
    let mut e = Etat::default();
    for id in d.plan_installation(&e, "rustrover").unwrap() {
        let explicite = id == "rustrover";
        e.ajoute(d.get(&id).unwrap(), explicite);
    }
    assert_eq!(plan_desinstallation(&e, "libx").unwrap_err(), Erreur::Requis(vec!["jbr".into(), "rustrover".into()]));
    assert_eq!(plan_desinstallation(&e, "zzz").unwrap_err(), Erreur::NonInstalle("zzz".into()));
    assert_eq!(plan_desinstallation(&e, "rustrover").unwrap(), ["rustrover", "jbr", "libx"]);
    e.ajoute(d.get("libx").unwrap(), true);
    assert_eq!(plan_desinstallation(&e, "rustrover").unwrap(), ["rustrover", "jbr"]);
    assert_eq!(e.taille_totale(), 3000);
}

#[test]
fn persistance_et_ecriture_interrompue() {
    let d = depot();
    let mut e = Etat::default();
    e.ajoute(d.get("jbr").unwrap(), false);
    e.ajoute(d.get("libx").unwrap(), true);
    let t = e.serialise();
    assert_eq!(Etat::analyse(&t).unwrap(), e);
    assert_eq!(Etat::analyse(&Etat::default().serialise()).unwrap(), Etat::default());
    for n in 0..t.len() { assert!(Etat::analyse(&t[..n]).is_none(), "tronque a {n}"); }
    assert!(Etat::analyse(&t.replace("fin=2", "fin=3")).is_none());
    assert!(Etat::analyse(&t.replace("|1|", "|2|")).is_none());
    assert!(Etat::analyse(&format!("{t}x|1|1|1|\n")).is_none());
}

#[test]
fn recherche() {
    let d = depot();
    let ids = |q| d.cherche(q).iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids("RUST"), ["rustrover"]);
    assert_eq!(ids("lib"), ["libx"]);
    assert_eq!(ids("cyc"), ["cyc-a", "cyc-b"]);
    assert_eq!(ids("-b"), ["cyc-b"]);
    assert!(ids("nada").is_empty());
    assert_eq!(ids("").len(), d.tous().len());
}
