// NOTE : commentaires `//` et non `//!` -- ce fichier est inclus tel quel par
// le test hote `tools/fs/test_inotify.rs` (`#[path]`). Aucune dependance au noyau.
//
// BOUCHAUD_INOTIFY_V1 -- le COEUR d'une instance inotify : montres, file
// d'evenements bornee, fusion, codage `struct inotify_event`.
//
// Le branchement au systeme de fichiers (qui emet) et aux descripteurs (qui
// lisent) est dans `fs/inotify.rs`. Ici, rien ne verrouille et rien n'attend :
// l'instance est une valeur, ce qui permet de la tester sur l'hote.
//
// Ecarts assumes avec Linux (le noyau n'a pas de `dentry` ni d'inode stable) :
//   * une montre vise un NOEUD du RAMFS ; sa suppression emet IN_DELETE_SELF
//     puis IN_IGNORED et retire la montre -- un indice recycle ne reste jamais
//     surveille ;
//   * IN_CLOSE_WRITE, IN_OPEN, IN_ACCESS, IN_CLOSE_NOWRITE ne sont pas emis
//     (acceptes dans le masque, jamais livres) ;
//   * IN_MOVED_FROM / IN_MOVED_TO ne sont emis que par `rename` Linux.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

pub const IN_MODIFY: u32 = 0x0000_0002;
pub const IN_ATTRIB: u32 = 0x0000_0004;
pub const IN_MOVED_FROM: u32 = 0x0000_0040;
pub const IN_MOVED_TO: u32 = 0x0000_0080;
pub const IN_CREATE: u32 = 0x0000_0100;
pub const IN_DELETE: u32 = 0x0000_0200;
pub const IN_DELETE_SELF: u32 = 0x0000_0400;
pub const IN_MOVE_SELF: u32 = 0x0000_0800;
pub const IN_Q_OVERFLOW: u32 = 0x0000_4000;
pub const IN_IGNORED: u32 = 0x0000_8000;
pub const IN_ONLYDIR: u32 = 0x0100_0000;
pub const IN_DONT_FOLLOW: u32 = 0x0200_0000;
pub const IN_EXCL_UNLINK: u32 = 0x0400_0000;
pub const IN_MASK_CREATE: u32 = 0x1000_0000;
pub const IN_MASK_ADD: u32 = 0x2000_0000;
pub const IN_ISDIR: u32 = 0x4000_0000;
pub const IN_ONESHOT: u32 = 0x8000_0000;

// Les evenements qu'un masque peut demander (IN_ALL_EVENTS de Linux).
pub const IN_TOUS: u32 = 0x0000_0fff;
// Ce que `inotify_add_watch` accepte en plus des evenements.
const DRAPEAUX_ADD: u32 = IN_ONLYDIR | IN_DONT_FOLLOW | IN_EXCL_UNLINK | IN_MASK_CREATE | IN_MASK_ADD | IN_ONESHOT;

pub const MONTRES_MAX: usize = 65_536;
pub const EVENEMENTS_MAX: usize = 16_384;
// sizeof(struct inotify_event) : wd, mask, cookie, len.
pub const ENTETE: usize = 16;

pub const EINVAL: i64 = 22;
pub const ENOSPC: i64 = 28;
pub const EEXIST: i64 = 17;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Montre {
    pub wd: i32,
    pub noeud: usize,
    pub masque: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evenement {
    pub wd: i32,
    pub masque: u32,
    pub cookie: u32,
    pub nom: Vec<u8>,
}

impl Evenement {
    // Nom, NUL compris, complete a un multiple de 16 (comme le noyau Linux).
    fn longueur_nom(&self) -> usize {
        if self.nom.is_empty() { 0 } else { (self.nom.len() + 1).div_ceil(ENTETE) * ENTETE }
    }
    pub fn taille(&self) -> usize { ENTETE + self.longueur_nom() }
}

#[derive(Default)]
pub struct Instance {
    montres: Vec<Montre>,
    file: VecDeque<Evenement>,
    suivant: i32,
    debordement: bool,
}

impl Instance {
    pub fn new() -> Self { Self { suivant: 1, ..Default::default() } }

    pub fn nombre_montres(&self) -> usize { self.montres.len() }
    pub fn lisible(&self) -> bool { !self.file.is_empty() }
    pub fn montres(&self) -> &[Montre] { &self.montres }

    // Octets que `read` rendrait avec un tampon assez grand (FIONREAD).
    pub fn octets_disponibles(&self) -> usize { self.file.iter().map(Evenement::taille).sum() }

    // `inotify_add_watch`. Rend le descripteur de montre, ou -errno.
    pub fn ajoute(&mut self, noeud: usize, demande: u32) -> Result<i32, i64> {
        let evenements = demande & IN_TOUS;
        if evenements == 0 || demande & !(IN_TOUS | DRAPEAUX_ADD) != 0 {
            return Err(-EINVAL);
        }
        if demande & IN_MASK_ADD != 0 && demande & IN_MASK_CREATE != 0 {
            return Err(-EINVAL);
        }
        let masque = evenements | (demande & IN_ONESHOT);
        if let Some(m) = self.montres.iter_mut().find(|m| m.noeud == noeud) {
            if demande & IN_MASK_CREATE != 0 {
                return Err(-EEXIST);
            }
            m.masque = if demande & IN_MASK_ADD != 0 { m.masque | masque } else { masque };
            return Ok(m.wd);
        }
        if self.montres.len() >= MONTRES_MAX {
            return Err(-ENOSPC);
        }
        // Les numeros ne sont jamais reutilises dans une instance.
        let wd = self.suivant;
        self.suivant = self.suivant.checked_add(1).ok_or(-ENOSPC)?;
        self.montres.push(Montre { wd, noeud, masque });
        Ok(wd)
    }

    // `inotify_rm_watch` : retire et emet IN_IGNORED. `false` si inconnue.
    pub fn retire(&mut self, wd: i32) -> bool {
        let Some(i) = self.montres.iter().position(|m| m.wd == wd) else { return false };
        self.montres.remove(i);
        self.pousse(Evenement { wd, masque: IN_IGNORED, cookie: 0, nom: Vec::new() });
        true
    }

    // Le noeud est supprime : ses montres disparaissent (IN_IGNORED).
    pub fn oublie_noeud(&mut self, noeud: usize) {
        let wds: Vec<i32> = self.montres.iter().filter(|m| m.noeud == noeud).map(|m| m.wd).collect();
        for wd in wds {
            self.retire(wd);
        }
    }

    // Un evenement sur `noeud` : montre posee sur lui-meme (`nom` vide) ou sur
    // son parent (`nom` = nom de l'enfant). `dossier` ajoute IN_ISDIR.
    pub fn notifie(&mut self, noeud: usize, masque: u32, cookie: u32, nom: &[u8], dossier: bool) {
        let Some(m) = self.montres.iter().find(|m| m.noeud == noeud && m.masque & masque & IN_TOUS != 0) else { return };
        let (wd, unique) = (m.wd, m.masque & IN_ONESHOT != 0);
        let drapeau = if dossier { IN_ISDIR } else { 0 };
        self.pousse(Evenement { wd, masque: (masque & IN_TOUS) | drapeau, cookie, nom: nom.to_vec() });
        if unique {
            self.retire(wd);
        }
    }

    // Fusion des doublons consecutifs (comme Linux) puis borne de la file.
    fn pousse(&mut self, e: Evenement) {
        if self.debordement {
            return;
        }
        if self.file.back() == Some(&e) {
            return;
        }
        if self.file.len() >= EVENEMENTS_MAX {
            self.debordement = true;
            self.file.push_back(Evenement { wd: -1, masque: IN_Q_OVERFLOW, cookie: 0, nom: Vec::new() });
            return;
        }
        self.file.push_back(e);
    }

    // `read` : autant d'evenements ENTIERS que le tampon en tient. `EINVAL` si
    // le premier ne tient pas ; `Ok(vide)` si rien a lire (l'appelant attend).
    pub fn lit(&mut self, capacite: usize) -> Result<Vec<u8>, i64> {
        let mut sortie = Vec::new();
        while let Some(e) = self.file.front() {
            let t = e.taille();
            if sortie.len() + t > capacite {
                if sortie.is_empty() {
                    return Err(-EINVAL);
                }
                break;
            }
            let e = self.file.pop_front().unwrap();
            sortie.extend_from_slice(&e.wd.to_le_bytes());
            sortie.extend_from_slice(&e.masque.to_le_bytes());
            sortie.extend_from_slice(&e.cookie.to_le_bytes());
            sortie.extend_from_slice(&(e.longueur_nom() as u32).to_le_bytes());
            if !e.nom.is_empty() {
                sortie.extend_from_slice(&e.nom);
                sortie.resize(sortie.len() + e.longueur_nom() - e.nom.len(), 0);
            }
        }
        if self.file.is_empty() {
            self.debordement = false;
        }
        Ok(sortie)
    }
}
