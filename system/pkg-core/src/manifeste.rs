//! Manifeste de paquet signe (BOUCHAUD_PAQUET_V1).
//!
//! Forme canonique : ces lignes, dans cet ordre, LF seul, rien avant, apres ou
//! entre (`depend=` : zero a seize, dans l'ordre alphabetique, sans doublon).
//! Une seule suite d'octets par manifeste : la signature couvre ce qui est lu.
//!
//!   bouchaud-paquet-v1
//!   id=<1..48 de [a-z0-9._-], commence par [a-z0-9]>
//!   nom=<1..64 octets ASCII imprimables, sans '|'>
//!   version=<voir version.rs>
//!   taille=<octets occupes une fois installe, decimal, > 0>
//!   charge_sha256=<64 hex minuscules>
//!   charge_octets=<decimal, > 0>
//!   icone=<chemin relatif dans la charge, ou `-`>
//!   lance=<chemin relatif de l'executable a lancer, ou `-` (bibliotheque)>
//!   depend=<id> | depend=<id>>=<version>     (repetable)
use crate::version::Version;
use crate::CleDeConfiance;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bouchaud_update_core::ed25519;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependance {
    pub id: String,
    pub minimum: Option<Version>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paquet {
    pub id: String,
    pub nom: String,
    pub version: Version,
    pub version_texte: String,
    pub taille: u64,
    pub charge_sha256: [u8; 32],
    pub charge_octets: u64,
    /// Chemin de l'icone OFFICIELLE dans la charge, si le paquet en porte une.
    pub icone: Option<String>,
    /// Executable a lancer (chemin dans la charge), absent pour une bibliotheque.
    pub lance: Option<String>,
    pub dependances: Vec<Dependance>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refus {
    Forme,
    Champ(&'static str),
    AucuneCle,
    SignatureNonFiable,
    ChargeLongueur,
    ChargeEmpreinte,
}

pub fn id_valide(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b.len() <= 48 && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'-' | b'_'))
}

/// Chemin relatif sur et portable : segments non vides, ni `.` ni `..`,
/// ASCII imprimable sans espace, `|` ni `\\`, 96 octets au plus.
pub fn chemin_valide(c: &str) -> bool {
    !c.is_empty() && c.len() <= 96 && !c.starts_with('/')
        && c.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
        && c.bytes().all(|b| (0x21..0x7f).contains(&b) && b != b'|' && b != b'\\')
}

fn hex32(h: &str) -> Option<[u8; 32]> {
    let b = h.as_bytes();
    if b.len() != 64 { return None; }
    let mut o = [0u8; 32];
    for i in 0..32 {
        let v = |c: u8| match c { b'0'..=b'9' => Some(c - b'0'), b'a'..=b'f' => Some(c - b'a' + 10), _ => None };
        o[i] = v(b[2 * i])? << 4 | v(b[2 * i + 1])?;
    }
    Some(o)
}

fn decimal(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 15 || (s.len() > 1 && s.starts_with('0')) || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|&n| n > 0)
}

/// Analyse le manifeste canonique (sans verifier de signature).
pub fn analyse(octets: &[u8]) -> Result<Paquet, Refus> {
    let t = core::str::from_utf8(octets).map_err(|_| Refus::Forme)?;
    if !t.ends_with('\n') { return Err(Refus::Forme); }
    let mut lignes = t[..t.len() - 1].split('\n');
    if lignes.next() != Some("bouchaud-paquet-v1") { return Err(Refus::Forme); }
    let mut champ = |nom: &'static str| -> Result<&str, Refus> {
        let l = lignes.next().ok_or(Refus::Forme)?;
        l.strip_prefix(nom).and_then(|r| r.strip_prefix('=')).ok_or(Refus::Champ(nom))
    };
    let id = champ("id")?;
    if !id_valide(id) { return Err(Refus::Champ("id")); }
    let nom = champ("nom")?;
    if nom.is_empty() || nom.len() > 64 || nom.contains('|') || !nom.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return Err(Refus::Champ("nom"));
    }
    let vt = champ("version")?;
    let version = Version::analyse(vt).ok_or(Refus::Champ("version"))?;
    let taille = decimal(champ("taille")?).ok_or(Refus::Champ("taille"))?;
    let charge_sha256 = hex32(champ("charge_sha256")?).ok_or(Refus::Champ("charge_sha256"))?;
    let charge_octets = decimal(champ("charge_octets")?).ok_or(Refus::Champ("charge_octets"))?;
    let mut chemin_optionnel = |nom: &'static str| -> Result<Option<String>, Refus> {
        let c = champ(nom)?;
        if c == "-" { return Ok(None); }
        if chemin_valide(c) { Ok(Some(c.to_string())) } else { Err(Refus::Champ(nom)) }
    };
    let icone = chemin_optionnel("icone")?;
    let lance = chemin_optionnel("lance")?;
    let mut dependances: Vec<Dependance> = Vec::new();
    for l in lignes {
        let d = l.strip_prefix("depend=").ok_or(Refus::Champ("depend"))?;
        let (did, min) = match d.split_once(">=") {
            Some((a, v)) => (a, Some(Version::analyse(v).ok_or(Refus::Champ("depend"))?)),
            None => (d, None),
        };
        if !id_valide(did) || dependances.len() >= 16 { return Err(Refus::Champ("depend")); }
        if dependances.last().map_or(false, |p| p.id.as_str() >= did) { return Err(Refus::Champ("depend")); }
        dependances.push(Dependance { id: did.to_string(), minimum: min });
    }
    Ok(Paquet { id: id.to_string(), nom: nom.to_string(), version, version_texte: vt.to_string(), taille,
        charge_sha256, charge_octets, icone, lance, dependances })
}

/// SIGNATURE FIABLE : la premiere cle de confiance qui verifie ces octets exacts.
pub fn verifie_signe(octets: &[u8], signature: &[u8; 64], cles: &[CleDeConfiance]) -> Result<Paquet, Refus> {
    if cles.is_empty() { return Err(Refus::AucuneCle); }
    if !cles.iter().any(|c| ed25519::verifie(&c.publique, octets, signature)) {
        return Err(Refus::SignatureNonFiable);
    }
    analyse(octets)
}

/// CHARGE VALIDE : longueur et SHA-256 de la charge recue (calcules par
/// l'appelant, qui possede deja SHA-256) contre ce que le manifeste signe nomme.
pub fn verifie_charge(p: &Paquet, longueur: u64, sha256: &[u8; 32]) -> Result<(), Refus> {
    if longueur != p.charge_octets { return Err(Refus::ChargeLongueur); }
    // Comparaison en temps constant : pas necessaire pour un hash public, mais gratuite.
    let diff = p.charge_sha256.iter().zip(sha256).fold(0u8, |a, (x, y)| a | (x ^ y));
    if diff != 0 { Err(Refus::ChargeEmpreinte) } else { Ok(()) }
}
