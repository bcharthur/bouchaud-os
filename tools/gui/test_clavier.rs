//! Harnais de test hote pour le decodage clavier.
//!
//! Meme principe que `test_protocole.rs` : le noyau se compile pour
//! `x86_64-bouchaud_os`, sans `std` ni harnais de test, alors que le decodage
//! d'un scancode est une fonction pure. `src/drivers/input/clavier_decodeur.rs`
//! est inclus tel quel -- le code exerce est exactement celui qui tourne sur la
//! machine.
//!
//! Ce qu'un decodeur clavier casse en silence : une touche perdue passe pour
//! une frappe ratee, un relachement perdu pour une bizarrerie de la page. Rien
//! dans un boot ne le signale.
//!
//! Lance par `tools/gui/test-clavier.sh`.

#[path = "../../src/drivers/input/clavier_decodeur.rs"]
mod decodeur;
#[path = "../../src/drivers/input/repetition.rs"]
mod repetition;
#[path = "../../src/drivers/usb/hid/decodage.rs"]
#[allow(dead_code)]
mod hid;

use decodeur::{EtatClavier, Key, KeyEvent};

/// Deroule une suite de scancodes et rend les transitions produites.
fn joue(codes: &[u8]) -> Vec<KeyEvent> {
    let mut etat = EtatClavier::neuf();
    codes.iter().filter_map(|&sc| etat.decode(sc)).collect()
}

/// Scancode AZERTY des lettres utilisees ici (jeu 1).
const SC_A: u8 = 0x10; // 'a' en AZERTY (position Q d'un QWERTY)
const SC_B: u8 = 0x30;
const SC_C: u8 = 0x2e;
const RELACHE: u8 = 0x80;

const SC_SHIFT_G: u8 = 0x2a;
const SC_CTRL: u8 = 0x1d;

#[test]
fn taper_abc_produit_trois_appuis_et_trois_relachements() {
    // C'est le scenario exact du critere d'acceptation : trois lettres tapees,
    // trois appuis et trois relachements, dans l'ordre, et rien d'autre.
    let evenements = joue(&[
        SC_A, SC_A | RELACHE,
        SC_B, SC_B | RELACHE,
        SC_C, SC_C | RELACHE,
    ]);

    assert_eq!(evenements.len(), 6, "trois frappes = six transitions");

    let appuis: Vec<_> = evenements.iter().filter(|e| e.appui).collect();
    let relachements: Vec<_> = evenements.iter().filter(|e| !e.appui).collect();
    assert_eq!(appuis.len(), 3, "trois appuis");
    assert_eq!(relachements.len(), 3, "trois relachements");

    // L'alternance compte autant que le compte : six appuis suivis de six
    // relachements passeraient les deux assertions precedentes.
    for (rang, evenement) in evenements.iter().enumerate() {
        assert_eq!(evenement.appui, rang % 2 == 0, "transition {}", rang);
    }

    assert_eq!(appuis[0].logique, Key::Char(b'a'));
    assert_eq!(appuis[1].logique, Key::Char(b'b'));
    assert_eq!(appuis[2].logique, Key::Char(b'c'));

    // Aucune repetition : chaque appui a ete precede d'un relachement.
    assert!(evenements.iter().all(|e| !e.repeat), "aucune repetition attendue");
}

#[test]
fn un_relachement_porte_la_meme_touche_que_son_appui() {
    // Le client se sert de la touche pour apparier `keydown` et `keyup` : si
    // le relachement portait une autre touche, une page qui suit l'etat du
    // clavier resterait persuadee que la premiere est toujours enfoncee.
    let evenements = joue(&[SC_A, SC_A | RELACHE]);
    assert_eq!(evenements.len(), 2);
    assert_eq!(evenements[0].logique, evenements[1].logique);
    assert_eq!(evenements[0].scancode, evenements[1].scancode);
    assert!(evenements[0].appui && !evenements[1].appui);
}

#[test]
fn une_touche_maintenue_se_declare_repetition() {
    // Le controleur renvoie le meme code d'appui sans relachement. Sans cette
    // distinction, une touche laissee enfoncee serait indiscernable d'une
    // rafale de frappes distinctes.
    let evenements = joue(&[SC_A, SC_A, SC_A, SC_A | RELACHE]);
    assert_eq!(evenements.len(), 4);
    assert!(!evenements[0].repeat, "la premiere frappe n'est pas une repetition");
    assert!(evenements[1].repeat);
    assert!(evenements[2].repeat);
    assert!(!evenements[3].repeat, "un relachement n'est jamais une repetition");
}

#[test]
fn un_modificateur_ne_produit_aucune_touche_mais_change_les_suivantes() {
    let mut etat = EtatClavier::neuf();

    // Shift seul : aucun evenement, mais l'etat bascule.
    assert!(etat.decode(SC_SHIFT_G).is_none(), "Shift ne produit pas de touche");
    assert!(etat.modificateurs().shift);

    let majuscule = etat.decode(SC_A).expect("la lettre sort");
    assert_eq!(majuscule.logique, Key::Char(b'A'));
    assert!(majuscule.modificateurs.shift, "le masque accompagne la touche");
    let _ = etat.decode(SC_A | RELACHE);

    // Et le relachement de Shift est pris : sans lui, tout resterait en
    // majuscules pour toujours.
    assert!(etat.decode(SC_SHIFT_G | RELACHE).is_none());
    assert!(!etat.modificateurs().shift);

    let minuscule = etat.decode(SC_A).expect("la lettre sort");
    assert_eq!(minuscule.logique, Key::Char(b'a'));
    assert!(!minuscule.modificateurs.shift);
}

#[test]
fn ctrl_accompagne_la_touche_sans_la_remplacer() {
    // Ctrl+A doit rester la touche 'a' AVEC le modificateur : une page teste
    // `event.ctrlKey && event.key == "a"`, pas un code special.
    let mut etat = EtatClavier::neuf();
    assert!(etat.decode(SC_CTRL).is_none());
    let evenement = etat.decode(SC_A).expect("la lettre sort");
    assert_eq!(evenement.logique, Key::Char(b'a'));
    assert!(evenement.modificateurs.ctrl);
    assert!(!evenement.modificateurs.shift);

    assert!(etat.decode(SC_CTRL | RELACHE).is_none());
    assert!(!etat.modificateurs().ctrl);
}

#[test]
fn les_touches_etendues_sortent_des_deux_cotes() {
    // Prefixe 0xE0 puis code : les fleches. Elles avaient des appuis mais
    // aucun relachement dans l'ancien decodeur.
    const HAUT: u8 = 0x48;
    let evenements = joue(&[0xe0, HAUT, 0xe0, HAUT | RELACHE]);
    assert_eq!(evenements.len(), 2);
    assert_eq!(evenements[0].logique, Key::Up);
    assert!(evenements[0].appui && evenements[0].etendue);
    assert_eq!(evenements[1].logique, Key::Up);
    assert!(!evenements[1].appui && evenements[1].etendue);
}

#[test]
fn altgr_ne_se_confond_pas_avec_alt_gauche() {
    // Meme scancode 0x38 : seul le prefixe 0xE0 les distingue. Les confondre
    // ferait produire des accolades a chaque Alt gauche.
    let mut etat = EtatClavier::neuf();
    assert!(etat.decode(0x38).is_none());
    assert!(etat.modificateurs().alt, "0x38 nu = Alt gauche");
    assert!(!etat.modificateurs().altgr);
    assert!(etat.decode(0x38 | RELACHE).is_none());

    assert!(etat.decode(0xe0).is_none());
    assert!(etat.decode(0x38).is_none());
    assert!(etat.modificateurs().altgr, "0xE0 0x38 = AltGr");
    assert!(!etat.modificateurs().alt);
}

#[test]
fn la_touche_logique_seule_ignore_les_relachements() {
    // `decode_touche` sert le shell et l'invite de connexion : eux veulent un
    // caractere, pas une transition. Une lettre tapee doit y compter une fois.
    let mut etat = EtatClavier::neuf();
    let mut vues = Vec::new();
    for sc in [SC_A, SC_A | RELACHE, SC_B, SC_B | RELACHE] {
        if let Some(k) = etat.decode_touche(sc) {
            vues.push(k);
        }
    }
    assert_eq!(vues, vec![Key::Char(b'a'), Key::Char(b'b')]);
}

// ---------------------------------------------------------------------------
// Le pave de navigation et les touches de fonction
//
// Ce que ces tests gardent : des touches qui ETAIENT PERDUES. Le decodeur ne
// reconnaissait, parmi les sequences etendues, que les quatre fleches ; il
// rendait `None` pour tout le reste. Origine, Fin, Page precedente et Page
// suivante n'atteignaient donc jamais un client -- sans consequence visible sur
// le bureau, mais un navigateur ou l'on ne peut pas faire defiler une page sans
// molette n'est pas un navigateur.
//
// Une touche perdue ne fait echouer aucun test de boot : elle ne produit rien,
// et rien n'est exactement ce qu'on attend d'un octet inconnu.
// ---------------------------------------------------------------------------

const SC_ORIGINE: u8 = 0x47;
const SC_FIN: u8 = 0x4f;
const SC_PAGE_HAUT: u8 = 0x49;
const SC_PAGE_BAS: u8 = 0x51;
const SC_INSER: u8 = 0x52;
const SC_SUPPR: u8 = 0x53;

#[test]
fn le_pave_de_navigation_produit_ses_touches() {
    let attendus = [
        (SC_ORIGINE, Key::Home),
        (SC_FIN, Key::End),
        (SC_PAGE_HAUT, Key::PageUp),
        (SC_PAGE_BAS, Key::PageDown),
        (SC_INSER, Key::Insert),
        (SC_SUPPR, Key::Delete),
    ];

    for (scancode, touche) in attendus {
        let evenements = joue(&[0xe0, scancode, 0xe0, scancode | RELACHE]);
        assert_eq!(
            evenements.len(),
            2,
            "0xE0 {:#04x} doit produire un appui et un relachement",
            scancode
        );
        assert_eq!(evenements[0].logique, touche);
        assert!(evenements[0].appui && evenements[0].etendue);
        assert_eq!(evenements[1].logique, touche);
        assert!(!evenements[1].appui);
    }
}

#[test]
fn suppr_n_est_pas_retour_arriere() {
    // Le defaut precis, et le plus vicieux des trois : `0xE0 0x53` etait traduit
    // en `Key::Backspace`. La touche existait, arrivait, et faisait l'inverse de
    // ce qu'elle annonce -- elle effacait le caractere de GAUCHE. Rien ne
    // distinguait cela d'un utilisateur qui se trompe de touche.
    let evenements = joue(&[0xe0, SC_SUPPR]);
    assert_eq!(evenements.len(), 1);
    assert_eq!(evenements[0].logique, Key::Delete);
    assert_ne!(evenements[0].logique, Key::Backspace);

    // La reciproque : Retour arriere, lui, reste Retour arriere.
    let arriere = joue(&[0x0e]);
    assert_eq!(arriere.len(), 1);
    assert_eq!(arriere[0].logique, Key::Backspace);
}

#[test]
fn le_pave_numerique_ne_se_prend_pas_pour_le_pave_de_navigation() {
    // Les MEMES scancodes, sans le prefixe 0xE0 : Verr.Num etant allume au
    // demarrage, ce sont des chiffres, jamais de la navigation.
    let attendus = [(SC_ORIGINE, '7'), (SC_FIN, '1'), (SC_PAGE_HAUT, '9'),
        (SC_PAGE_BAS, '3'), (SC_INSER, '0'), (SC_SUPPR, '.')];
    for (scancode, c) in attendus {
        let evenements = joue(&[scancode]);
        assert_eq!(evenements.len(), 1, "{:#04x}", scancode);
        assert_eq!(evenements[0].logique, Key::Char(c as u8));
        assert_eq!(evenements[0].unicode, c as u32);
    }
}

#[test]
fn verr_num_eteint_rend_la_navigation_du_pave() {
    let evenements = joue(&[0x45, 0xc5, SC_ORIGINE, SC_ORIGINE | RELACHE, 0x45, 0xc5, SC_ORIGINE]);
    assert_eq!(evenements[0].logique, Key::Home);
    assert_eq!(evenements[2].logique, Key::Char(b'7'), "rallume");
}

#[test]
fn les_operateurs_du_pave_sortent_quel_que_soit_verr_num() {
    for codes in [&[0x37u8][..], &[0x4a], &[0x4e], &[0xe0, 0x35]] {
        assert_eq!(joue(codes).len(), 1, "{:x?}", codes);
        let mut sans = vec![0x45, 0xc5];
        sans.extend_from_slice(codes);
        assert_eq!(joue(&sans).len(), 1, "{:x?} sans Verr.Num", codes);
    }
}

/// Les caracteres produits a l'appui par une suite de scancodes.
fn texte(codes: &[u8]) -> String {
    joue(codes).iter().filter(|e| e.appui).filter_map(|e| char::from_u32(e.unicode)).collect()
}

#[test]
fn la_rangee_des_chiffres_azerty() {
    let rangee: Vec<u8> = (0x02..=0x0b).flat_map(|sc| [sc, sc | RELACHE]).collect();
    assert_eq!(texte(&rangee), "&é\"'(-è_çà");
    for maj in [SC_SHIFT_G, 0x36] {
        let mut codes = vec![maj];
        codes.extend_from_slice(&rangee);
        assert_eq!(texte(&codes), "1234567890", "Maj {:#04x}", maj);
    }
}

#[test]
fn verr_maj_majuscules_et_chiffres_et_maj_les_inverse() {
    assert_eq!(texte(&[0x3a, 0xba, SC_A, 0x02]), "A1");
    assert_eq!(texte(&[0x3a, 0xba, SC_SHIFT_G, SC_A, 0x02]), "a&");
    assert_eq!(texte(&[0x3a, 0xba, 0x3a, 0xba, SC_A]), "a", "second appui : eteint");
    // La ponctuation n'est pas concernee.
    assert_eq!(texte(&[0x3a, 0xba, 0x32]), ",");
}

#[test]
fn la_touche_morte_compose_avec_la_lettre_suivante() {
    assert_eq!(texte(&[0x1a, 0x9a, 0x12]), "ê");
    assert_eq!(texte(&[SC_SHIFT_G, 0x1a, 0x9a, SC_SHIFT_G | RELACHE, 0x12]), "ë");
    assert_eq!(texte(&[0x1a, 0x9a, 0x39]), "^", "espace : l'accent seul");
    assert_eq!(texte(&[0x1a, 0x9a, SC_B]), "b", "lettre sans accent");
    assert_eq!(texte(&[0x1a, 0x9a, 0x12, 0x92, 0x12]), "êe", "un seul usage");
}

#[test]
fn les_accents_gardent_un_repli_ascii_pour_le_noyau() {
    let e = joue(&[0x03]);
    assert_eq!(e[0].logique, Key::Char(b'e'));
    assert_eq!(e[0].unicode, 'é' as u32);
}

// --- La repetition d'une touche maintenue (claviers USB et Bluetooth) --------

#[test]
fn une_touche_maintenue_se_repete_apres_le_delai_puis_cesse_au_relachement() {
    let mut r = repetition::Repetition::neuve();
    r.note(0x0e, false, true, false, 1_000);
    assert_eq!(r.tic(1_000 + repetition::DELAI_NS - 1), None, "trop tot");
    let t = 1_000 + repetition::DELAI_NS;
    assert_eq!(r.tic(t), Some((0x0e, false, false)));
    assert_eq!(r.tic(t + 1), None);
    assert_eq!(r.tic(t + repetition::PERIODE_NS), Some((0x0e, false, false)));
    r.note(0x0e, false, false, false, t + repetition::PERIODE_NS);
    assert_eq!(r.tic(t + 10 * repetition::PERIODE_NS), None, "relachee");
}

#[test]
fn un_retard_ne_produit_pas_de_rafale() {
    let mut r = repetition::Repetition::neuve();
    r.note(0x0e, false, true, false, 0);
    let tard = 100 * repetition::DELAI_NS;
    assert!(r.tic(tard).is_some());
    assert_eq!(r.tic(tard), None);
}

#[test]
fn la_derniere_touche_enfoncee_se_repete_et_les_modificateurs_jamais() {
    let mut r = repetition::Repetition::neuve();
    r.note(SC_SHIFT_G, false, true, false, 0);
    assert_eq!(r.tic(10 * repetition::DELAI_NS), None);
    r.note(SC_A, false, true, false, 0);
    r.note(SC_B, false, true, false, 0);
    r.note(SC_A, false, false, false, 0);
    assert_eq!(r.tic(repetition::DELAI_NS), Some((SC_B, false, false)));
}

#[test]
fn une_repetition_garde_l_origine_de_l_appui() {
    // Un service tient Entree avant qu'une question du noyau ne se pose : chacune de ses
    // repetitions doit encore passer pour la sienne, jamais pour la main de la personne.
    let mut r = repetition::Repetition::neuve();
    r.note(0x1c, false, true, true, 0);
    for i in 0..5 { assert_eq!(r.tic(repetition::DELAI_NS + i * repetition::PERIODE_NS), Some((0x1c, false, true))); }
    r.note(SC_A, false, true, false, 0);
    assert_eq!(r.tic(repetition::DELAI_NS), Some((SC_A, false, false)), "la touche de la personne est la sienne");
    r.note(SC_A, false, true, true, 0);
    assert_eq!(r.tic(repetition::DELAI_NS), Some((SC_A, false, true)), "un service qui la redit la rend douteuse");
}

#[test]
fn les_touches_de_fonction_portent_leur_numero() {
    // F1..F10 se suivent, puis F11 et F12 ont ete ajoutees a la fin du jeu 1.
    // C'est de l'histoire du materiel : un test vaut mieux qu'un souvenir.
    let cas = [(0x3b, 1u8), (0x3c, 2), (0x44, 10), (0x57, 11), (0x58, 12)];
    for (scancode, numero) in cas {
        let evenements = joue(&[scancode, scancode | RELACHE]);
        assert_eq!(evenements.len(), 2, "F{} doit sortir des deux cotes", numero);
        assert_eq!(evenements[0].logique, Key::Fonction(numero));
        // Le numero voyage aussi dans `unicode` : c'est ce que le protocole GUI
        // transporte, faute d'un code de touche par touche de fonction.
        assert_eq!(evenements[0].unicode, numero as u32);
        assert_eq!(evenements[1].logique, Key::Fonction(numero));
    }
}

#[test]
fn f5_n_est_pas_un_caractere() {
    // Le raccourci de rechargement du navigateur. S'il arrivait comme un
    // caractere, il s'inserirait dans la barre d'adresse au lieu de recharger.
    let evenements = joue(&[0x3f]);
    assert_eq!(evenements.len(), 1);
    assert_eq!(evenements[0].logique, Key::Fonction(5));
    assert!(!matches!(evenements[0].logique, Key::Char(_)));
}

#[test]
fn entree_du_pave_numerique_vaut_entree() {
    // `0xE0 0x1C`. Sans elle, valider une URL depuis le pave numerique ne
    // faisait rien du tout.
    let evenements = joue(&[0xe0, 0x1c]);
    assert_eq!(evenements.len(), 1);
    assert_eq!(evenements[0].logique, Key::Enter);
}

#[test]
fn une_sequence_etendue_inconnue_reste_sans_effet() {
    // La reciproque des tests ci-dessus : elargir la table ne doit pas revenir
    // a tout accepter. Les touches multimedia (0xE0 0x22 « lecture/pause », par
    // exemple) n'ont aucune signification pour ce systeme, et en inventer une
    // produirait des frappes que personne n'a faites.
    assert!(joue(&[0xe0, 0x22]).is_empty());
    assert!(joue(&[0xe0, 0x6d]).is_empty());
}

/// Tape une touche USB par son usage HID, comme le ferait un vrai clavier :
/// rapport -> code -> touche logique. Rend (appui, relachement).
fn tape_usb(modificateurs: u8, usage: u8) -> (Option<KeyEvent>, Option<KeyEvent>) {
    let mut clavier = hid::EtatClavier::default();
    let mut etat = EtatClavier::neuf();
    let mut pousse = |mods: u8, u: u8| {
        let mut sortie = [hid::Evenement { code: 0, etendu: false, appui: false }; hid::EVENEMENTS_MAX];
        let n = hid::evenements_clavier(&mut clavier, 0, &[mods, 0, u, 0, 0, 0, 0, 0], &mut sortie).unwrap();
        let mut dernier = None;
        for e in &sortie[..n] {
            if e.etendu { etat.decode(0xe0); }
            dernier = etat.decode(e.code | if e.appui { 0 } else { 0x80 }).or(dernier);
        }
        dernier
    };
    pousse(modificateurs, 0);
    let appui = pousse(modificateurs, usage);
    (appui, pousse(modificateurs, 0))
}

#[test]
fn chaque_touche_d_un_clavier_francais_105_touches_repond() {
    // Tout ce qu'un clavier de bureau porte : 0x04 a 0x65, moins 0x66 et la
    // suite, qui n'existent pas sur un 105 touches. Seules les quatre touches
    // qui ne font que changer un etat sont muettes.
    const ETAT_SEUL: [u8; 3] = [0x39, 0x53, 0x2f]; // Verr.Maj, Verr.Num, ^ morte
    for usage in 0x04..=0x65u8 {
        if usage == 0x32 { continue; } // variante ISO de 0x31, meme touche
        let (appui, relachement) = tape_usb(0, usage);
        if ETAT_SEUL.contains(&usage) {
            assert!(appui.is_none(), "{usage:#04x}");
            continue;
        }
        let appui = appui.unwrap_or_else(|| panic!("la touche {usage:#04x} est muette"));
        let relachement = relachement.unwrap_or_else(|| panic!("{usage:#04x} ne se relache pas"));
        assert!(appui.appui && !relachement.appui);
        assert_eq!((appui.logique, appui.unicode), (relachement.logique, relachement.unicode), "{usage:#04x}");
    }
}

#[test]
fn les_trois_couches_azerty_sont_celles_gravees_sur_les_touches() {
    // Rangee par rangee, de gauche a droite, en usages HID. « · » : rien.
    let rangees: [(&[u8], &str, &str, &str); 4] = [
        (&[0x35, 0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e],
         "²&é\"'(-è_çà)=", "·1234567890°+", "··~#{[|`\\^@]}"),
        (&[0x14, 0x1a, 0x08, 0x15, 0x17, 0x1c, 0x18, 0x0c, 0x12, 0x13, 0x30],
         "azertyuiop$", "AZERTYUIOP£", "··€·······¤"),
        (&[0x04, 0x16, 0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x0e, 0x0f, 0x33, 0x34, 0x31],
         "qsdfghjklmù*", "QSDFGHJKLM%µ", ""),
        (&[0x64, 0x1d, 0x1b, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38],
         "<wxcvbn,;:!", ">WXCVBN?./§", ""),
    ];
    for (usages, simple, maj, altgr) in rangees {
        for (mods, couche) in [(0u8, simple), (2, maj), (0x20, maj), (0x40, altgr)] {
            for (usage, attendu) in usages.iter().zip(couche.chars()) {
                let lu = tape_usb(mods, *usage).0.and_then(|e| char::from_u32(e.unicode));
                assert_eq!(lu, (attendu != '·').then_some(attendu), "usage {usage:#04x} modificateurs {mods:#04x}");
            }
        }
    }
}

#[test]
fn les_fleches_gardent_leurs_modificateurs() {
    for (usage, touche) in [(0x50u8, Key::Left), (0x4f, Key::Right), (0x52, Key::Up), (0x51, Key::Down),
        (0x4a, Key::Home), (0x4d, Key::End)] {
        for mods in [0u8, 1, 2, 3, 4, 0x40] {
            let e = tape_usb(mods, usage).0.unwrap();
            assert_eq!(e.logique, touche);
            assert_eq!((e.modificateurs.ctrl, e.modificateurs.shift), (mods & 1 != 0, mods & 2 != 0));
        }
    }
}

#[test]
fn un_relachement_survit_au_changement_de_couche() {
    // « k » enfoncee, AltGr enfoncee, « k » relachee : la couche AltGr n'a
    // rien sur « k », et le relachement disparaissait.
    let e = joue(&[0x25, 0xe0, 0x38, 0x25 | RELACHE]);
    assert_eq!(e.len(), 2);
    assert_eq!((e[1].logique, e[1].appui), (Key::Char(b'k'), false));
    // Maj relachee avant la lettre : meme lettre des deux cotes.
    let e = joue(&[SC_SHIFT_G, SC_A, SC_SHIFT_G | RELACHE, SC_A | RELACHE]);
    assert_eq!(e[1].logique, Key::Char(b'A'));
}

#[test]
fn altgr_tenu_ne_mange_ni_espace_ni_entree() {
    assert_eq!(texte(&[0xe0, 0x38, 0x05, 0x39]), "{ ");
    assert_eq!(joue(&[0xe0, 0x38, 0x1c])[0].logique, Key::Enter);
}

#[test]
fn deux_touches_mortes_donnent_l_accent_et_une_fleche_l_oublie() {
    assert_eq!(texte(&[0x1a, 0x1a | RELACHE, 0x1a, 0x1a | RELACHE, 0x12]), "^e");
    assert_eq!(texte(&[0x1a, 0x1a | RELACHE, 0xe0, 0x4b, 0x12]), "\0e");
}

#[test]
fn pause_en_ps2_ne_touche_pas_a_verr_num() {
    let mut etat = EtatClavier::neuf();
    for sc in [0xe1, 0x1d, 0x45, 0xe1, 0x9d, 0xc5] {
        assert!(etat.decode(sc).is_none());
    }
    assert_eq!(etat.verrous(), (false, true));
    assert!(!etat.modificateurs().ctrl);
}
