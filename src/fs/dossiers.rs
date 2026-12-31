//! Dossiers personnels (BOUCHAUD_DOSSIERS_PERSONNELS_V1).
//!
//! Regles : `dossiers_politique.rs`. Ici, la creation : a l'ouverture de la
//! session, le dossier personnel et ses sous-dossiers standard sont crees
//! s'ils manquent, au nom du compte, en mode prive. L'ecriture differee les
//! rend durables (ils sont sous `/persist`), et la table les retient meme
//! vides (BOUCHAUD_PERSIST_META_V1).

pub use super::dossiers_politique::{chemin, SOUS_DOSSIERS};
use super::dossiers_politique::{MODE_PERSONNEL, MODE_SOUS_DOSSIER, nom_acceptable};
use alloc::string::String;

/// Le dossier personnel de la session courante.
pub fn dossier_personnel() -> String {
    let s = crate::users::session();
    chemin(&s.username(), crate::fs::persistance::zone_disponible(), &s.home())
}

/// Le chemin d'un des `SOUS_DOSSIERS` de la session courante, liens suivis.
pub fn sous_dossier(nom: &str) -> String {
    suit(super::dossiers_politique::sous_dossier(&dossier_personnel(), nom))
}

/// Le meme endroit, sans lien : `FileSystem::resolve` n'en suit pas.
pub fn suit(chemin: String) -> String {
    match super::liens::suit(&*crate::fs::ramfs::fs(), &chemin, true) { Ok(Some(vrai)) => vrai, _ => chemin }
}

/// BOUCHAUD_TELECHARGEMENTS_V1 : le navigateur enregistre sur le grand volume
/// (`gui::client`) ; « Telechargements » du dossier personnel y mene. Documents,
/// Images et la corbeille aussi (BOUCHAUD_AVANT_V1) : 64 Gio au lieu de 64 Mio, et
/// leurs etats d'avant. Appele au montage de ce volume. Un dossier qui contient
/// deja quelque chose reste ou il est, jusqu'a ce qu'elle le demande
/// (`demenagement`) : rien n'est deplace sans la personne.
pub fn relie_au_grand_volume() {
    for (nom, dossier) in AU_GRAND_VOLUME { relie(nom, dossier); }
}

fn relie(nom: &str, dossier: &str) {
    use crate::fs::ramfs::NodeKind;
    let racine = crate::fs::atelier::RACINE;
    let vrai = alloc::format!("{racine}/{dossier}");
    let personnel = dossier_personnel();
    let etat = {
        let mut fs = crate::fs::ramfs::fs();
        let (Some(ou), Some(volume)) = (fs.resolve(&personnel, 0), fs.resolve(racine, 0)) else { return };
        if fs.find_child(volume, dossier).is_none() {
            let Ok(n) = fs.mkdir_at(volume, dossier) else { return };
            fs.nodes[n].mode = MODE_SOUS_DOSSIER;
        }
        let ancien = fs.find_child(ou, nom);
        match ancien {
            Some(n) if fs.nodes[n].kind == NodeKind::Lien => "deja",
            Some(n) if fs.nodes[n].kind != NodeKind::Dir || fs.enfants(n).next().is_some() => "garde",
            _ => {
                if let Some(n) = ancien { fs.libere_noeud(n); }
                match fs.touch_at(ou, nom) {
                    Ok(n) => { fs.devient_lien(n, vrai.as_bytes()); "relie" }
                    Err(_) => "echec",
                }
            }
        }
    };
    crate::serial_println!("{} etat={} vers={}", if dossier == TELECHARGEMENTS_DU_NAVIGATEUR { "BOUCHAUD_TELECHARGEMENTS" } else { "BOUCHAUD_GRAND_VOLUME" }, etat, vrai);
}

/// Dans le dossier personnel, puis dans le grand volume.
pub const AU_GRAND_VOLUME: [(&str, &str); 4] = [(SOUS_DOSSIERS[2], TELECHARGEMENTS_DU_NAVIGATEUR), (SOUS_DOSSIERS[0], SOUS_DOSSIERS[0]),
    (SOUS_DOSSIERS[1], SOUS_DOSSIERS[1]), (".corbeille", ".corbeille")];

/// Sous la racine du grand volume.
pub const TELECHARGEMENTS_DU_NAVIGATEUR: &str = "Downloads";

/// Cree, s'ils manquent, le dossier personnel de la session et ses
/// sous-dossiers. Rend le noeud du dossier personnel. Ne modifie jamais un
/// noeud existant.
pub fn prepare_session() -> Option<usize> {
    let s = crate::users::session();
    let (compte, uid, gid) = (&s.username(), s.uid(), s.gid());
    let durable = crate::fs::persistance::zone_disponible();
    let cible = chemin(compte, durable, &s.home());
    let mut crees = 0u32;
    let noeud = {
        let mut fs = crate::fs::ramfs::fs();
        let mut cree = |fs: &mut crate::fs::ramfs::FileSystem, parent: usize, nom: &str, mode: u16|
            -> Option<usize>
        {
            match fs.find_child(parent, nom) {
                Some(i) if fs.nodes[i].kind == crate::fs::ramfs::NodeKind::Dir => Some(i),
                Some(_) => None,
                None => {
                    let i = fs.mkdir_at(parent, nom).ok()?;
                    fs.nodes[i].uid = uid;
                    fs.nodes[i].gid = gid;
                    fs.nodes[i].mode = mode;
                    crees += 1;
                    Some(i)
                }
            }
        };
        let perso = if durable && nom_acceptable(compte) {
            let racine = fs.resolve(crate::fs::persistance::RACINE, 0)?;
            let home = cree(&mut fs, racine, "home", 0o755)?;
            cree(&mut fs, home, compte, MODE_PERSONNEL)?
        } else {
            // Sans zone, l'accueil declare : ses dossiers y sont volatils, mais
            // Fichiers et le selecteur ne menent pas nulle part.
            fs.resolve(&cible, 0)?
        };
        for sous in SOUS_DOSSIERS {
            let _ = cree(&mut fs, perso, sous, MODE_SOUS_DOSSIER);
        }
        perso
    };
    crate::serial_println!("BOUCHAUD_DOSSIERS_PERSONNELS chemin={} crees={} durable={}", cible, crees, durable as u8);
    Some(noeud)
}
