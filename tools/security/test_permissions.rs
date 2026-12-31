//! `rustc --edition 2021 --test tools/security/test_permissions.rs`
#![allow(dead_code)]
extern crate alloc;
#[path = "../../src/kernel/security/permissions.rs"]
mod permissions;
use permissions::{Permission::*, *};

const TOUTES: [Permission; PERMISSIONS.len()] = PERMISSIONS;

#[test]
fn a_qui_appartient_un_programme() {
    assert_eq!(application_de("/home/atelier/Applications/mGBA/programme"), Some("mGBA"));
    assert_eq!(application_de("/home/atelier/Applications/Jeu/squashfs-root/AppRun"), Some("Jeu"));
    assert_eq!(application_de("/persist/apps/demo/bin/demo"), Some("demo"));
    assert_eq!(application_de("/usr/bin/wine"), Some(WINDOWS));
    assert_eq!(application_de("/usr/lib/wine/x86_64-unix/wineserver"), Some(WINDOWS));
    // Le systeme n'est pas une application telechargee ; un nom voisin non plus.
    for systeme in ["/bin/prog", "/usr/lib/frame/frame-ui", "/usr/bin/winecfg", "/home/atelier/Applications", "/home/atelier/ApplicationsX/a/b"] {
        assert_eq!(application_de(systeme), None, "{systeme}");
    }
}

#[test]
fn un_autre_editeur_n_herite_de_rien() {
    let (cle, autre) = (Editeur::Cle([0xA5; 32]), Editeur::Cle([7; 32]));
    let mut r = Registre::neuf();
    let n = r.numero("Carnet.bo");
    // Des reponses d'avant que l'editeur soit retenu restent a l'application.
    r.decide(n, Reseau, true, 0);
    assert_eq!(r.editeur(n), None);
    assert_eq!(r.reconnait(n, cle, true), Reconnue::Nouvelle);
    assert_eq!((r.editeur(n), r.editeur(0), cle.montre().as_str()), (Some(cle), None, "signée a5a5"));
    assert_eq!(r.reconnait(n, cle, true), Reconnue::Connue);
    assert!(r.permise(n, Reseau));
    for faux in [autre, Editeur::Empreinte([0xA5; 32]), Editeur::Systeme] {
        assert_eq!(r.reconnait(n, faux, true), Reconnue::Etrangere);
        assert_eq!(r.reconnait(n, cle, true), Reconnue::Connue, "le refus ne change rien");
    }
    // Le disque le retient, et l'emporte sur ce qu'on a cru avant de le lire.
    let texte = r.exporte();
    let mut relu = Registre::neuf();
    let m = relu.numero("Carnet.bo");
    assert_eq!(relu.reconnait(m, autre, false), Reconnue::Nouvelle);
    relu.importe(&texte);
    assert_eq!(relu.reconnait(m, autre, true), Reconnue::Etrangere);
    assert_eq!(relu.reconnait(m, cle, true), Reconnue::Connue);
    assert!(relu.permise(m, Reseau));
    // Desinstallee puis remplacee : ses donnees restent fermees a l'autre.
    relu.oublie("Carnet.bo");
    assert_eq!(relu.reconnait(m, autre, true), Reconnue::Etrangere);
    // Ses donnees supprimees, un autre peut prendre le nom : sans aucun droit.
    relu.decide(m, Fichiers, true, 0);
    assert_eq!(relu.reconnait(m, autre, false), Reconnue::Nouvelle);
    assert!(!relu.permise(m, Fichiers));
    assert_eq!(relu.reconnait(0, cle, false), Reconnue::Etrangere);
}

#[test]
fn un_editeur_mal_ecrit_n_est_pas_lu() {
    let hexa = "a5".repeat(32);
    for (ligne, lu) in [(format!("= cle:{hexa} A.bo"), true), ("= systeme A.bo".into(), true), (format!("= empreinte:{hexa} A.bo"), true),
        (format!("= cle:{} A.bo", &hexa[2..]), false), (format!("= cle:{} A.bo", hexa.to_uppercase()), false),
        (format!("= cle:{}\u{e9} A.bo", &hexa[2..]), false), (format!("= autre:{hexa} A.bo"), false), ("= systeme ".into(), false), ("= systeme".into(), false)]
    {
        let mut r = Registre::neuf();
        r.importe(&format!("PERMISSIONS1\n{ligne}\n"));
        assert_eq!(r.exporte().contains("\n= "), lu, "{ligne}");
    }
}

#[test]
fn un_nom_trompeur_ne_prend_pas_l_identite_d_une_autre() {
    let long = format!("/Applications/{}/p", "a".repeat(65));
    for chemin in ["/Applications/Programmes Windows/p", "/Applications/a\tb/p", "/Applications/a\nb/p", &long] {
        let nom = application_de(chemin).expect("toujours une application");
        assert_ne!(nom, WINDOWS);
        let mut r = Registre::neuf();
        let n = r.numero(nom);
        assert!(TOUTES.iter().all(|&p| !r.permise(n, p)));
    }
}

#[test]
fn ce_que_protege_chaque_permission() {
    for (chemin, attendu) in [
        ("/persist/home/root/Documents/a", Some(Fichiers)), ("/Documents", Some(Fichiers)), ("/Images/a", Some(Fichiers)), ("/T\u{e9}l\u{e9}chargements/a", Some(Fichiers)),
        ("/home/atelier/Documents/a", Some(Fichiers)), ("/avant", Some(Fichiers)), ("/avant/2026-12-30 23h40/Documents/a", Some(Fichiers)), ("/home/atelier", Some(Fichiers)),
        ("/persist/Downloads/a.gba", Some(Fichiers)), ("/root/x", Some(Fichiers)),
        ("/media/CLE/photo", Some(Cles)), ("/media", Some(Cles)), ("/dev/dri/renderD128", Some(Graphique)),
        ("/home/atelier/Applications/.maison/x", None), ("/home/atelier/Applications/mGBA/programme", None),
        ("/home/atelier/.opengl/libGL.so.1", None), ("/tmp/x", None), ("/usr/lib/a.so", None), ("/dev/dsp", None),
        ("/homes/x", None), ("/mediatheque", None), ("/home", None), ("/persist", None),
    ] { assert_eq!(pour_chemin(chemin), attendu, "{chemin}"); }
    assert_eq!(pour_socket(2), Some(Reseau));
    assert_eq!(pour_socket(10), Some(Reseau));
    assert_eq!(pour_socket(1), None);
}

#[test]
fn rien_n_est_permis_sans_reponse() {
    let mut r = Registre::neuf();
    let n = r.numero("jeu");
    for p in TOUTES {
        assert!(!r.permise(n, p));
        // Sans bureau, personne ne peut repondre : refus immediat.
        assert_eq!(r.demande(n, p, "x", false, 10), Reponse::Refuse);
        assert_eq!(r.demande(n, p, "x", true, 10), Reponse::Attendre);
    }
    // Un numero inconnu n'ouvre rien ; 0 n'est pas une application.
    assert!(!r.permise(99, Reseau));
    assert_eq!(r.demande(99, Reseau, "", true, 0), Reponse::Refuse);
    assert!(!r.decide(99, Reseau, true, 0));
    assert!(r.permise(0, Reseau));
}

#[test]
fn une_reponse_vaut_pour_une_application_et_une_permission() {
    let mut r = Registre::neuf();
    let (a, b) = (r.numero("a"), r.numero("b"));
    assert_eq!(r.demande(a, Reseau, "", true, 0), Reponse::Attendre);
    assert_eq!(r.question(0).unwrap().nom, "a");
    assert!(r.decide(a, Reseau, true, 5));
    assert!(r.question(5).is_none());
    assert_eq!(r.demande(a, Reseau, "", true, 6), Reponse::Permis);
    assert!(!r.permise(a, Fichiers) && !r.permise(b, Reseau));
    // Retirer agit des la demande suivante, sans reposer la question.
    assert!(r.decide(a, Reseau, false, 7));
    assert_eq!(r.demande(a, Reseau, "", true, 8), Reponse::Refuse);
    assert!(!r.permise(a, Reseau));
}

#[test]
fn une_question_ignoree_n_insiste_pas() {
    let mut r = Registre::neuf();
    let n = r.numero("a");
    let mut t = 0;
    for _ in 0..QUESTIONS_IGNOREES_MAX {
        assert_eq!(r.demande(n, Cles, "", true, t), Reponse::Attendre);
        r.sans_reponse(n, Cles, t);
        // Un second fil qui attendait la meme reponse ne compte pas double.
        r.sans_reponse(n, Cles, t);
        assert_eq!(r.demande(n, Cles, "", true, t + REPOS_MS - 1), Reponse::Refuse);
        t += REPOS_MS;
    }
    assert_eq!(r.demande(n, Cles, "", true, t * 9), Reponse::Refuse);
    // La personne peut toujours l'accorder elle-meme.
    assert!(r.decide(n, Cles, true, t));
    assert!(r.permise(n, Cles));
}

#[test]
fn une_question_disparait_avec_le_programme() {
    let mut r = Registre::neuf();
    let n = r.numero("a");
    r.demande(n, Reseau, "", true, 1000);
    assert!(r.question(1900).is_some());
    r.demande(n, Reseau, "", true, 1900);
    assert!(r.question(2800).is_some());
    assert!(r.question(2900).is_none());
}

#[test]
fn les_reponses_survivent_au_redemarrage() {
    let mut r = Registre::neuf();
    let (a, b) = (r.numero("Mon jeu"), r.numero("b"));
    r.numero("jamais demandee");
    r.decide(a, Reseau, true, 0);
    r.decide(a, Cles, false, 0);
    r.decide(b, Graphique, true, 0);
    let texte = r.exporte();
    assert_eq!(texte, "PERMISSIONS1\n+?-? Mon jeu\n???+ b\n");
    let mut s = Registre::neuf();
    assert_eq!(s.importe(&texte), 2);
    let a = s.numero("Mon jeu");
    assert!(s.permise(a, Reseau) && !s.permise(a, Fichiers));
    assert_eq!(s.decision(a, Cles), Decision::Refusee);
    // Le disque n'annule pas une reponse plus recente.
    s.decide(a, Reseau, false, 1);
    s.importe(&texte);
    assert!(!s.permise(a, Reseau));
}

#[test]
fn un_fichier_abime_n_accorde_rien() {
    for texte in ["", "++++ a\n", "PERMISSIONS2\n++++ a\n", "PERMISSIONS1\n+++++ a\n", "PERMISSIONS1\n+++ a\n",
        "PERMISSIONS1\n++++a\n", "PERMISSIONS1\n+++x a\n", "PERMISSIONS1\n++++ \n"] {
        let mut r = Registre::neuf();
        assert_eq!(r.importe(texte), 0, "{texte:?}");
        let n = r.numero("a");
        assert!(TOUTES.iter().all(|&p| !r.permise(n, p)));
    }
}

#[test]
fn desinstaller_oublie() {
    let mut r = Registre::neuf();
    let n = r.numero("a");
    r.decide(n, Fichiers, true, 0);
    assert!(r.oublie("a") && !r.oublie("a") && !r.oublie("z"));
    assert_eq!(r.numero("a"), n);
    assert_eq!(r.decision(n, Fichiers), Decision::Demander);
    // Par la personne, avec ses donnees : rien ne reste, pas meme son editeur.
    let (cle, autre) = (Editeur::Cle([1; 32]), Editeur::Cle([2; 32]));
    r.reconnait(n, cle, false);
    r.decide(n, Reseau, true, 0);
    r.desinstalle("a");
    r.desinstalle("jamais-vue");
    assert_eq!((r.editeur(n), r.decision(n, Reseau)), (None, Decision::Demander));
    assert!(!r.exporte().contains(" a\n"), "{}", r.exporte());
    assert_eq!(r.reconnait(n, autre, false), Reconnue::Nouvelle);
    assert!(r.releve(0, |_| Presence::Retirable, |_| 0).starts_with("application=1\t2\ta\t"));
}

#[test]
fn faire_taire_une_application() {
    let mut r = Registre::neuf();
    let (a, b) = (r.numero("Minuteur.bo"), r.numero("b.bo"));
    assert!(!r.muette(a) && !r.muette(0) && !r.muette(99) && !r.rend_muette(0, true) && !r.rend_muette(99, true));
    assert!(r.rend_muette(a, true) && !r.rend_muette(a, true));
    assert!(r.muette(a) && !r.muette(b) && TOUTES.iter().all(|&p| r.decision(a, p) == Decision::Demander));
    // Une ligne en `=` : un systeme plus ancien la saute, et garde les autres.
    r.decide(b, Reseau, true, 0);
    let texte = r.exporte();
    assert_eq!(texte, "PERMISSIONS1\n+??? b.bo\n= muette Minuteur.bo\n");
    let mut s = Registre::neuf();
    s.importe(&texte);
    let (a, b) = (s.numero("Minuteur.bo"), s.numero("b.bo"));
    assert!(s.muette(a) && !s.muette(b) && s.permise(b, Reseau));
    assert!(s.releve(0, |_| Presence::Installee, |_| 0).lines().any(|l| l.contains("Minuteur.bo") && l.ends_with("\t1\tdemander\t0")));
    // Ni un autre editeur ni une reinstallation n'heritent du silence.
    s.reconnait(a, Editeur::Cle([1; 32]), false);
    assert!(s.muette(a));
    s.reconnait(a, Editeur::Cle([2; 32]), false);
    assert!(!s.muette(a));
    s.rend_muette(a, true);
    assert!(s.oublie("Minuteur.bo") && !s.muette(a));
}

#[test]
fn le_journal_reste_lisible() {
    let mut r = Registre::neuf();
    let n = r.numero("a");
    r.decide(n, Reseau, false, 0);
    for t in 0..5000 { r.demande(n, Reseau, "1.2.3.4:80", true, t); }
    r.decide(n, Fichiers, true, 6000);
    for t in 0..5000 { r.demande(n, Fichiers, "/home/atelier/x\ty", true, 6000 + t); }
    let t = r.releve(12_000, |_| Presence::Installee, |_| 7);
    assert_eq!(t.lines().filter(|l| l.starts_with("journal=")).count(), 4, "{t}");
    assert!(t.contains("journal=7\treseau\tbloque\t5000\ta\t1.2.3.4:80"), "{t}");
    assert!(t.contains("journal=6\tfichiers\tutilise\t1\ta\t/home/atelier/x?y"), "{t}");
    assert!(t.starts_with("application=1\t1\ta\trefusee\t0\tpermise\t5000\tdemander\t0\tdemander\t0\t7\t-\t0\tdemander\t0\n"), "{t}");
    // Borne, et chaque application absente sans reponse disparait de la liste.
    for i in 0..1000 { r.demande(n, Reseau, &format!("{i}"), true, 9); }
    assert!(r.releve(9, |_| Presence::Absente, |_| 0).lines().count() <= 201);
    // Desinstallee et jamais decidee, elle reste montree tant qu'elle a des donnees.
    let mut r = Registre::neuf();
    r.numero("Vieille.bo");
    assert_eq!(r.releve(0, |_| Presence::Absente, |_| 0), "");
    assert_eq!(r.releve(0, |_| Presence::Absente, |_| 12).lines().next().unwrap().split('\t').nth(11), Some("12"));
}

#[test]
fn une_table_pleine_ne_donne_rien() {
    let mut r = Registre::neuf();
    for i in 0..512 { r.numero(&format!("a{i}")); }
    let n = r.numero("intruse");
    assert!(TOUTES.iter().all(|&p| !r.permise(n, p)));
    assert_eq!(r.numero("autre"), n);
}

/// BOUCHAUD_CLE_RETIREE_V1
#[test]
fn une_cle_retiree_ne_prouve_plus_rien_et_sa_suivante_herite() {
    let e = |n: u8| Editeur::Cle([n; 32]);
    let h = |n: u8| format!("{n:02x}").repeat(32);
    let (l, illisibles) = Retirees::lit(&format!("# note\n\n{} {}\n{} {}\n{}\n", h(1), h(2), h(2), h(3), h(9)));
    assert_eq!((l.nombre(), illisibles), (3, 0));
    assert!(l.retiree(&e(1)) && l.retiree(&e(2)) && l.retiree(&e(9)) && !l.retiree(&e(3)));
    assert!(l.remplacee(&e(1)) && !l.remplacee(&e(9)) && !l.remplacee(&e(3)));
    // La chaine se suit jusqu'a la cle d'aujourd'hui, jamais a rebours ni a une cle retiree.
    assert!(l.succede(&e(1), &e(3)) && l.succede(&e(2), &e(3)));
    assert!(!l.succede(&e(3), &e(1)) && !l.succede(&e(1), &e(2)) && !l.succede(&e(9), &e(3)) && !l.succede(&e(1), &e(4)));
    // Ni une application du systeme, ni une non signee, ne change de main ainsi.
    assert!(!l.succede(&Editeur::Systeme, &e(3)) && !l.succede(&Editeur::Empreinte([1; 32]), &e(3)));
    assert!(!l.retiree(&Editeur::Empreinte([1; 32])));
    // Une boucle ne bloque pas ; aucune de ses cles ne vaut.
    let (b, _) = Retirees::lit(&format!("{} {}\n{} {}\n", h(1), h(2), h(2), h(1)));
    assert!(!b.succede(&e(1), &e(2)) && !b.succede(&e(1), &e(5)));
    // Une fin de ligne illisible retire quand meme la cle, sans heritier, et se signale.
    let (m, illisibles) = Retirees::lit(&format!("{} zz\n{} {}\nzz\n", h(1), h(2), h(2)));
    assert_eq!((m.nombre(), illisibles), (2, 3));
    assert!(m.retiree(&e(1)) && !m.succede(&e(1), &e(2)));
}

/// La cinquieme reponse a sa ligne : les quatre signes restent ceux qu'un
/// systeme plus ancien relit apres un retour arriere.
#[test]
fn le_reseau_local_se_retient_a_part() {
    let mut r = Registre::neuf();
    let (a, b) = (r.numero("Serveur.bo"), r.numero("Curieux.bo"));
    r.decide(a, Permission::Voisinage, true, 1);
    r.decide(b, Permission::Voisinage, false, 1);
    r.decide(b, Permission::Reseau, true, 1);
    let texte = r.exporte();
    assert_eq!(texte, "PERMISSIONS1\n+??? Curieux.bo\n= voisinage+ Serveur.bo\n= voisinage- Curieux.bo\n");
    let mut relu = Registre::neuf();
    relu.importe(&texte);
    let (a, b) = (relu.numero("Serveur.bo"), relu.numero("Curieux.bo"));
    assert!(relu.permise(a, Permission::Voisinage) && !relu.permise(a, Permission::Reseau));
    assert_eq!(relu.decision(b, Permission::Voisinage), Decision::Refusee);
    let mut abime = Registre::neuf();
    abime.importe("PERMISSIONS1\n= voisinage Serveur.bo\n= voisinage++ Serveur.bo\n= voisinagex Serveur.bo\n");
    let a = abime.numero("Serveur.bo");
    assert_eq!(abime.decision(a, Permission::Voisinage), Decision::Demander);
}

#[test]
fn changer_de_cle_garde_reponses_et_donnees() {
    let mut r = Registre::neuf();
    let a = r.numero("Outil.bo");
    r.reconnait(a, Editeur::Cle([1; 32]), false);
    r.decide(a, Permission::Reseau, true, 1);
    r.change_de_cle(a, Editeur::Cle([2; 32]));
    assert_eq!(r.reconnait(a, Editeur::Cle([2; 32]), true), Reconnue::Connue);
    assert!(r.permise(a, Permission::Reseau));
    assert_eq!(r.reconnait(a, Editeur::Cle([1; 32]), true), Reconnue::Etrangere);
}

/// La liste livree : une ligne illisible y laisserait une cle volee en service.
#[test]
fn la_liste_livree_se_lit_entierement() {
    assert_eq!(Retirees::lit(include_str!("../../system/editeurs-retires")).1, 0);
}

/// BOUCHAUD_EDITEUR_PQ_V1 : d'une signature a deux, oui ; de deux a une, jamais.
#[test]
fn une_seconde_signature_ne_se_perd_pas() {
    let (une, deux) = (Editeur::Cle([1; 32]), Editeur::Double([1; 32], [9; 32]));
    assert!(deux.renforce(&une) && !une.renforce(&deux) && !deux.renforce(&deux));
    assert!(!Editeur::Double([2; 32], [9; 32]).renforce(&une), "la cle Ed25519 reste la meme");
    assert!(!Editeur::Double([1; 32], [8; 32]).renforce(&deux), "la seconde ne se change pas non plus");
    assert!(!deux.renforce(&Editeur::Empreinte([1; 32])) && !deux.renforce(&Editeur::Systeme));

    let mut r = Registre::neuf();
    let a = r.numero("Carnet.bo");
    assert_eq!(r.reconnait(a, deux, false), Reconnue::Nouvelle);
    let mut relu = Registre::neuf();
    relu.importe(&r.exporte());
    let a = relu.numero("Carnet.bo");
    assert_eq!(relu.editeur(a), Some(deux), "le disque garde les deux");
    assert_eq!(relu.reconnait(a, une, true), Reconnue::Etrangere);

    let hexa = |n: u8| format!("{n:02x}").repeat(32);
    let (l, _) = Retirees::lit(&format!("{} {}", hexa(1), hexa(3)));
    assert!(l.retiree(&deux) && l.remplacee(&deux));
    assert!(l.succede(&une, &Editeur::Cle([3; 32])) && l.succede(&une, &Editeur::Double([3; 32], [7; 32])));
    assert!(l.succede(&deux, &Editeur::Double([3; 32], [7; 32])) && !l.succede(&deux, &Editeur::Cle([3; 32])));
}

/// BOUCHAUD_QUESTION_SCELLEE_V1 : donner un acces depuis Permissions pose une question.
#[test]
fn proposer_n_accorde_rien() {
    let mut r = Registre::neuf();
    let a = r.numero("Outil.bo");
    r.decide(a, Reseau, false, 0);
    assert!(r.propose(a, Reseau, "Votre choix", 1_000));
    assert!(!r.permise(a, Reseau));
    assert_eq!(r.question(20_000).map(|d| (d.application, d.permission)), Some((a, Reseau)));
    // Sans reponse, elle s'en va et rien n'a change.
    assert!(r.question(40_000).is_none() && !r.permise(a, Reseau));
    // Elle passe devant celle d'une application, et ne se pose qu'une fois.
    let b = r.numero("Autre.bo");
    r.demande(b, Fichiers, "x", true, 50_000);
    assert!(r.propose(a, Reseau, "", 50_000) && r.propose(a, Reseau, "", 50_000));
    assert_eq!(r.question(50_500).map(|d| d.application), Some(a));
    r.decide(a, Reseau, true, 50_600);
    assert_eq!(r.question(50_700).map(|d| d.application), Some(b));
    assert!(r.permise(a, Reseau) && !r.propose(a, Reseau, "", 51_000));
    assert!(!r.propose(0, Reseau, "", 0) && !r.propose(99, Reseau, "", 0));
}
