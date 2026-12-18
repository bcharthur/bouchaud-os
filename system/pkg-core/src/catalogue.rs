//! Catalogue : l'index SIGNE d'un depot (`.bidx`), et ce que la bibliotheque en
//! montre -- recherche, fiche d'application, statut, espace.
//!
//! Format du fichier (BOUCHAUD_INDEX_V1) :
//!
//!   "BIDX1\n" <longueur de l'index : u32 LE, 1..=262144> <index> <signature : 64 octets>
//!
//! L'index canonique (LF seul, signature Ed25519 sur ces octets exacts) :
//!
//!   bouchaud-index-v1
//!   sequence=<decimal > 0>
//!   paquet=<id>|<nom>|<version>|<taille installee>|<octets du .bpkg>|<sha256 du .bpkg>|<url>|<icone url ou -|icone sha256 ou ->|<resume>
//!
//! (une ligne `paquet=` par application, par id croissant, 512 au plus). La
//! SEQUENCE ne decroit jamais : un depot (ou un attaquant sur le chemin) ne peut
//! pas faire reculer le catalogue vers une liste plus ancienne.
//!
//! L'index annonce un hash du `.bpkg` : on refuse un fichier errone AVANT de
//! l'ouvrir. La racine de confiance reste pourtant le manifeste SIGNE du paquet
//! lui-meme (`paquet::ouvre`) : un index ne peut pas faire installer ce que le
//! paquet n'affirme pas.
use crate::depot::Statut;
use crate::etat::Etat;
use crate::manifeste::{id_valide, Refus};
use crate::version::Version;
use crate::CleDeConfiance;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bouchaud_update_core::ed25519;

pub const ENTREES_MAX: usize = 512;
const INDEX_MAX: usize = 262_144;
/// Une icone de catalogue plus grosse n'est pas telechargee.
pub const ICONE_OCTETS_MAX: u64 = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entree {
    pub id: String,
    pub nom: String,
    pub version: Version,
    pub version_texte: String,
    /// Octets occupes une fois installe.
    pub taille: u64,
    /// Octets du `.bpkg` a telecharger.
    pub octets: u64,
    pub sha256: [u8; 32],
    /// URL absolue, ou chemin relatif a l'URL de l'index.
    pub url: String,
    pub icone: Option<(String, [u8; 32])>,
    pub resume: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalogue {
    pub sequence: u64,
    pub entrees: Vec<Entree>,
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

fn dec(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 15 || (s.len() > 1 && s.starts_with('0')) || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|&n| n > 0)
}

fn url_ok(u: &str) -> bool {
    !u.is_empty() && u.len() <= 256 && u.bytes().all(|b| (0x21..0x7f).contains(&b) && b != b'|')
        && !u.split('/').any(|s| s == "..")
}

pub fn analyse(octets: &[u8]) -> Result<Catalogue, Refus> {
    let t = core::str::from_utf8(octets).map_err(|_| Refus::Forme)?;
    let mut l = t.strip_suffix('\n').ok_or(Refus::Forme)?.split('\n');
    if l.next() != Some("bouchaud-index-v1") { return Err(Refus::Forme); }
    let sequence = l.next().and_then(|s| s.strip_prefix("sequence=")).and_then(dec).ok_or(Refus::Champ("sequence"))?;
    let mut entrees: Vec<Entree> = Vec::new();
    for ligne in l {
        let f = ligne.strip_prefix("paquet=").ok_or(Refus::Champ("paquet"))?;
        let c: Vec<&str> = f.split('|').collect();
        if c.len() != 10 || entrees.len() >= ENTREES_MAX { return Err(Refus::Champ("paquet")); }
        if !id_valide(c[0]) { return Err(Refus::Champ("id")); }
        if entrees.last().map_or(false, |p| p.id.as_str() >= c[0]) { return Err(Refus::Champ("ordre")); }
        let nom = c[1];
        if nom.is_empty() || nom.len() > 64 || !nom.bytes().all(|b| (0x20..0x7f).contains(&b)) { return Err(Refus::Champ("nom")); }
        let version = Version::analyse(c[2]).ok_or(Refus::Champ("version"))?;
        let icone = match (c[7], c[8]) {
            ("-", "-") => None,
            (u, h) if url_ok(u) => Some((u.to_string(), hex32(h).ok_or(Refus::Champ("icone"))?)),
            _ => return Err(Refus::Champ("icone")),
        };
        let resume = c[9];
        if resume.len() > 120 || !resume.bytes().all(|b| (0x20..0x7f).contains(&b)) { return Err(Refus::Champ("resume")); }
        if !url_ok(c[6]) { return Err(Refus::Champ("url")); }
        entrees.push(Entree {
            id: c[0].to_string(), nom: nom.to_string(), version, version_texte: c[2].to_string(),
            taille: dec(c[3]).ok_or(Refus::Champ("taille"))?, octets: dec(c[4]).ok_or(Refus::Champ("octets"))?,
            sha256: hex32(c[5]).ok_or(Refus::Champ("sha256"))?, url: c[6].to_string(), icone, resume: resume.to_string(),
        });
    }
    Ok(Catalogue { sequence, entrees })
}

/// SIGNATURE FIABLE puis analyse. Rend aussi les octets signes de l'index.
pub fn ouvre(octets: &[u8], cles: &[CleDeConfiance]) -> Result<Catalogue, Refus> {
    if octets.len() < 10 || &octets[..6] != b"BIDX1\n" { return Err(Refus::Forme); }
    let n = u32::from_le_bytes([octets[6], octets[7], octets[8], octets[9]]) as usize;
    if n == 0 || n > INDEX_MAX || octets.len() != 10 + n + 64 { return Err(Refus::Forme); }
    let index = &octets[10..10 + n];
    let signature: &[u8; 64] = octets[10 + n..].try_into().map_err(|_| Refus::Forme)?;
    if cles.is_empty() { return Err(Refus::AucuneCle); }
    if !cles.iter().any(|c| ed25519::verifie(&c.publique, index, signature)) {
        return Err(Refus::SignatureNonFiable);
    }
    analyse(index)
}

/// Ce que la fiche d'une application montre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fiche<'a> {
    pub entree: &'a Entree,
    pub statut: Statut,
    /// Version installee, s'il y en a une.
    pub installee: Option<String>,
    /// Espace a prevoir pour installer ou mettre a jour (taille moins l'ancienne).
    pub espace_requis: u64,
    /// L'espace restant du quota suffit-il ?
    pub assez_de_place: bool,
}

impl Catalogue {
    pub fn get(&self, id: &str) -> Option<&Entree> {
        self.entrees.iter().find(|e| e.id == id)
    }

    /// Insensible a la casse (ASCII), sur l'id, le nom et le resume ; debut de
    /// nom/id d'abord.
    pub fn cherche(&self, requete: &str) -> Vec<&Entree> {
        let q = requete.trim().to_ascii_lowercase();
        let mut r: Vec<(u8, &Entree)> = self.entrees.iter().filter_map(|e| {
            let (id, nom, res) = (e.id.to_ascii_lowercase(), e.nom.to_ascii_lowercase(), e.resume.to_ascii_lowercase());
            if q.is_empty() || id.starts_with(&q) || nom.starts_with(&q) { Some((0, e)) }
            else if id.contains(&q) || nom.contains(&q) || res.contains(&q) { Some((1, e)) }
            else { None }
        }).collect();
        r.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        r.into_iter().map(|x| x.1).collect()
    }

    pub fn fiche<'a>(&'a self, etat: &Etat, id: &str, quota: u64) -> Option<Fiche<'a>> {
        let entree = self.get(id)?;
        let inst = etat.get(id);
        let statut = match inst {
            None => Statut::NonInstalle,
            Some(i) if entree.version > i.version => Statut::MiseAJourDisponible,
            Some(_) => Statut::Installe,
        };
        let ancienne = inst.map_or(0, |i| i.taille);
        let espace_requis = entree.taille.saturating_sub(ancienne);
        let libre = quota.saturating_sub(etat.taille_totale());
        Some(Fiche { entree, statut, installee: inst.map(|i| i.version_texte.clone()), espace_requis, assez_de_place: espace_requis <= libre })
    }

    /// `(id, installee, disponible)` des mises a jour proposees.
    pub fn mises_a_jour(&self, etat: &Etat) -> Vec<(String, String, String)> {
        etat.tous().iter().filter_map(|i| {
            let e = self.get(&i.id)?;
            (e.version > i.version).then(|| (i.id.clone(), i.version_texte.clone(), e.version_texte.clone()))
        }).collect()
    }
}
