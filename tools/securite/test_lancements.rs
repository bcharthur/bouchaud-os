//! Ce que le bureau peut faire lancer au noyau, et rien d'autre.
//!     rustc --edition 2021 --test -o /tmp/lancements tools/securite/test_lancements.rs && /tmp/lancements
extern crate alloc;
#[path = "../../src/kernel/security/lancements.rs"]
mod lancements;
use lancements::permis;

fn env(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }
fn essai(chemin: &str, v: &[&str]) -> bool { permis(chemin, &env(v), &[], |c| c.ends_with("/Carnet.bo")).is_ok() }

#[test]
fn les_programmes_du_bureau_s_ouvrent_avec_ce_qu_ils_attendent() {
    assert!(essai("/bin/notes-gui", &["BO_NOTES_FICHIER=/home/a/une note = deux.txt"]));
    assert!(essai("/bin/visuels-reglages", &["VISUELS_PANNEAU=1", "VISUELS_PAGE=wifi"]));
    assert!(essai("/bo-navigateur", &[]));
    assert!(essai("/bo-navigateur", &["BOUCHAUD_M9_URL=https://exemple.fr/?a=b", "BO_CONNEXION=1"]));
    assert!(essai("/Applications/Carnet.bo", &[]));
}

#[test]
fn aucun_autre_programme() {
    for chemin in ["/bin/sh", "/usr/bin/bash", "/tmp/x", "/bin/updated", "/bin/../bin/notes-gui", "bin/notes-gui", "/bin/fonds-ecran", ""] {
        assert!(!essai(chemin, &[]), "{chemin}");
    }
}

#[test]
fn aucune_variable_qui_ferait_charger_autre_chose() {
    assert!(!essai("/bin/notes-gui", &["LD_PRELOAD=/tmp/x.so"]));
    assert!(!essai("/bin/notes-gui", &["BO_NOTES_FICHIER=a", "LD_LIBRARY_PATH=/tmp"]));
    assert!(!essai("/bin/notes-gui", &["BO_NOTES_FICHIER=a\nLD_PRELOAD=x"]));
    assert!(!essai("/bin/notes-gui", &["BO_NOTES_FICHIER=a", "BO_NOTES_FICHIER=b"]));
    assert!(!essai("/bin/notes-gui", &["BO_NOTES_FICHIER"]));
    assert!(!essai("/bin/calculatrice-gui", &["BO_NOTES_FICHIER=a"]));
    // Une application installee ne recoit rien du bureau.
    assert!(!essai("/Applications/Carnet.bo", &["LD_PRELOAD=/tmp/x.so"]));
}

#[test]
fn le_pont_x11_n_ouvre_qu_un_programme_du_systeme() {
    assert!(essai("/bin/xbridge", &["BO_XBRIDGE_CMD=/usr/bin/app-putty", "BO_XBRIDGE_NOM=Putty"]));
    for c in ["/usr/bin/bash -c x", "/usr/bin/../../tmp/x", "/usr/bin/", "/usr/bin/a/b", "/tmp/x", "/usr/bin/..", "/usr/bin/a;b", "/usr/bin/$(x)"] {
        assert!(!essai("/bin/xbridge", &[&format!("BO_XBRIDGE_CMD={c}")]), "{c}");
    }
    let ide = env(&["CARGO_HOME=/usr/lib/rust/cargo-home", "BO_XBRIDGE_CMD=/usr/lib/jvm/bin/java -Xmx1g @/rustrover.args"]);
    assert!(permis("/bin/xbridge", &ide, &ide, |_| false).is_ok());
    assert!(permis("/bin/notes-gui", &ide, &ide, |_| false).is_err());
    let mut autre = ide.clone();
    autre.push("LD_PRELOAD=/tmp/x.so".into());
    assert!(permis("/bin/xbridge", &autre, &ide, |_| false).is_err());
    assert!(permis("/bin/xbridge", &ide, &[], |_| false).is_err());
}
