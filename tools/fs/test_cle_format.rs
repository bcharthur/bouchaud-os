//! Cle USB : reconnaitre, formater, puis y ecrire comme on le fait en vrai
//! (BOUCHAUD_CLE_FORMAT_V1, BOUCHAUD_CLE_FICHIERS_V1).
//!
//! Chaque scenario finit devant `fsck.fat -n`, une implementation qui ne partage
//! rien avec la notre : le relire avec notre code ne prouverait que notre
//! coherence avec nous-memes. `fsck.fat` absent, le test ECHOUE.
extern crate alloc;
#[path = "../../src/fs/cle_format.rs"]
mod cle_format;
#[path = "../../src/fs/fat32.rs"]
mod fat32;
#[path = "../../src/fs/gpt.rs"]
mod gpt;
use cle_format::{porte_la_partition, examine, formate, Contenu};
use fat32::fichiers::Fichiers;
use gpt::Support;
use std::process::Command;

struct Cle { octets: Vec<u8>, ecritures: usize, arrachee_apres: Option<usize> }
impl Cle {
    fn neuve(mio: usize) -> Self { Cle { octets: vec![0xA5; mio << 20], ecritures: 0, arrachee_apres: None } }
}
impl Support for Cle {
    fn taille_bloc(&self) -> usize { 512 }
    fn blocs(&self) -> u64 { (self.octets.len() / 512) as u64 }
    fn lit(&mut self, lba: u64, s: &mut [u8]) -> bool {
        let d = lba as usize * 512;
        if d + s.len() > self.octets.len() { return false; }
        s.copy_from_slice(&self.octets[d..d + s.len()]);
        true
    }
    fn ecrit(&mut self, lba: u64, s: &[u8]) -> bool {
        let d = lba as usize * 512;
        if s.len() % 512 != 0 || d + s.len() > self.octets.len() { return false; }
        if self.arrachee_apres.is_some_and(|n| self.ecritures >= n) { return false; }
        self.ecritures += 1;
        self.octets[d..d + s.len()].copy_from_slice(s);
        true
    }
    fn vidange(&mut self) -> bool { true }
}

fn image(c: &Cle, debut: u64, blocs: u64, nom: &str) -> String {
    let chemin = std::env::temp_dir().join(format!("bo-cle-{}-{nom}.img", std::process::id()));
    std::fs::write(&chemin, &c.octets[debut as usize * 512..(debut + blocs) as usize * 512]).unwrap();
    chemin.to_str().unwrap().into()
}
fn fsck(c: &Cle, debut: u64, blocs: u64, nom: &str) -> (bool, String) {
    let i = image(c, debut, blocs, nom);
    let r = Command::new("fsck.fat").args(["-n", "-v", &i]).output().expect("fsck.fat est exige (dosfstools)");
    let _ = std::fs::remove_file(&i);
    (r.status.success(), String::from_utf8_lossy(&r.stdout).into_owned())
}
fn exige_sain(c: &Cle, d: u64, b: u64, nom: &str) {
    let (ok, texte) = fsck(c, d, b, nom);
    assert!(ok, "{nom} : fsck.fat refuse le volume\n{texte}");
}
fn pose(f: &mut Fichiers<Cle>, dossier: u32, nom: &str, contenu: &[u8]) -> Result<(), fat32::Erreur> {
    f.pose_fichier(dossier, nom, contenu.len() as u64, &mut |o, t| {
        t.copy_from_slice(&contenu[o as usize..o as usize + t.len()]);
        true
    }, &mut |_| true)
}
fn relit(f: &mut Fichiers<Cle>, chemin: &str, debut: u64) -> Vec<u8> {
    let e = f.element(chemin).unwrap().unwrap();
    let _ = debut;
    let lieux = f.etendues(&e).unwrap();
    let mut v = Vec::new();
    for (lba, n) in lieux { v.extend(f.brut(lba, n).unwrap()); }
    v.truncate(e.octets as usize);
    v
}
fn motif(n: usize, graine: u8) -> Vec<u8> { (0..n).map(|i| (i as u32).wrapping_mul(2654435761).rotate_left(7) as u8 ^ graine).collect() }

#[test]
fn formate_puis_fsck() {
    for mio in [40usize, 96, 600] {
        let mut c = Cle::neuve(mio);
        let (d, b) = formate(&mut c, "Mes photos", 0x1234_5678).unwrap();
        assert_eq!(d, 2048);
        assert_eq!(examine(&mut c), Contenu::Fat32 { debut: d, blocs: b });
        exige_sain(&c, d, b, &format!("neuf{mio}"));
        assert_eq!(Fichiers::ouvre(&mut c, d, b).unwrap().etiquette().unwrap(), "MES PHOTOS");
    }
    assert!(formate(&mut Cle::neuve(8), "X", 1).is_err(), "trop petite : refusee, pas FAT16");
}

#[test]
fn vie_dune_cle() {
    let mut c = Cle::neuve(64);
    let (d, b) = formate(&mut c, "CLE", 7).unwrap();
    let gros = motif(3_000_001, 1);
    let long = "Une tres longue facture d\u{e9}cembre 2026 \u{2014} version d\u{e9}finitive, ".repeat(4) + "fin.pdf";
    assert!(long.encode_utf16().count() > 200);
    {
        let mut f = Fichiers::ouvre(&mut c, d, b).unwrap();
        let r = f.racine();
        let depart = f.libres().unwrap();
        f.commence().unwrap();
        pose(&mut f, r, "gros.bin", &gros).unwrap();
        pose(&mut f, r, "vide.txt", b"").unwrap();
        pose(&mut f, r, &long, b"facture").unwrap();
        pose(&mut f, r, "a:b*c?.txt", b"nom nettoye").unwrap();
        let photos = f.pose_dossier(r, "Photos d'\u{e9}t\u{e9}").unwrap();
        assert_eq!(f.pose_dossier(r, "photos d'\u{e9}T\u{e9}").unwrap(), photos, "la casse ne cree pas un double");
        // Assez de fichiers pour etendre le repertoire et epuiser ~1 a ~9.
        for i in 0..300 { pose(&mut f, photos, &format!("image de vacances {i:03}.jpg"), &motif(700 + i, i as u8)).unwrap(); }
        assert_eq!(relit(&mut f, "gros.bin", d), gros);
        assert_eq!(relit(&mut f, &long, d), b"facture");
        assert_eq!(relit(&mut f, "a_b_c_.txt", d), b"nom nettoye");
        assert_eq!(relit(&mut f, "Photos d'\u{e9}t\u{e9}/image de vacances 299.jpg", d), motif(999, 299u16 as u8));
        // Remplacer : meme nom, autre taille, amas rendus.
        pose(&mut f, r, "GROS.BIN", b"petit").unwrap();
        assert_eq!(relit(&mut f, "gros.bin", d), b"petit");
        f.renomme(r, "vide.txt", "Vide.TXT").unwrap();
        f.renomme(r, "gros.bin", "resume.txt").unwrap();
        assert!(f.renomme(r, "resume.txt", "Vide.txt").is_err(), "un nom pris n'est pas ecrase");
        assert!(pose(&mut f, r, "Photos d'\u{e9}t\u{e9}", b"x").is_err(), "un fichier ne remplace pas un dossier");
        f.acheve().unwrap();
        assert_eq!(f.supprime(r, "Photos d'\u{e9}t\u{e9}").unwrap(), 301);
        for n in ["resume.txt", "Vide.TXT", &long, "a_b_c_.txt"] { f.supprime(r, n).unwrap(); }
        f.acheve().unwrap();
        assert!(f.liste(r).unwrap().is_empty());
        // Tout est rendu, sauf l'amas dont la racine a pu grandir.
        assert!(depart - f.libres().unwrap() <= 3, "amas perdus");
    }
    exige_sain(&c, d, b, "vie");
}

#[test]
fn plein_ou_abandonne_ne_change_rien() {
    let mut c = Cle::neuve(40);
    let (d, b) = formate(&mut c, "CLE", 7).unwrap();
    let mut f = Fichiers::ouvre(&mut c, d, b).unwrap();
    let r = f.racine();
    pose(&mut f, r, "garde.txt", b"precieux").unwrap();
    let libres = f.libres().unwrap();
    assert_eq!(pose(&mut f, r, "trop.bin", &vec![1; 45 << 20]), Err(fat32::Erreur::PlusDAmas));
    assert_eq!(f.pose_fichier(r, "garde.txt", 5 << 20, &mut |_, t| { t.fill(9); true }, &mut |n| n < 2 << 20), Err(fat32::Erreur::Abandon));
    assert_eq!(f.pose_fichier(r, "garde.txt", 5 << 32, &mut |_, _| true, &mut |_| true), Err(fat32::Erreur::VolumeTropGrand));
    f.acheve().unwrap();
    assert_eq!(f.libres().unwrap(), libres);
    assert_eq!(relit(&mut f, "garde.txt", d), b"precieux");
    drop(f);
    exige_sain(&c, d, b, "plein");
}

/// La cle arrachee apres N ecritures, pour TOUT N d'un remplacement : l'ancien
/// contenu ou le nouveau, entier, et l'autre fichier intact.
#[test]
fn arrachee_a_chaque_ecriture() {
    let mut base = Cle::neuve(40);
    let (d, b) = formate(&mut base, "CLE", 7).unwrap();
    let (ancien, neuf, voisin) = (motif(9000, 1), motif(20_000, 2), motif(5000, 3));
    {
        let mut f = Fichiers::ouvre(&mut base, d, b).unwrap();
        let r = f.racine();
        pose(&mut f, r, "Rapport final.txt", &ancien).unwrap();
        pose(&mut f, r, "Voisin.txt", &voisin).unwrap();
        f.acheve().unwrap();
    }
    let (mut avant, mut apres) = (0, 0);
    for n in 0.. {
        let mut c = Cle { octets: base.octets.clone(), ecritures: 0, arrachee_apres: Some(n) };
        let fini = {
            let mut f = Fichiers::ouvre(&mut c, d, b).unwrap();
            let r = f.racine();
            f.commence().and_then(|_| pose(&mut f, r, "Rapport final.txt", &neuf)).and_then(|_| f.acheve()).is_ok()
        };
        c.arrachee_apres = None;
        let mut f = Fichiers::ouvre(&mut c, d, b).unwrap();
        assert_eq!(relit(&mut f, "Voisin.txt", d), voisin, "voisin abime, coupure {n}");
        let lu = relit(&mut f, "Rapport final.txt", d);
        if lu == ancien { avant += 1 } else { assert_eq!(lu, neuf, "melange, coupure {n}"); apres += 1 }
        if fini { break; }
        assert!(n < 500);
    }
    assert!(avant > 0 && apres > 0, "les deux cotes de la bascule doivent etre vus : {avant}/{apres}");
}

#[test]
fn reconnait_ce_quelle_porte() {
    let mut c = Cle::neuve(40);
    c.octets.fill(0);
    assert_eq!(examine(&mut c), Contenu::Vide);
    c.octets[3..11].copy_from_slice(b"EXFAT   ");
    c.octets[510..512].copy_from_slice(&[0x55, 0xAA]);
    assert_eq!(examine(&mut c), Contenu::Autre("exFAT"));
    // Une cle systeme Bouchaud, meme avec un volume FAT32 dedans.
    let mut c = Cle::neuve(96);
    let p = gpt::Partition::neuve(gpt::TYPE_SYSTEME_BOUCHAUD, gpt::TYPE_ESP, 2048, 9000, "BOUCHAUD-STATE");
    gpt::ecrit_table(&mut c, gpt::TYPE_ESP, &[p]).unwrap();
    assert_eq!(examine(&mut c), Contenu::SystemeBouchaud);
    // Celle du demarrage se reconnait a l'identifiant de sa partition.
    assert_eq!(porte_la_partition(&mut c, gpt::TYPE_ESP.octets()), Some(true));
    assert_eq!(porte_la_partition(&mut c, [7; 16]), Some(false));
    assert_eq!(porte_la_partition(&mut Cle::neuve(40), [7; 16]), None);
    // Formatee, elle n'en garde aucune trace -- table de secours comprise.
    let (d, b) = formate(&mut c, "", 1).unwrap();
    assert_eq!(examine(&mut c), Contenu::Fat32 { debut: d, blocs: b });
    assert!(gpt::lit_table(&mut c).is_err());
}

/// Un volume cree par `mkfs.fat` et rempli par `mcopy` : pas par nous.
#[test]
fn cle_dune_autre_machine() {
    let chemin = std::env::temp_dir().join(format!("bo-cle-{}-autre.img", std::process::id()));
    let source = std::env::temp_dir().join(format!("bo-cle-{}-source", std::process::id()));
    let i = chemin.to_str().unwrap();
    std::fs::write(&chemin, vec![0u8; 64 << 20]).unwrap();
    std::fs::write(&source, motif(123_456, 4)).unwrap();
    let fait = |p: &str, a: &[&str]| assert!(Command::new(p).args(a).output().unwrap_or_else(|_| panic!("{p} est exige")).status.success(), "{p} {a:?}");
    fait("mkfs.fat", &["-F", "32", "-n", "AUTRE", i]);
    fait("mmd", &["-i", i, "::/Vacances"]);
    fait("mcopy", &["-i", i, source.to_str().unwrap(), "::/Vacances/Photo de plage.jpg"]);
    fait("mcopy", &["-i", i, source.to_str().unwrap(), "::/COURT.TXT"]);
    let mut c = Cle { octets: std::fs::read(&chemin).unwrap(), ecritures: 0, arrachee_apres: None };
    let b = c.blocs();
    assert_eq!(examine(&mut c), Contenu::Fat32 { debut: 0, blocs: b });
    {
        let mut f = Fichiers::ouvre(&mut c, 0, b).unwrap();
        assert_eq!(f.etiquette().unwrap(), "AUTRE");
        assert_eq!(relit(&mut f, "Vacances/Photo de plage.jpg", 0), motif(123_456, 4));
        let v = f.repertoire("Vacances").unwrap();
        f.commence().unwrap();
        pose(&mut f, v, "Ajout\u{e9} ici.txt", b"depuis Bouchaud").unwrap();
        let r = f.racine();
        f.supprime(r, "court.txt").unwrap();
        f.acheve().unwrap();
    }
    exige_sain(&c, 0, b, "autre");
    std::fs::write(&chemin, &c.octets).unwrap();
    let r = Command::new("mtype").args(["-i", i, "::/Vacances/Ajout\u{e9} ici.txt"]).output().unwrap();
    assert_eq!(r.stdout, b"depuis Bouchaud", "mtools relit notre fichier");
    let _ = std::fs::remove_file(&chemin);
    let _ = std::fs::remove_file(&source);
}

/// Un volume abime ou malveillant : une erreur, jamais une boucle ni une panique.
#[test]
fn volume_abime() {
    let mut base = Cle::neuve(40);
    let (d, b) = formate(&mut base, "CLE", 7).unwrap();
    {
        let mut f = Fichiers::ouvre(&mut base, d, b).unwrap();
        let r = f.racine();
        let s = f.pose_dossier(r, "Sous").unwrap();
        pose(&mut f, s, "fichier a nom long.txt", &motif(40_000, 1)).unwrap();
        f.acheve().unwrap();
    }
    let zone = d as usize * 512;
    let mut graine = 0x9E37_79B9u32;
    for _ in 0..600 {
        let mut c = Cle { octets: base.octets.clone(), ecritures: 0, arrachee_apres: None };
        for _ in 0..12 {
            graine = graine.wrapping_mul(1664525).wrapping_add(1013904223);
            let ou = match graine >> 30 { 0 => graine as usize % 512, 1 => 32 * 512 + graine as usize % 512, _ => 32 * 512 + (graine as usize >> 3) % (700 * 512) };
            c.octets[zone + ou] = (graine >> 13) as u8;
        }
        let Ok(mut f) = Fichiers::ouvre(&mut c, d, b) else { continue };
        let r = f.racine();
        let _ = f.liste(r);
        if let Ok(Some(e)) = f.element("Sous/fichier a nom long.txt") { let _ = f.etendues(&e); }
        let _ = pose(&mut f, r, "x.txt", b"x");
        let _ = f.supprime(r, "Sous");
    }
}
