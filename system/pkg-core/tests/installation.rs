//! Installation transactionnelle : bout en bout sur de VRAIS paquets signes
//! (`tests/vecteurs/*.bpkg`, cle de test), avec pannes injectees.
use bouchaud_pkg_core::charge;
use bouchaud_pkg_core::depot::Erreur;
use bouchaud_pkg_core::installateur::*;
use bouchaud_pkg_core::manifeste::Refus;
use bouchaud_pkg_core::CleDeConfiance;
use std::collections::BTreeMap;

const LIBX: &[u8] = include_bytes!("vecteurs/libx-1.5.bpkg");
const DEMO1: &[u8] = include_bytes!("vecteurs/demo-1.0.bpkg");
const DEMO2: &[u8] = include_bytes!("vecteurs/demo-2.0.bpkg");
const PUB: &str = include_str!("vecteurs/cle-test.pub");

fn cles() -> Vec<CleDeConfiance> {
    let mut k = [0u8; 32];
    for i in 0..32 { k[i] = u8::from_str_radix(&PUB[2 * i..2 * i + 2], 16).unwrap(); }
    vec![CleDeConfiance { nom: "test", publique: k, quantique: None, developpement: true }]
}

const E: Emplacements<'static> = Emplacements { racine: "/persist/apps", etat: "/persist/.bouchaud/paquets" };

/// Systeme de fichiers en memoire. `budget` : nombre d'operations avant la
/// panne (usize::MAX = jamais) ; `sync_copie` : l'image durable (ce qui a survecu).
#[derive(Clone, Default)]
struct Mem {
    f: BTreeMap<String, (Vec<u8>, bool)>,
    budget: Option<usize>,
    ops: usize,
}

impl Mem {
    fn tic(&mut self) -> Result<(), ()> {
        self.ops += 1;
        match self.budget { Some(b) if self.ops > b => Err(()), _ => Ok(()) }
    }
    fn arbre(&self, p: &str) -> Vec<String> {
        let pre = format!("{p}/");
        self.f.keys().filter(|k| k.as_str() == p || k.starts_with(&pre)).cloned().collect()
    }
}

impl Stockage for Mem {
    fn ecrit(&mut self, c: &str, o: &[u8], x: bool) -> Result<(), ()> { self.tic()?; self.f.insert(c.into(), (o.to_vec(), x)); Ok(()) }
    fn lit(&self, c: &str) -> Option<Vec<u8>> { self.f.get(c).map(|v| v.0.clone()) }
    fn renomme(&mut self, de: &str, vers: &str) -> Result<(), ()> {
        self.tic()?;
        if self.f.contains_key(de) { let v = self.f.remove(de).unwrap(); self.f.insert(vers.into(), v); return Ok(()); }
        let src = self.arbre(de);
        if src.is_empty() || !self.arbre(vers).is_empty() { return Err(()); }
        for k in src { let v = self.f.remove(&k).unwrap(); self.f.insert(format!("{vers}{}", &k[de.len()..]), v); }
        Ok(())
    }
    fn supprime(&mut self, c: &str) -> Result<(), ()> { self.tic()?; for k in self.arbre(c) { self.f.remove(&k); } Ok(()) }
    fn existe(&self, c: &str) -> bool { !self.arbre(c).is_empty() }
    fn liste(&self, d: &str) -> Vec<String> {
        let pre = format!("{d}/");
        let mut v: Vec<String> = self.f.keys().filter_map(|k| k.strip_prefix(&pre)).map(|r| r.split('/').next().unwrap().to_string()).collect();
        v.dedup(); v
    }
    fn synchronise(&mut self) -> Result<(), ()> { self.tic() }
}

fn installe_tout(m: &mut Mem) {
    installe(m, &E, LIBX, &cles()).unwrap();
    installe(m, &E, DEMO1, &cles()).unwrap();
}

#[test]
fn installation_de_bout_en_bout() {
    let mut m = Mem::default();
    // Sans sa dependance, le paquet est refuse.
    assert_eq!(installe(&mut m, &E, DEMO1, &cles()).unwrap_err(), Echec::Plan(Erreur::Absent("libx".into())));
    assert!(!m.existe("/persist/apps/demo"));
    installe_tout(&mut m);
    assert_eq!(m.lit("/persist/apps/demo/bin/demo").unwrap(), b"ELF-v1");
    assert!(m.f["/persist/apps/demo/bin/demo"].1, "executable");
    assert_eq!(m.lit("/persist/apps/demo/icones/demo.png").unwrap(), b"PNGDATA");
    assert!(m.existe("/persist/apps/demo/.manifeste") && m.existe("/persist/apps/demo/.signature"));
    assert!(!m.existe("/persist/apps/.tmp") && !m.existe("/persist/apps/.old"));
    assert_eq!(chemin_lancement(&m, &E, "demo").as_deref(), Some("/persist/apps/demo/bin/demo"));
    assert_eq!(chemin_lancement(&m, &E, "libx"), None);
    // Persistance : ce qu'un redemarrage relirait.
    let etat = lit_etat(&m, &E).unwrap();
    assert_eq!(etat.tous().len(), 2);
    assert_eq!(etat.get("demo").unwrap().version_texte, "1.0");
    // Mise a jour, anti-retour, deja a jour.
    installe(&mut m, &E, DEMO2, &cles()).unwrap();
    assert_eq!(m.lit("/persist/apps/demo/bin/demo").unwrap(), b"ELF-v2");
    assert_eq!(installe(&mut m, &E, DEMO1, &cles()).unwrap_err(), Echec::Plan(Erreur::Retour("demo".into())));
    assert_eq!(installe(&mut m, &E, DEMO2, &cles()).unwrap_err(), Echec::Plan(Erreur::DejaAJour("demo".into())));
    // Desinstallation : la dependance requise reste, puis part avec son dernier utilisateur.
    assert_eq!(retire(&mut m, &E, "libx").unwrap_err(), Echec::Plan(Erreur::Requis(vec!["demo".into()])));
    assert_eq!(retire(&mut m, &E, "demo").unwrap(), ["demo"]);
    assert!(!m.existe("/persist/apps/demo") && m.existe("/persist/apps/libx"));
    assert_eq!(lit_etat(&m, &E).unwrap().tous().len(), 1);
}

#[test]
fn refus_de_signature_de_charge_et_de_cle() {
    let mut m = Mem::default();
    assert_eq!(installe(&mut m, &E, LIBX, &[]).unwrap_err(), Echec::Paquet(Refus::AucuneCle));
    let autre = vec![CleDeConfiance { nom: "autre", publique: [9; 32], quantique: None, developpement: true }];
    assert_eq!(installe(&mut m, &E, LIBX, &autre).unwrap_err(), Echec::Paquet(Refus::SignatureNonFiable));
    // Un octet du manifeste, de la signature ou de la charge change : refuse, rien d'ecrit.
    let mut vus = 0;
    for i in 0..LIBX.len() {
        let mut v = LIBX.to_vec();
        v[i] ^= 1;
        if installe(&mut m, &E, &v, &cles()).is_ok() { panic!("octet {i} modifie accepte"); }
        vus += 1;
    }
    assert_eq!(vus, LIBX.len());
    assert!(m.f.is_empty(), "un paquet refuse n'ecrit rien : {:?}", m.f.keys().collect::<Vec<_>>());
    // Tronque ou rallonge.
    assert!(installe(&mut m, &E, &LIBX[..LIBX.len() - 1], &cles()).is_err());
    let mut long = LIBX.to_vec(); long.push(0);
    assert!(installe(&mut m, &E, &long, &cles()).is_err());
    assert!(m.f.is_empty());
}

#[test]
fn panne_a_chaque_operation() {
    // Etat de depart : libx + demo 1.0 installes. On installe demo 2.0 en coupant
    // apres N operations, pour chaque N ; apres reprise, l'etat est ANCIEN ou NOUVEAU.
    let mut base = Mem::default();
    installe_tout(&mut base);
    let mut n = 0;
    loop {
        let mut m = base.clone();
        m.ops = 0;
        m.budget = Some(n);
        let r = installe(&mut m, &E, DEMO2, &cles());
        m.budget = None;
        recupere(&mut m, &E).unwrap();
        let etat = lit_etat(&m, &E).unwrap();
        let v = etat.get("demo").unwrap().version_texte.clone();
        let bin = m.lit("/persist/apps/demo/bin/demo").unwrap();
        match (v.as_str(), bin.as_slice()) {
            ("1.0", b"ELF-v1") | ("2.0", b"ELF-v2") => {}
            _ => panic!("coupure apres {n} operations : etat {v}, binaire {bin:?}"),
        }
        assert!(m.existe("/persist/apps/libx"), "la dependance survit (coupure {n})");
        assert!(!m.existe("/persist/apps/.tmp") && !m.existe("/persist/apps/.old"), "restes apres coupure {n}");
        assert_eq!(m.liste("/persist/apps").len(), 2, "dossiers inconnus apres coupure {n}");
        if r.is_ok() { assert_eq!(v, "2.0"); break; }
        n += 1;
        assert!(n < 200);
    }
    assert!(n > 10, "la transaction comporte de nombreuses operations ({n})");
}

#[test]
fn panne_pendant_installation_neuve_et_desinstallation() {
    let mut base = Mem::default();
    installe(&mut base, &E, LIBX, &cles()).unwrap();
    for (nom, installer) in [("installation neuve", true), ("desinstallation", false)] {
        let mut depart = base.clone();
        if !installer { installe(&mut depart, &E, DEMO1, &cles()).unwrap(); }
        for n in 0..60 {
            let mut m = depart.clone();
            m.ops = 0; m.budget = Some(n);
            let _ = if installer { installe(&mut m, &E, DEMO1, &cles()).map(|_| ()) } else { retire(&mut m, &E, "demo").map(|_| ()) };
            m.budget = None;
            recupere(&mut m, &E).unwrap();
            let etat = lit_etat(&m, &E).unwrap();
            let present = etat.get("demo").is_some();
            assert_eq!(present, m.existe("/persist/apps/demo"), "{nom}, coupure {n} : etat et dossier divergent");
            if present { assert_eq!(m.lit("/persist/apps/demo/bin/demo").unwrap(), b"ELF-v1"); }
            assert!(!m.existe("/persist/apps/.tmp") && !m.existe("/persist/apps/.old"));
        }
    }
}

#[test]
fn etat_illisible_jamais_ecrase() {
    let mut m = Mem::default();
    m.ecrit(E.etat, b"n'importe quoi", false).unwrap();
    assert_eq!(installe(&mut m, &E, LIBX, &cles()).unwrap_err(), Echec::Stockage("etat illisible"));
    assert_eq!(m.lit(E.etat).unwrap(), b"n'importe quoi");
}

#[test]
fn charge_hostile() {
    let c = |e: &[(&str, bool, &[u8])]| charge::encode(e);
    for (mauvais, quoi) in [
        (c(&[("../x", false, b"a")]), "remontee"),
        (c(&[("/etc/x", false, b"a")]), "absolu"),
        (c(&[("a//b", false, b"a")]), "segment vide"),
        (c(&[("a", false, b"1"), ("a", false, b"2")]), "doublon"),
        (c(&[("a", false, b"1"), ("a/b", false, b"2")]), "fichier et dossier"),
        (c(&[(".manifeste", false, b"x")]), "reserve"),
        (c(&[]), "vide"),
        (vec![b'L', 1, b'a', 0, 0, 0, 0], "genre inconnu"),
        (vec![b'F', 5, b'a'], "tronquee"),
    ] {
        assert!(charge::analyse(&mauvais, 1000).is_err(), "{quoi}");
    }
    assert!(charge::analyse(&c(&[("a", false, b"123456")]), 5).is_err(), "plus grosse que la taille");
    assert_eq!(charge::analyse(&c(&[("bin/a", true, b"12")]), 5).unwrap().len(), 1);
}
