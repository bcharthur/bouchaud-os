//! BOUCHAUD_SECRETS_CHIFFRES_V1 : les secrets des radios -- la cle du Wi-Fi, celles
//! des enceintes.
//!
//! Le grand volume chiffre, ils y vivent, dans `/home/atelier/.secrets` ; sinon dans
//! `/persist`, qui n'est jamais chiffre. Quand la personne chiffre ses fichiers, ils
//! demenagent : d'abord ecrits et confirmes dans le volume, ensuite retires de
//! `/persist`, dont les deux etats sont alors purges. Une coupure entre deux etapes
//! laisse au pire deux copies, et le demarrage suivant finit.
//!
//! Consequence assumee : volume ferme, aucune cle n'est lisible. Le Wi-Fi rejoint
//! son reseau apres le mot de passe, pas avant.

use alloc::vec::Vec;
use super::{atelier, chiffrement, navigateur, persistance, ramfs};

/// Ceux que `/persist` a pu porter.
pub const NOMS: [&str; 2] = ["wifi", "bluetooth"];
/// Leur dossier dans `/persist`, et dans le grand volume.
pub const EN_CLAIR: &str = ".bouchaud";
const CHIFFRES: &str = ".secrets";
/// Des restes sont encore a purger de `/persist`.
const A_PURGER: &str = "a-purger";

fn chemin(chiffre: bool, nom: &str) -> alloc::string::String {
    if chiffre { alloc::format!("{}/{CHIFFRES}/{nom}", atelier::RACINE) } else { alloc::format!("/persist/{EN_CLAIR}/{nom}") }
}

/// Sous le verrou du RAMFS : aucune E/S.
fn pose(chiffre: bool, nom: &str, octets: &[u8]) -> Option<()> {
    let mut fs = ramfs::fs();
    let racine = fs.resolve(if chiffre { atelier::RACINE } else { "/persist" }, 0)?;
    let dossier = if chiffre { CHIFFRES } else { EN_CLAIR };
    let d = match fs.find_child(racine, dossier) {
        Some(d) => d,
        None => fs.mkdir_at(racine, dossier).ok()?,
    };
    if chiffre { (fs.nodes[d].uid, fs.nodes[d].gid, fs.nodes[d].mode) = (0, 0, 0o700); }
    let f = fs.touch_at(d, nom).ok()?;
    (fs.nodes[f].uid, fs.nodes[f].gid, fs.nodes[f].mode) = (0, 0, 0o600);
    fs.write_node_bytes(f, octets).then_some(())
}

/// `false` : il n'y etait pas.
fn retire(chiffre: bool, nom: &str) -> bool {
    let mut fs = ramfs::fs();
    let Some(f) = fs.resolve(&chemin(chiffre, nom), 0) else { return false };
    fs.libere_noeud(f);
    true
}

fn contenu(chiffre: bool, nom: &str) -> Option<Vec<u8>> {
    let fs = ramfs::fs();
    let f = fs.resolve(&chemin(chiffre, nom), 0)?;
    Some(fs.nodes[f].content.clone()).filter(|c| !c.is_empty())
}

fn dans_persist(nom: &str) -> bool { ramfs::fs().resolve(&chemin(false, nom), 0).is_some() }

/// Ceux que `/persist` n'a plus : ce que ses anciens etats en gardent peut partir.
pub fn partis() -> Vec<&'static str> { NOMS.into_iter().filter(|n| !dans_persist(n)).collect() }

/// Garde ce secret pour le prochain demarrage.
pub fn garde(nom: &str, octets: &[u8]) -> Result<(), &'static str> {
    if !crate::platform::pc::installation::systeme_monte() { return Err("partition d'etat absente"); }
    if atelier::ferme() { return Err("vos fichiers sont fermes"); }
    let chiffre = chiffrement::actif();
    pose(chiffre, nom, octets).ok_or("ecriture refusee")?;
    let ecrit = if chiffre { atelier::synchronise() } else { persistance::synchronise() };
    ecrit.map(|_| ()).map_err(|_| "ecriture sur le disque en echec")
}

pub fn relis(nom: &str) -> Option<Vec<u8>> { contenu(true, nom).or_else(|| contenu(false, nom)) }

/// `false` : il pourrait revenir au prochain demarrage.
pub fn oublie(nom: &str) -> bool {
    use super::durabilite::perte;
    let (chiffre, clair) = (retire(true, nom), retire(false, nom));
    !(chiffre && perte(&atelier::synchronise())) && !(clair && perte(&persistance::synchronise()))
}

/// Attend ce secret : rien ne le dit absent tant que le grand volume n'a pas repondu.
pub fn attend(nom: &str) -> Option<Vec<u8>> {
    loop {
        if let Some(s) = relis(nom) { return Some(s); }
        if !atelier::en_route() { return relis(nom); }
        crate::kernel::task::sleep_ticks(20);
    }
}

/// Le volume est chiffre : les secrets et le profil du navigateur y passent, et `/persist` les oublie avec
/// l'empreinte du mot de passe. Rend combien d'empreintes ; `None` : a refaire.
/// Sans rien a faire, ne lit pas le disque, sauf si `toujours`.
pub fn protege(toujours: bool) -> Option<usize> {
    let restants: Vec<&str> = NOMS.into_iter().filter(|n| dans_persist(n)).collect();
    let profil = navigateur::en_clair();
    if !toujours && restants.is_empty() && !profil && contenu(true, A_PURGER).is_none() {
        navigateur::installe();
        return Some(0);
    }
    for nom in &restants {
        // Celui du volume est le plus recent : on n'ecrit plus dans `/persist`.
        if contenu(true, nom).is_none() {
            if let Some(octets) = contenu(false, nom) { pose(true, nom, &octets)?; }
        }
    }
    pose(true, A_PURGER, b"1")?;
    navigateur::commence();
    if atelier::synchronise().is_err() {
        navigateur::renonce();
        return None;
    }
    navigateur::installe();
    for nom in &restants { retire(false, nom); }
    let empreintes = persistance::oublie_le_mot_de_passe()?;
    retire(true, A_PURGER);
    crate::serial_println!("BOUCHAUD_SECRETS demenages={} profil={} purge=1", restants.len(), profil as u8);
    Some(empreintes)
}
