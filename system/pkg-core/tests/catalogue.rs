//! Catalogue signe : ouverture, recherche, fiche, espace, mises a jour.
use bouchaud_pkg_core::catalogue::{ouvre, Catalogue};
use bouchaud_pkg_core::depot::Statut;
use bouchaud_pkg_core::etat::Etat;
use bouchaud_pkg_core::installateur::{installe, Echec, Emplacements, Stockage, QUOTA_OCTETS};
use bouchaud_pkg_core::manifeste::{analyse, Refus};
use bouchaud_pkg_core::CleDeConfiance;

const IDX7: &[u8] = include_bytes!("vecteurs/depot-7.bidx");
const IDX3: &[u8] = include_bytes!("vecteurs/depot-3.bidx");
const DEMO1: &[u8] = include_bytes!("vecteurs/demo-1.0.bpkg");
const PUB: &str = include_str!("vecteurs/cle-test.pub");

fn cles() -> Vec<CleDeConfiance> {
    let mut k = [0u8; 32];
    for i in 0..32 { k[i] = u8::from_str_radix(&PUB[2 * i..2 * i + 2], 16).unwrap(); }
    vec![CleDeConfiance { nom: "test", publique: k, quantique: None, developpement: true }]
}

fn cat() -> Catalogue { ouvre(IDX7, &cles()).unwrap() }

fn paquet(id: &str, v: &str, taille: u64) -> bouchaud_pkg_core::manifeste::Paquet {
    let m = format!("bouchaud-paquet-v1\nid={id}\nnom={id}\nversion={v}\ntaille={taille}\ncharge_sha256={}\ncharge_octets=1\nicone=-\nlance=-\n", "00".repeat(32));
    analyse(m.as_bytes()).unwrap()
}

#[test]
fn ouverture_signature_et_forme() {
    let c = cat();
    assert_eq!(c.sequence, 7);
    assert_eq!(c.entrees.len(), 2);
    let d = c.get("demo").unwrap();
    assert_eq!((d.nom.as_str(), d.version_texte.as_str(), d.url.as_str()), ("Demo", "2.0", "demo-2.0.bpkg"));
    assert_eq!(d.octets, DEMO2_LEN);
    assert_eq!(d.icone.as_ref().unwrap().0, "icones/demo.png");
    assert!(c.get("libx").unwrap().icone.is_none());
    assert_eq!(ouvre(IDX7, &[]).unwrap_err(), Refus::AucuneCle);
    let autre = vec![CleDeConfiance { nom: "a", publique: [9; 32], quantique: None, developpement: true }];
    assert_eq!(ouvre(IDX7, &autre).unwrap_err(), Refus::SignatureNonFiable);
    // Un octet change, n'importe ou : refuse.
    for i in 0..IDX7.len() {
        let mut v = IDX7.to_vec(); v[i] ^= 1;
        assert!(ouvre(&v, &cles()).is_err(), "octet {i}");
    }
    assert!(ouvre(&IDX7[..IDX7.len() - 1], &cles()).is_err());
}
const DEMO2_LEN: u64 = include_bytes!("vecteurs/demo-2.0.bpkg").len() as u64;

#[test]
fn recherche_et_fiche() {
    let c = cat();
    assert_eq!(c.cherche("DEM").iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["demo"]);
    assert_eq!(c.cherche("partagee").len(), 1, "le resume est cherche");
    assert_eq!(c.cherche("").len(), 2);
    assert!(c.cherche("zzz").is_empty());
    let mut e = Etat::default();
    let f = c.fiche(&e, "demo", QUOTA_OCTETS).unwrap();
    assert_eq!((f.statut, f.installee, f.espace_requis, f.assez_de_place), (Statut::NonInstalle, None, 13, true));
    e.ajoute(&paquet("demo", "1.0", 5), true);
    let f = c.fiche(&e, "demo", QUOTA_OCTETS).unwrap();
    assert_eq!((f.statut, f.installee.as_deref(), f.espace_requis), (Statut::MiseAJourDisponible, Some("1.0"), 8));
    assert_eq!(c.mises_a_jour(&e), [("demo".to_string(), "1.0".to_string(), "2.0".to_string())]);
    e.ajoute(&paquet("demo", "2.0", 13), true);
    assert_eq!(c.fiche(&e, "demo", QUOTA_OCTETS).unwrap().statut, Statut::Installe);
    assert!(c.mises_a_jour(&e).is_empty());
    // Quota : un quota plus petit que l'installe + le requis refuse.
    let f = c.fiche(&Etat::default(), "demo", 12).unwrap();
    assert!(!f.assez_de_place);
    assert!(c.fiche(&e, "absent", QUOTA_OCTETS).is_none());
}

#[test]
fn sequence_du_catalogue() {
    // L'appelant compare les sequences : la plus ancienne ne remplace pas la plus recente.
    assert!(ouvre(IDX3, &cles()).unwrap().sequence < cat().sequence);
}

#[derive(Default)]
struct Vide;
impl Stockage for Vide {
    fn ecrit(&mut self, _: &str, _: &[u8], _: bool) -> Result<(), ()> { Ok(()) }
    fn lit(&self, _: &str) -> Option<Vec<u8>> { None }
    fn renomme(&mut self, _: &str, _: &str) -> Result<(), ()> { Ok(()) }
    fn supprime(&mut self, _: &str) -> Result<(), ()> { Ok(()) }
    fn existe(&self, _: &str) -> bool { false }
    fn liste(&self, _: &str) -> Vec<String> { vec![] }
    fn synchronise(&mut self) -> Result<(), ()> { Ok(()) }
}

#[test]
fn le_quota_refuse_avant_toute_ecriture() {
    // demo 1.0 annonce taille=6 (ELF-v1) + 7 (icone) ; un etat deja plein l'empeche.
    let mut m = Vide;
    let e = Emplacements { racine: "/persist/apps", etat: "/persist/.bouchaud/paquets" };
    // Etat illisible -> Stockage ; on verifie plutot via un stockage qui porte un etat plein.
    struct Plein;
    impl Stockage for Plein {
        fn ecrit(&mut self, _: &str, _: &[u8], _: bool) -> Result<(), ()> { panic!("rien ne doit etre ecrit") }
        fn lit(&self, c: &str) -> Option<Vec<u8>> {
            let mut s = Etat::default();
            s.ajoute(&paquet("gros", "1", QUOTA_OCTETS), true);
            (c == "/persist/.bouchaud/paquets").then(|| s.serialise().into_bytes())
        }
        fn renomme(&mut self, _: &str, _: &str) -> Result<(), ()> { Ok(()) }
        fn supprime(&mut self, _: &str) -> Result<(), ()> { Ok(()) }
        fn existe(&self, _: &str) -> bool { false }
        fn liste(&self, _: &str) -> Vec<String> { vec![] }
        fn synchronise(&mut self) -> Result<(), ()> { Ok(()) }
    }
    let r = installe(&mut Plein, &e, DEMO1, &cles());
    assert!(matches!(r, Err(Echec::Espace { libre: 0, .. })), "{r:?}");
    let _ = &mut m;
}
