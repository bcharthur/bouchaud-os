//! Ce que le noyau ecrit, Insights le relit a l'identique ; coupe ou modifie,
//! rien n'est devine. Lance par `tools/ci/run_host_tests.sh`.
extern crate alloc;

#[path = "../../src/kernel/services"]
#[allow(dead_code)]
mod services {
    pub mod registre;
    pub mod texte;
}

use services::registre::{declare_topologie, Etat, Genre, Id, Kpi, Registre, SERVICES_MAX};
use services::texte::{ecris, lis, Systeme};

const SYSTEME: Systeme = Systeme {
    maintenant_ns: u64::MAX, navigateur: 12, tas_utilise: 3, tas_total: 4, processus: 5, pci: 6,
    fichiers_ram: 7, touches_client: 8, touches_bureau: 9, plein_ecran: 10,
};

#[test]
fn tout_revient_a_l_identique() {
    let mut r = Registre::neuf();
    declare_topologie(&mut r);
    r.kpi("net.dns", Kpi { latence_us: Some(0), rss_octets: Some(u64::MAX), instances: Some(3), ..Kpi::default() }, 9);
    r.erreur("net.dns", "pas\tde\nreponse", 77);
    let (s, lues) = lis(&ecris(r.entrees(), &SYSTEME)).unwrap();
    assert_eq!((s, lues.len()), (SYSTEME, r.entrees().len()));
    for (a, b) in r.entrees().iter().zip(&lues) {
        assert_eq!((a.id.texte(), a.parent.texte(), a.genre, a.etat), (b.id.texte(), b.parent.texte(), b.genre, b.etat));
        assert_eq!((a.erreurs, a.derniere_transition_ns), (b.erreurs, b.derniere_transition_ns));
        let k = |k: &Kpi| (k.latence_us, k.rss_octets, k.instances, k.cpu_pour_mille, k.pid);
        assert_eq!(k(&a.kpi), k(&b.kpi));
    }
    let dns = lues.iter().find(|e| e.id.egale("net.dns")).unwrap();
    // Zero est une mesure, l'absence n'en est pas une.
    assert_eq!((dns.kpi.latence_us, dns.kpi.pid), (Some(0), None));
    assert_eq!(dns.raison.texte(), "pas de reponse");
}

#[test]
fn chaque_etat_et_chaque_genre_font_l_aller_retour() {
    let mut e = services::registre::Entree::vide();
    e.id = Id::depuis("x");
    for etat in [Etat::Inconnu, Etat::Demarrage, Etat::Actif, Etat::Repos, Etat::Attente, Etat::Degrade, Etat::Reprise, Etat::Arrete, Etat::Panne, Etat::Indisponible] {
        for genre in [Genre::Noyau, Genre::Pilote, Genre::Protocole, Genre::Service, Genre::Processus, Genre::Etape, Genre::Groupe] {
            (e.etat, e.genre) = (etat, genre);
            let lue = lis(&ecris(&[e], &SYSTEME)).unwrap().1[0];
            assert_eq!((lue.etat, lue.genre), (etat, genre));
        }
    }
}

#[test]
fn un_texte_coupe_ou_modifie_est_refuse() {
    let mut r = Registre::neuf();
    declare_topologie(&mut r);
    assert!(r.entrees().len() <= SERVICES_MAX);
    let bon = ecris(r.entrees(), &SYSTEME);
    for n in (0..bon.len() - 4).step_by(7) { assert!(lis(&bon[..n]).is_none(), "{n}"); }
    for faux in ["", "fin\n", "systeme\t1\nfin\n"] { assert!(lis(faux).is_none()); }
    assert!(lis(&bon.replacen("service\t", "service\tde trop\t", 1)).is_none());
}
