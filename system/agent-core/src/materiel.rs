//! BOUCHAUD_MATERIEL_V1 -- ce que cet ordinateur contient, et ce que le systeme
//! sait en faire, avec des mots. Un composant sans pilote est nomme : la personne
//! ne le decouvre pas en cherchant pourquoi « ca ne marche pas ».
//!
//! Pur : le noyau releve le bus et dit quel pilote repond, ce module juge.
use alloc::{format, string::String, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role { Ecran, Disque, Raid, Cable, Wifi, Son, Usb }

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pilote {
    Aucun,
    /// Ecrit d'apres sa documentation, jamais essaye sur cette puce.
    JamaisEssaye,
    Oui,
}

/// Un composant du bus, et le pilote que le systeme a pour lui.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece { pub vendeur: u16, pub appareil: u16, pub role: Role, pub pilote: Pilote }

/// Le role d'une classe PCI ; `None` : rien dont une personne se serve elle-meme.
pub fn role(classe: u8, sous_classe: u8) -> Option<Role> {
    Some(match (classe, sous_classe) {
        (0x01, 0x04) => Role::Raid,
        (0x01, 0x01 | 0x06 | 0x08) => Role::Disque,
        (0x02, 0x00) => Role::Cable,
        (0x02, 0x80) | (0x0d, _) => Role::Wifi,
        (0x03, _) => Role::Ecran,
        // 03 : HD Audio ; 01 et 80 : un DSP, ou une carte plus ancienne.
        (0x04, 0x01 | 0x03 | 0x80) => Role::Son,
        (0x0c, 0x03) => Role::Usb,
        _ => return None,
    })
}

pub fn marque(vendeur: u16) -> Option<&'static str> {
    Some(match vendeur {
        0x8086 => "Intel", 0x1002 | 0x1022 => "AMD", 0x10de => "NVIDIA", 0x10ec => "Realtek", 0x14c3 => "MediaTek",
        0x168c | 0x17cb => "Qualcomm", 0x14e4 => "Broadcom", 0x1969 => "Atheros", 0x1b21 => "ASMedia", 0x144d => "Samsung",
        0x15b7 => "SanDisk", 0x1c5c => "SK hynix", 0x1344 | 0xc0a9 => "Micron", 0x2646 => "Kingston", 0x1987 => "Phison",
        0x126f => "Silicon Motion", 0x1e0f => "Kioxia", 0x025e => "Solidigm", 0x1234 | 0x1af4 | 0x1b36 => "machine virtuelle",
        _ => return None,
    })
}

const ROLES: [Role; 7] = [Role::Ecran, Role::Disque, Role::Raid, Role::Cable, Role::Wifi, Role::Son, Role::Usb];

fn sujet(r: Role) -> &'static str {
    match r {
        Role::Ecran => "L'écran", Role::Disque => "Le disque", Role::Raid => "Le disque", Role::Cable => "Le réseau par câble",
        Role::Wifi => "Le Wi-Fi", Role::Son => "Le son", Role::Usb => "L'USB",
    }
}

fn nom(p: &Piece) -> String {
    match marque(p.vendeur) {
        Some(m) => format!("{m} {:04x}:{:04x}", p.vendeur, p.appareil),
        None => format!("{:04x}:{:04x}", p.vendeur, p.appareil),
    }
}

/// Un role et ses composants : il a un pilote si l'un d'eux a son pilote. Un portable a
/// souvent deux puces de son ou deux cartes graphiques.
struct Fonction { role: Role, pilote: Pilote, noms: String }

fn fonctions(pieces: &[Piece]) -> Vec<Fonction> {
    ROLES.iter().filter_map(|&role| {
        let siens: Vec<&Piece> = pieces.iter().filter(|p| p.role == role).collect();
        let pilote = siens.iter().map(|p| p.pilote).max()?;
        let mut noms: Vec<String> = siens.iter().filter(|p| p.pilote == pilote).map(|p| nom(p)).collect();
        noms.dedup();
        Some(Fonction { role, pilote, noms: noms.join(", ") })
    }).collect()
}

/// Ce que la personne peut faire en attendant un pilote. Jamais une promesse.
fn conseil(role: Role, marche: impl Fn(Role) -> bool) -> &'static str {
    match role {
        Role::Wifi if marche(Role::Cable) => "En attendant, reliez l'ordinateur à la box par un câble réseau.",
        Role::Cable if marche(Role::Wifi) => "En attendant, servez-vous du Wi-Fi.",
        Role::Raid => "Le stockage est réglé sur « RAID », « RST » ou « VMD ». Le réglage « AHCI » du BIOS le rendrait visible, mais un Windows déjà installé pourrait ne plus démarrer : notez l'ancien réglage.",
        _ => "",
    }
}

/// Les composants sans pilote : (ce que la personne ne pourra pas faire, conseil).
pub fn manques(pieces: &[Piece]) -> Vec<(String, &'static str)> {
    let f = fonctions(pieces);
    let marche = |r: Role| f.iter().any(|x| x.role == r && x.pilote == Pilote::Oui);
    f.iter().filter(|x| x.pilote == Pilote::Aucun && x.role != Role::Ecran).map(|x| (match x.role {
        Role::Raid => format!("{} interne est caché derrière un contrôleur RAID ({}).", sujet(x.role), x.noms),
        r => format!("{} de cet ordinateur n'a pas encore de pilote ({}).", sujet(r), x.noms),
    }, conseil(x.role, marche))).collect()
}

/// Chaque fonction de l'ordinateur en une phrase, ce qui manque d'abord :
/// (pilote, phrase, conseil).
pub fn etats(pieces: &[Piece]) -> Vec<(Pilote, String, &'static str)> {
    let mut v: Vec<_> = manques(pieces).into_iter().map(|(dit, conseil)| (Pilote::Aucun, dit, conseil)).collect();
    v.extend(fonctions(pieces).into_iter().filter_map(|f| Some(match (f.pilote, f.role) {
        (Pilote::Oui, r) => (Pilote::Oui, format!("{} a son pilote ({}).", sujet(r), f.noms), ""),
        (Pilote::JamaisEssaye, r) => (Pilote::JamaisEssaye, format!("{} a un pilote, encore jamais essayé sur ce modèle ({}).", sujet(r), f.noms), ""),
        // Le micrologiciel a pose l'image : elle sert, sans plus.
        (Pilote::Aucun, Role::Ecran) => (Pilote::Oui, format!("L'écran marche dans le mode choisi au démarrage, sans accélération ({}).", f.noms), ""),
        (Pilote::Aucun, _) => return None,
    })));
    v
}

/// `diagnostic materiel`
pub fn raconte(pieces: &[Piece]) -> String {
    if pieces.is_empty() { return "Aucun composant n'a pu être relevé.".into(); }
    let etats = etats(pieces);
    let mut t = String::from(match etats.iter().filter(|e| e.0 == Pilote::Aucun).count() {
        0 => "Tous les composants reconnus de cet ordinateur ont leur pilote.",
        1 => "Un composant de cet ordinateur n'a pas de pilote :",
        _ => "Plusieurs composants de cet ordinateur n'ont pas de pilote :",
    });
    for (pilote, dit, conseil) in &etats {
        t.push_str(match pilote { Pilote::Aucun => "\n  !  ", Pilote::JamaisEssaye => "\n  ?  ", Pilote::Oui => "\n  ok " });
        t.push_str(dit);
        if !conseil.is_empty() { t.push_str("\n     -> "); t.push_str(conseil); }
    }
    t.push_str("\n  --  Un pavé tactile, une caméra ou une batterie ne se voient pas ici.\n  --  Rien de tout cela n'a quitté cette machine.");
    t
}
