//! BOUCHAUD_API_NATIVE_V1 : ce qu'est une application native, et ce qu'elle ne
//! peut pas faire. PUR : ni horloge ni disque, teste par
//! `tools/security/test_natif.rs`.
//!
//! Une application native porte dans son executable un MANIFESTE (une note ELF)
//! qui dit son nom, la version de l'API qu'elle emploie et les acces qu'elle
//! pourra demander. A son lancement le noyau la confine pour toujours :
//!   * des appels POSIX, il ne reste que la memoire, les fils, l'horloge et les
//!     descripteurs que le bureau lui a confies. Ni chemin, ni socket, ni
//!     `fork`, ni `execve`, ni signal vers un autre processus ;
//!   * fichiers et reseau passent par des POIGNEES (`native/stockage.rs`,
//!     `native/flux.rs`), qu'elle obtient seulement pour ce que son manifeste
//!     annonce ET que la personne accorde.
//!
//! Le manifeste ne peut donc que RETIRER des droits : le contrefaire ne donne rien.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Note ELF : proprietaire (zero final compris) et genre.
pub const NOTE_PROPRIETAIRE: &[u8] = b"Bouchaud\0";
pub const NOTE_GENRE: u32 = 0x424F;
/// L'icone, a part : `ICONE_COTE` pixels de cote, RVBA. Brute, pour que le noyau
/// n'ait aucun format d'image a decoder d'un programme telecharge.
pub const NOTE_ICONE: u32 = 0x4249;
pub const ICONE_COTE: usize = 64;
pub const ICONE_OCTETS: usize = ICONE_COTE * ICONE_COTE * 4;
pub const MANIFESTE_MAX: usize = 4096;
/// Au-dela, un segment de notes n'est pas lu.
pub const NOTES_MAX: usize = 64 * 1024;
const NOM_MAX: usize = 64;
const DESTINATIONS_MAX: usize = 16;
const RECUS_MAX: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifeste {
    pub nom: String,
    pub version: String,
    /// Version de l'API native : (majeure, mineure) minimale.
    pub api: (u16, u16),
    /// Destinations annoncees, `hote:port`.
    pub reseau: Vec<String>,
    pub documents: bool,
    pub cles: bool,
    /// Port ouvert aux appareils du reseau local (BOUCHAUD_SERVICE_V1).
    pub ecoute: Option<u16>,
    /// Genres de contenu qu'elle sait recevoir d'une autre (BOUCHAUD_PARTAGE_V1).
    pub recoit: Vec<String>,
    /// BOUCHAUD_MAJ_APPLICATIONS_V1 : ou le systeme prend ses mises a jour.
    pub maj: Option<String>,
}

/// La note Bouchaud de ce `genre` dans un segment `PT_NOTE`, si elle y est. Une note illisible arrete la
/// lecture : rien d'autre ne serait a sa place.
pub fn note(mut octets: &[u8], cherche: u32) -> Option<&[u8]> {
    let mot = |o: &[u8], i: usize| Some(u32::from_le_bytes(o.get(i..i + 4)?.try_into().ok()?));
    let arrondi = |n: u32| (n as usize).checked_add(3).map(|n| n & !3);
    loop {
        let (nom, taille, genre) = (mot(octets, 0)?, mot(octets, 4)?, mot(octets, 8)?);
        let debut = 12usize.checked_add(arrondi(nom)?)?;
        let fin = debut.checked_add(taille as usize)?;
        let proprietaire = octets.get(12..12usize.checked_add(nom as usize)?)?;
        let contenu = octets.get(debut..fin)?;
        if genre == cherche && proprietaire == NOTE_PROPRIETAIRE { return Some(contenu); }
        octets = octets.get(debut.checked_add(arrondi(taille)?)?..)?;
    }
}

/// BOUCHAUD_EDITEUR_V1 : la signature de l'editeur, en QUEUE du fichier : sa cle
/// publique Ed25519, la signature, puis `SIGNATURE_MAGIE`. Un chargeur ELF ne lit
/// pas ces octets. Signe : `SIGNATURE_DOMAINE`, puis le SHA-512 de ce qui precede.
pub const SIGNATURE_MAGIE: &[u8; 16] = b"BOUCHAUD-SIGNE1\n";
pub const SIGNATURE_OCTETS: usize = 32 + 64 + 16;
pub const SIGNATURE_DOMAINE: &[u8] = b"bouchaud-application-v1\n";

/// (cle, signature), si ces derniers octets en portent une.
pub fn signature(queue: &[u8]) -> Option<([u8; 32], [u8; 64])> {
    let q = queue.get(queue.len().checked_sub(SIGNATURE_OCTETS)?..)?;
    if &q[96..] != SIGNATURE_MAGIE { return None; }
    Some((q[..32].try_into().ok()?, q[32..96].try_into().ok()?))
}

fn texte_simple(t: &str) -> bool {
    !t.is_empty() && t.len() <= NOM_MAX && !t.chars().any(char::is_control) && t.trim() == t
}

/// `hote:port`, en minuscules. Une adresse de la machine elle-meme n'est pas une
/// destination : ses services locaux ne sont pas a l'application.
pub fn destination(texte: &str) -> Option<(&str, u16)> {
    let (hote, port) = texte.rsplit_once(':')?;
    let port: u16 = port.parse().ok().filter(|&p| p != 0)?;
    let lisible = !hote.is_empty() && hote.len() <= 253 && !hote.starts_with(['.', '-']) && !hote.ends_with('.')
        && hote.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'-'));
    (lisible && !hote.contains("..") && hote != "localhost" && !hote.ends_with(".localhost")).then_some((hote, port))
}

/// Un port qu'une application peut ouvrir : ni reserve, ni celui du diagnostic.
pub fn port_ecoute(texte: &str) -> Option<u16> {
    texte.parse().ok().filter(|p| *p >= 1024 && !(2222..=2224).contains(p) && texte.as_bytes()[0] != b'+')
}

/// Ces destinations, pour une personne. Un accord vaut pour toutes : aucune n'est
/// passee sous silence. 443 est le port de ce qui est chiffre, il se tait.
pub fn lieux(reseau: &[String]) -> String {
    let noms: Vec<&str> = reseau.iter().map(|r| r.strip_suffix(":443").unwrap_or(r)).collect();
    match noms.as_slice() {
        [a, b, suite @ ..] if suite.len() > 1 => alloc::format!("{a}, {b} et {} autres adresses", suite.len()),
        tous => tous.join(", "),
    }
}

/// Un genre de contenu echange entre applications : « texte », « image ».
pub fn genre_partage(t: &str) -> bool {
    (1..=24).contains(&t.len()) && !t.starts_with('-') && t.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// Ou se trouve la derniere version : HTTPS, un hote que `destination` accepte, et
/// un chemin sans rien a interpreter.
pub fn adresse_maj(texte: &str) -> bool {
    let Some((hote, chemin)) = texte.strip_prefix("https://").and_then(|r| r.split_once('/')) else { return false };
    let hote = if hote.contains(':') { hote.to_string() } else { alloc::format!("{hote}:443") };
    texte.len() <= 240 && destination(&hote).is_some() && chemin.len() > 3 && chemin.ends_with(".bo") && !chemin.contains("..")
        && chemin.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-~%".contains(&c))
}

impl Manifeste {
    /// Tout ce que cette version peut demander, `ancienne` le pouvait deja.
    pub fn n_ajoute_rien(&self, ancienne: &Manifeste) -> bool {
        self.reseau.iter().all(|r| ancienne.reseau.contains(r)) && self.documents <= ancienne.documents && self.cles <= ancienne.cles
            && (self.ecoute.is_none() || self.ecoute == ancienne.ecoute)
    }

    /// Une ligne `champ=valeur` par fait. Un champ inconnu est REFUSE : le lire
    /// a moitie lancerait une application sans ce qu'elle croit avoir demande.
    pub fn lit(octets: &[u8]) -> Result<Manifeste, &'static str> {
        if octets.len() > MANIFESTE_MAX { return Err("manifeste trop long"); }
        let texte = core::str::from_utf8(octets).map_err(|_| "manifeste illisible")?;
        let (mut nom, mut version, mut api, mut ecoute, mut maj) = (None, None, None, None, None);
        let (mut reseau, mut documents, mut cles, mut recoit) = (Vec::new(), false, false, Vec::new());
        for ligne in texte.lines().filter(|l| !l.is_empty()) {
            let (champ, valeur) = ligne.split_once('=').ok_or("ligne de manifeste sans valeur")?;
            match champ {
                "nom" if nom.is_none() && texte_simple(valeur) => nom = Some(valeur.to_string()),
                "version" if version.is_none() && texte_simple(valeur) => version = Some(valeur.to_string()),
                "api" if api.is_none() => {
                    let (a, b) = valeur.split_once('.').ok_or("version d'API illisible")?;
                    api = Some((a.parse().map_err(|_| "version d'API illisible")?,
                        b.parse().map_err(|_| "version d'API illisible")?));
                }
                "reseau" => {
                    destination(valeur).ok_or("destination reseau invalide")?;
                    if reseau.len() == DESTINATIONS_MAX { return Err("trop de destinations reseau"); }
                    if !reseau.iter().any(|r| r == valeur) { reseau.push(valeur.to_string()); }
                }
                "ecoute" if ecoute.is_none() => ecoute = Some(port_ecoute(valeur).ok_or("port d'ecoute invalide")?),
                "maj" if maj.is_none() && adresse_maj(valeur) => maj = Some(valeur.to_string()),
                "acces" if valeur == "documents" => documents = true,
                "acces" if valeur == "cles" => cles = true,
                "recoit" => {
                    if !genre_partage(valeur) { return Err("genre de contenu invalide"); }
                    if recoit.len() == RECUS_MAX { return Err("trop de genres de contenu"); }
                    if !recoit.iter().any(|r| r == valeur) { recoit.push(valeur.to_string()); }
                }
                _ => return Err("champ de manifeste inconnu ou repete"),
            }
        }
        Ok(Manifeste {
            nom: nom.ok_or("manifeste sans nom")?,
            version: version.ok_or("manifeste sans version")?,
            api: api.ok_or("manifeste sans version d'API")?,
            reseau, documents, cles, recoit, ecoute, maj,
        })
    }

    /// Ce noyau sait-il servir cette application ? Meme majeure, mineure au moins
    /// egale : une application d'hier marche demain, sans la recompiler.
    pub fn servie_par(&self, noyau: (u16, u16)) -> bool {
        self.api.0 == noyau.0 && self.api.1 <= noyau.1
    }
}

/// Un nom dans un dossier : UN composant. Pas de chemin, donc rien a remonter.
pub fn nom_valide(nom: &str) -> bool {
    !nom.is_empty() && nom.len() <= 255 && nom != "." && nom != ".." && !nom.contains('/')
        && !nom.chars().any(char::is_control)
}

/// Lisible par toute application native, et rien d'autre par un chemin : les
/// polices du systeme et l'apparence choisie.
pub fn ressource_publique(chemin: &str) -> bool {
    chemin == "/proc/bouchaud/apparence" || ["/usr/share/fonts/", "/usr/share/atelier/"].iter().any(|r| chemin.starts_with(r))
}

/// Les appels Linux laisses a une application native. Tout le reste rend `EPERM`.
/// `pid`, `tid` : l'appelant.
pub fn appel_permis(numero: u64, args: &[u64; 6], pid: u32, tid: u32) -> bool {
    const CLONE_VM: u64 = 0x100;
    const CLONE_THREAD: u64 = 0x1_0000;
    const PR_SET_NAME: u64 = 15;
    match numero {
        // Descripteurs confies par le bureau : lire, ecrire, attendre, fermer.
        0 | 1 | 3 | 5 | 7 | 8 | 19 | 20 | 72 => true,
        // Ouvrir : jugee sur le chemin, par `ressource_publique`.
        2 | 257 => true,
        // Memoire.
        9 | 10 | 11 | 12 | 25 | 28 => true,
        // Signaux recus par soi-meme, fin.
        13 | 14 | 15 | 131 | 60 | 231 => true,
        234 => args[0] == pid as u64,
        200 => args[0] == tid as u64,
        // Fils : `clone` d'un FIL seulement, jamais d'un processus.
        56 => args[0] & (CLONE_VM | CLONE_THREAD) == CLONE_VM | CLONE_THREAD,
        24 | 39 | 158 | 186 | 202 | 204 | 218 | 273 | 324 => true,
        157 => args[0] == PR_SET_NAME,
        // Horloge, hasard, reveils entre ses propres fils.
        35 | 228 | 229 | 230 | 318 | 22 | 293 | 290 => true,
        // Qui suis-je.
        102 | 104 | 107 | 108 => true,
        _ => false,
    }
}
