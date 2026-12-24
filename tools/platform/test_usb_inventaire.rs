//! BOUCHAUD_USB_INVENTAIRE_V1 : genre, noms, file des changements, releve.
extern crate alloc;
#[path = "../../src/drivers/usb/inventaire.rs"]
mod inventaire;
use inventaire::*;

fn interface(classe: u8, sous: u8, protocole: u8) -> Vec<u8> { vec![9, 4, 0, 0, 1, classe, sous, protocole, 0] }
fn config(i: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![9, 2, 0, 0, i.len() as u8, 1, 0, 0x80, 50];
    i.iter().for_each(|x| v.extend(x));
    v
}

#[test]
fn l_annonce_s_accorde() {
    assert_eq!(annonce(Genre::Souris, true), "Souris branchée");
    assert_eq!(annonce(Genre::Clavier, false), "Clavier débranché");
    assert_eq!(annonce(Genre::ClavierSouris, true), "Clavier et souris branchés");
}

#[test]
fn genres() {
    let g = |i: &[Vec<u8>]| genre(0, &config(i));
    assert_eq!(g(&[interface(3, 1, 1)]), Genre::Clavier);
    assert_eq!(g(&[interface(3, 1, 2)]), Genre::Souris);
    assert_eq!(g(&[interface(3, 1, 1), interface(3, 1, 2)]), Genre::ClavierSouris);
    // Un clavier avec touches multimedia reste un clavier.
    assert_eq!(g(&[interface(3, 1, 1), interface(3, 0, 0)]), Genre::Clavier);
    assert_eq!(g(&[interface(3, 0, 0)]), Genre::Manette);
    assert_eq!(g(&[interface(8, 6, 0x50)]), Genre::Stockage);
    // Un casque a boutons est un casque.
    assert_eq!(g(&[interface(1, 1, 0), interface(3, 0, 0)]), Genre::Audio);
    assert_eq!(g(&[interface(0x0E, 1, 0)]), Genre::Camera);
    assert_eq!(genre(9, &[]), Genre::Concentrateur);
    assert_eq!(genre(0xE0, &[]), Genre::Radio);
    assert_eq!(g(&[interface(0xFF, 0, 0)]), Genre::Autre);
    // Descripteurs tronques ou de longueur nulle : pas de boucle, pas de panique.
    for coupe in 0..config(&[interface(8, 6, 0x50)]).len() { let _ = genre(0, &config(&[interface(8, 6, 0x50)])[..coupe]); }
    assert_eq!(genre(0, &[0, 4, 0, 0]), Genre::Autre);
}

#[test]
fn noms() {
    let mut d = vec![0u8, 3];
    d.extend(" Cruzer\tBlade\n2 \0reste".encode_utf16().flat_map(|u| u.to_le_bytes()));
    d[0] = d.len() as u8;
    assert_eq!(Nom::du_descripteur(&d).texte(), "Cruzer Blade 2");
    assert!(Nom::du_descripteur(&[4, 2, 65, 0]).vide(), "pas un descripteur de chaine");
    assert!(Nom::du_descripteur(&[200, 3]).vide(), "longueur mensongere");
    let long = Nom::depuis("\u{e9}".repeat(100).chars());
    assert_eq!(long.texte().chars().count(), NOM_MAX / 2, "coupe entre deux caracteres");
    assert_eq!(nom_affiche("SanDisk", "SanDisk Ultra", Genre::Stockage), "SanDisk Ultra");
    assert_eq!(nom_affiche("SanDisk", "Ultra", Genre::Stockage), "SanDisk Ultra");
    assert_eq!(nom_affiche("", "", Genre::Souris), "Souris");
    assert_eq!(nom_affiche("Logitech", "", Genre::Souris), "Souris Logitech");
    assert_eq!(nom_affiche("\u{e9}\u{e9}", "a\u{e9}", Genre::Souris), "\u{e9}\u{e9} a\u{e9}");
}

#[test]
fn file_bornee_et_releve() {
    let c = |i: usize, genre| Changement { branche: true, genre, nom: i.to_string(), support: 0 };
    let mut f = File::neuve();
    f.note(c(99, Genre::Concentrateur));
    for i in 0..CHANGEMENTS_MAX + 3 { f.note(c(i, Genre::Souris)); }
    let v = f.prends();
    assert_eq!((v.len(), v[0].nom.as_str()), (CHANGEMENTS_MAX, "3"));
    assert!(f.prends().is_empty());

    let a = Appareil { controleur: 0, port: 5, profondeur: 0, vendeur: 0x0781, produit: 0x5591, genre: Genre::Stockage,
        vitesse: "super", nom: "SanDisk Ultra".into(), support: 1, octets: 15_376_000_000, amovible: true };
    let t = releve(&[Port { controleur: 0, numero: 5, usb3: true, occupe: true }], &[a]);
    assert_eq!(t, "port=0\t5\t3\t1\nappareil=0\t5\t0\t0781:5591\tstockage\tUSB 3 (5 Gbit/s)\t1\t15376000000\t1\tSanDisk Ultra\n");
}
