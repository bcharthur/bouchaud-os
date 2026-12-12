//! Persistance des identifiants : ce qui permet a la session de survivre a un
//! redemarrage.
//!
//! La table des comptes vit en memoire et renait VERROUILLEE a chaque demarrage
//! (`users::init`). Sans ce fichier, un mot de passe pose ne durerait que
//! jusqu'a l'extinction.
//!
//! # Ce qui est ecrit
//!
//! `/persist/.bouchaud/identifiants`, propriete de root, mode 0600 : une ligne
//! par compte avec ses TROIS empreintes (mot de passe, PIN, schema) en
//! hexadecimal -- sel, iterations et condensat PBKDF2, jamais un secret. Une
//! ligne `OPTIONS` porte le delai d'inactivite.
//!
//! # Ce que cela ne protege pas
//!
//! Qui lit le disque hors du systeme obtient les condensats et peut les
//! attaquer hors ligne. Un mot de passe de 8 caracteres y resiste a peine ; un
//! PIN de 4 chiffres, pas du tout : son seul rempart est le delai impose en
//! ligne (`verrou::Essais`). Le chiffrement du disque est un autre chantier.

use alloc::string::String;
use core::sync::atomic::{AtomicU32, Ordering};

use super::motdepasse::Empreinte;
use super::{installe, slot_by_name, MAX_USERS, USERS};

const DOSSIER: &str = ".bouchaud";
const FICHIER: &str = "identifiants";
const ENTETE: &str = "IDENT1";

/// Delai d'inactivite avant verrouillage automatique, en secondes (0 : jamais).
static INACTIVITE_S: AtomicU32 = AtomicU32::new(0);

pub fn inactivite_s() -> u32 {
    INACTIVITE_S.load(Ordering::Relaxed)
}

pub fn regle_inactivite_s(s: u32) -> Result<(), &'static str> {
    if !super::verrou::DELAIS_INACTIVITE_S.contains(&s) {
        return Err("delai non propose : 0, 60, 300, 900, 1800 ou 3600 secondes");
    }
    INACTIVITE_S.store(s, Ordering::Relaxed);
    Ok(())
}

fn hex(o: &[u8], sortie: &mut String) {
    const H: &[u8; 16] = b"0123456789abcdef";
    for &b in o {
        sortie.push(H[(b >> 4) as usize] as char);
        sortie.push(H[(b & 15) as usize] as char);
    }
}

fn depuis_hex(t: &str, sortie: &mut [u8]) -> bool {
    let b = t.as_bytes();
    if b.len() != sortie.len() * 2 {
        return false;
    }
    let val = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    for i in 0..sortie.len() {
        let (Some(h), Some(l)) = (val(b[2 * i]), val(b[2 * i + 1])) else { return false };
        sortie[i] = (h << 4) | l;
    }
    true
}

fn lit_empreinte(t: &str) -> Option<Empreinte> {
    let mut o = [0u8; Empreinte::OCTETS_SERIALISES];
    if !depuis_hex(t, &mut o) {
        return None;
    }
    Empreinte::deserialise(&o)
}

/// Le contenu du fichier, pour l'etat courant.
pub fn exporte() -> String {
    let mut s = String::new();
    s.push_str(ENTETE);
    s.push('\n');
    s.push_str(&alloc::format!("OPTIONS inactivite={}\n", inactivite_s()));
    unsafe {
        for i in 0..MAX_USERS {
            let u = &USERS[i];
            if !u.used {
                continue;
            }
            // Un compte sans aucun facteur n'a rien a ecrire.
            if u.empreinte.est_verrouille() && u.pin.est_verrouille() && u.schema.est_verrouille() {
                continue;
            }
            s.push_str(&alloc::format!("{} {} {} ", u.name_str(), u.uid, u.home_str()));
            hex(&u.empreinte.serialise(), &mut s);
            s.push(' ');
            hex(&u.pin.serialise(), &mut s);
            s.push(' ');
            hex(&u.schema.serialise(), &mut s);
            s.push('\n');
        }
    }
    s
}

/// Applique un fichier lu. Rend le nombre de comptes restaures ; une ligne mal
/// formee est ignoree (jamais une empreinte qui accepterait tout).
pub fn importe(texte: &str) -> usize {
    let mut lignes = texte.lines();
    if lignes.next() != Some(ENTETE) {
        return 0;
    }
    let mut n = 0;
    for ligne in lignes {
        if let Some(opts) = ligne.strip_prefix("OPTIONS ") {
            if let Some(v) = opts.strip_prefix("inactivite=").and_then(|v| v.trim().parse::<u32>().ok()) {
                let _ = regle_inactivite_s(v);
            }
            continue;
        }
        let mut champs = ligne.split(' ');
        let (Some(nom), Some(uid), Some(home), Some(m), Some(p), Some(sc), None) = (
            champs.next(), champs.next(), champs.next(), champs.next(), champs.next(),
            champs.next(), champs.next(),
        ) else {
            continue;
        };
        let (Some(mdp), Some(pin), Some(schema), Ok(uid)) =
            (lit_empreinte(m), lit_empreinte(p), lit_empreinte(sc), uid.parse::<u16>())
        else {
            continue;
        };
        if slot_by_name(nom).is_none() && installe(nom, Empreinte::verrouille(), uid, home).is_err() {
            continue;
        }
        let Some(slot) = slot_by_name(nom) else { continue };
        unsafe {
            USERS[slot].empreinte = mdp;
            USERS[slot].pin = pin;
            USERS[slot].schema = schema;
        }
        n += 1;
    }
    n
}

/// Ecrit l'etat sur la zone persistante, puis la synchronise.
pub fn persiste() -> Result<(), &'static str> {
    let contenu = exporte();
    {
        let mut fs = crate::fs::ramfs::fs();
        let racine = fs.resolve("/persist", 0).ok_or("zone persistante absente")?;
        let dossier = match fs.find_child(racine, DOSSIER) {
            Some(d) => d,
            None => {
                let d = fs.mkdir_at(racine, DOSSIER)?;
                fs.nodes[d].uid = 0;
                fs.nodes[d].gid = 0;
                fs.nodes[d].mode = 0o700;
                d
            }
        };
        let fichier = fs.touch_at(dossier, FICHIER)?;
        fs.nodes[fichier].uid = 0;
        fs.nodes[fichier].gid = 0;
        fs.nodes[fichier].mode = 0o600;
        fs.write_node(fichier, &contenu);
    }
    if crate::fs::persistance::synchronise() != 0 {
        return Err("synchronisation du disque en echec");
    }
    Ok(())
}

/// Relit le fichier s'il existe. `Ok(0)` : rien a restaurer (premiere fois).
pub fn charge() -> Result<usize, &'static str> {
    let texte = {
        let fs = crate::fs::ramfs::fs();
        let Some(racine) = fs.resolve("/persist", 0) else { return Ok(0) };
        let Some(dossier) = fs.find_child(racine, DOSSIER) else { return Ok(0) };
        let Some(fichier) = fs.find_child(dossier, FICHIER) else { return Ok(0) };
        match core::str::from_utf8(&fs.nodes[fichier].content) {
            Ok(t) => String::from(t),
            Err(_) => return Err("fichier d'identifiants illisible"),
        }
    };
    Ok(importe(&texte))
}
