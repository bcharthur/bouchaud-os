//! Ce qui est branche en USB, ou, et ce qui vient de changer
//! (BOUCHAUD_USB_INVENTAIRE_V1).
//!
//! Pur : le pilote xHCI le remplit, le gestionnaire « Peripheriques USB », les
//! notifications et les cles le lisent. `tools/platform/test_usb_inventaire.rs`.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

/// Ce qu'est un peripherique, d'apres ce que ses descripteurs declarent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Genre {
    Clavier,
    Souris,
    /// Clavier et souris dans le meme boitier (recepteur sans fil).
    ClavierSouris,
    Stockage,
    Concentrateur,
    Audio,
    Camera,
    Imprimante,
    Radio,
    Reseau,
    Manette,
    Autre,
}

impl Genre {
    pub const TOUS: [Genre; 12] = [Genre::Clavier, Genre::Souris, Genre::ClavierSouris, Genre::Stockage, Genre::Concentrateur, Genre::Audio,
        Genre::Camera, Genre::Imprimante, Genre::Radio, Genre::Reseau, Genre::Manette, Genre::Autre];

    pub fn du_code(code: u8) -> Option<Genre> { Self::TOUS.into_iter().find(|g| *g as u8 == code) }

    /// Mot stable, lu par l'application et les bancs.
    pub const fn cle(self) -> &'static str {
        match self {
            Genre::Clavier => "clavier",
            Genre::Souris => "souris",
            Genre::ClavierSouris => "clavier-souris",
            Genre::Stockage => "stockage",
            Genre::Concentrateur => "concentrateur",
            Genre::Audio => "audio",
            Genre::Camera => "camera",
            Genre::Imprimante => "imprimante",
            Genre::Radio => "radio",
            Genre::Reseau => "reseau",
            Genre::Manette => "entree",
            Genre::Autre => "autre",
        }
    }

    pub const fn libelle(self) -> &'static str {
        match self {
            Genre::Clavier => "Clavier",
            Genre::Souris => "Souris",
            Genre::ClavierSouris => "Clavier et souris",
            Genre::Stockage => "Cl\u{e9} ou disque USB",
            Genre::Concentrateur => "Concentrateur USB",
            Genre::Audio => "P\u{e9}riph\u{e9}rique audio",
            Genre::Camera => "Cam\u{e9}ra",
            Genre::Imprimante => "Imprimante",
            Genre::Radio => "Bluetooth",
            Genre::Reseau => "Adaptateur r\u{e9}seau",
            Genre::Manette => "Manette ou p\u{e9}riph\u{e9}rique de saisie",
            Genre::Autre => "P\u{e9}riph\u{e9}rique USB",
        }
    }
}

/// « Souris branchée », « Clavier débranché ».
pub fn annonce(genre: Genre, branche: bool) -> String {
    let feminin = matches!(genre, Genre::Souris | Genre::Camera | Genre::Imprimante | Genre::Manette);
    let mut s = String::from(if genre == Genre::Manette { "Manette" } else { genre.libelle() });
    s.push_str(if branche { " branch\u{e9}" } else { " d\u{e9}branch\u{e9}" });
    if genre == Genre::ClavierSouris { s.push('s'); } else if feminin { s.push('e'); }
    s
}

/// Le genre, d'apres la classe du peripherique et sa configuration (la suite
/// brute de descripteurs, telle que le peripherique la rend).
pub fn genre(classe: u8, configuration: &[u8]) -> Genre {
    if classe == 0x09 { return Genre::Concentrateur; }
    let (mut clavier, mut souris, mut saisie, mut trouve) = (false, false, false, None);
    let mut i = 0;
    while i + 2 <= configuration.len() {
        let l = configuration[i] as usize;
        if l < 2 || i + l > configuration.len() { break; }
        let d = &configuration[i..i + l];
        if d[1] == 4 && l >= 9 {
            let g = match (d[5], d[7]) {
                (0x03, 1) => { clavier = true; None }
                (0x03, 2) => { souris = true; None }
                (0x03, _) => { saisie = true; None }
                (0x08, _) => Some(Genre::Stockage),
                (0x01, _) => Some(Genre::Audio),
                (0x0E, _) => Some(Genre::Camera),
                (0x07, _) => Some(Genre::Imprimante),
                (0xE0, _) => Some(Genre::Radio),
                (0x02, _) if d[6] != 2 => Some(Genre::Reseau),
                _ => None,
            };
            trouve = trouve.or(g);
        }
        i += l;
    }
    match (trouve, clavier, souris) {
        (Some(g), _, _) => g,
        (None, true, true) => Genre::ClavierSouris,
        (None, true, false) => Genre::Clavier,
        (None, false, true) => Genre::Souris,
        _ if saisie => Genre::Manette,
        _ if classe == 0xE0 => Genre::Radio,
        _ => Genre::Autre,
    }
}

pub const NOM_MAX: usize = 48;

/// Un nom venu d'un peripherique : borne, sans caractere de controle. Il est
/// affiche et ecrit dans un releve a une ligne par appareil : une tabulation ou
/// un saut de ligne y fabriquerait un faux appareil.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Nom { octets: [u8; NOM_MAX], n: u8 }

impl Nom {
    pub const VIDE: Nom = Nom { octets: [0; NOM_MAX], n: 0 };

    pub fn depuis(texte: impl Iterator<Item = char>) -> Self {
        let mut s = Self::VIDE;
        let mut espace = true;
        for c in texte {
            let c = if c.is_control() || c.is_whitespace() || c == '\u{fffd}' { ' ' } else { c };
            if c == ' ' && espace { continue; }
            let mut t = [0u8; 4];
            let o = c.encode_utf8(&mut t).as_bytes();
            if s.n as usize + o.len() > NOM_MAX { break; }
            s.octets[s.n as usize..s.n as usize + o.len()].copy_from_slice(o);
            s.n += o.len() as u8;
            espace = c == ' ';
        }
        if espace && s.n > 0 { s.n -= 1; }
        s
    }

    /// Un descripteur de chaine USB (UTF-16 petit-boutiste).
    pub fn du_descripteur(d: &[u8]) -> Self {
        if d.len() < 2 || d[1] != 3 { return Self::VIDE; }
        let fin = (d[0] as usize).min(d.len());
        let unites = d.get(2..fin).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]));
        Self::depuis(char::decode_utf16(unites.take_while(|u| *u != 0)).map(|c| c.unwrap_or(' ')))
    }

    pub fn texte(&self) -> &str { core::str::from_utf8(&self.octets[..self.n as usize]).unwrap_or("") }
    pub fn vide(&self) -> bool { self.n == 0 }
}

/// Le nom affiche : « fabricant produit », sans repeter le fabricant, sinon le
/// genre. `identite` : vendeur et produit numeriques, dernier recours.
pub fn nom_affiche(fabricant: &str, produit: &str, genre: Genre) -> String {
    let f = fabricant.trim();
    let p = produit.trim();
    let mut s = String::new();
    // « SanDisk » / « SanDisk Ultra » : une seule fois.
    let repete = p.len() >= f.len() && p.is_char_boundary(f.len()) && p[..f.len()].eq_ignore_ascii_case(f);
    if !p.is_empty() {
        if !f.is_empty() && !repete { s.push_str(f); s.push(' '); }
        s.push_str(p);
    } else if !f.is_empty() {
        let _ = write!(s, "{} {}", genre.libelle(), f);
    } else {
        s.push_str(genre.libelle());
    }
    s
}

/// Un appareil branche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appareil {
    pub controleur: u8,
    pub port: u8,
    /// 0 : sur la machine ; sinon le nombre de concentrateurs traverses.
    pub profondeur: u8,
    pub vendeur: u16,
    pub produit: u16,
    pub genre: Genre,
    pub vitesse: &'static str,
    pub nom: String,
    /// Numero du support de stockage (`liaison::Numero`), 0 sinon.
    pub support: u32,
    pub octets: u64,
    pub amovible: bool,
}

/// Un port de la machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port { pub controleur: u8, pub numero: u8, pub usb3: bool, pub occupe: bool }

/// Quelque chose vient d'etre branche ou debranche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changement { pub branche: bool, pub genre: Genre, pub nom: String, pub support: u32 }

/// Les changements en attente du bureau. Borne : au-dela, les plus anciens
/// tombent ; l'inventaire, lui, reste juste.
pub struct File { attente: Vec<Changement> }

pub const CHANGEMENTS_MAX: usize = 16;

impl File {
    pub const fn neuve() -> Self { Self { attente: Vec::new() } }
    pub fn note(&mut self, c: Changement) {
        // Un concentrateur n'interesse personne : ce sont ses appareils qui comptent.
        if c.genre == Genre::Concentrateur { return; }
        if self.attente.len() == CHANGEMENTS_MAX { self.attente.remove(0); }
        self.attente.push(c);
    }
    pub fn prends(&mut self) -> Vec<Changement> { core::mem::take(&mut self.attente) }
}

/// Debit d'un appareil, comme on l'ecrit sur les boites.
pub fn debit(vitesse: &str) -> &'static str {
    match vitesse {
        "low" => "USB 1 (1,5 Mbit/s)",
        "full" => "USB 1.1 (12 Mbit/s)",
        "high" => "USB 2 (480 Mbit/s)",
        "super" => "USB 3 (5 Gbit/s)",
        "super+" => "USB 3 (10 Gbit/s)",
        _ => "debit inconnu",
    }
}

/// Le releve `/proc/bouchaud/usb` : une ligne par port, une par appareil.
pub fn releve(ports: &[Port], appareils: &[Appareil]) -> String {
    let mut t = String::new();
    for p in ports {
        let _ = writeln!(t, "port={}\t{}\t{}\t{}", p.controleur, p.numero, if p.usb3 { 3 } else { 2 }, p.occupe as u8);
    }
    for a in appareils {
        let _ = writeln!(t, "appareil={}\t{}\t{}\t{:04x}:{:04x}\t{}\t{}\t{}\t{}\t{}\t{}",
            a.controleur, a.port, a.profondeur, a.vendeur, a.produit, a.genre.cle(), debit(a.vitesse),
            a.support, a.octets, a.amovible as u8, a.nom);
    }
    t
}
