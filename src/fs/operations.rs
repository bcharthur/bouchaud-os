//! Deplacer et copier un noeud du RAMFS (BOUCHAUD_FICHIERS_OPERATIONS_V1).
//!
//! Les operations de l'application Fichiers : couper-coller, copier-coller,
//! corbeille. Elles s'appliquent sous UNE prise du RAMFS (l'appelant tient le
//! verrou) et rendent une raison lisible plutot qu'un errno.
//!
//! * `deplace` rattache le noeud a un autre parent, sous un autre nom. Un
//!   dossier ne peut pas entrer dans lui-meme ni dans un de ses descendants,
//!   la destination ne doit pas deja porter ce nom (rien n'est ecrase), et
//!   les deux dossiers doivent etre inscriptibles.
//! * `copie` duplique un fichier, ou un dossier et tout ce qu'il contient.
//!   Elle verifie d'avance qu'il reste assez de noeuds pour tout l'arbre : une
//!   copie ne s'arrete jamais a moitie.
//!
//! Un noeud adosse au disque ou a la memoire (image systeme, lecture seule)
//! ne se deplace ni ne se copie ici : sa lecture passe par la couche `backing`,
//! qui reprend le verrou du RAMFS -- la lire sous ce verrou se bloquerait.
//!
//! L'ecriture differee est avertie par `touche` des qu'un dossier sous
//! `/persist` change : la corbeille et les documents restent durables.

use super::backing;
use super::ramfs::{FileSystem, Node, NodeKind, MAX_NODES, PERM_W};
use alloc::vec::Vec;

/// Profondeur maximale d'un arbre copie.
const PROFONDEUR_MAX: usize = 32;

impl FileSystem {
    /// `idx` est-il `ancetre` ou l'un de ses descendants ? Borne : un cycle
    /// dans les parents ne fait pas boucler le noyau.
    pub fn est_sous(&self, mut idx: usize, ancetre: usize) -> bool {
        for _ in 0..=PROFONDEUR_MAX * 2 {
            if idx == ancetre {
                return true;
            }
            if idx == 0 || idx >= self.nodes.len() {
                return false;
            }
            idx = self.nodes[idx].parent;
        }
        false
    }

    fn noeud_valide(&self, idx: usize) -> bool {
        idx != 0 && self.nodes.get(idx).is_some_and(|n| n.used)
    }

    fn dossier_valide(&self, idx: usize) -> bool {
        self.nodes.get(idx).is_some_and(|n| n.used && n.kind == NodeKind::Dir)
    }

    /// Deplace `src` sous `parent`, avec le nom `nom`.
    pub fn deplace(&mut self, src: usize, parent: usize, nom: &str) -> Result<(), &'static str> {
        if !self.noeud_valide(src) {
            return Err("element introuvable");
        }
        if !self.dossier_valide(parent) {
            return Err("destination introuvable");
        }
        if backing::est_systeme(src) {
            return Err("element en lecture seule (image syst\u{e8}me)");
        }
        if self.est_sous(parent, src) {
            return Err("un dossier ne peut pas entrer dans lui-m\u{ea}me");
        }
        let ancien_parent = self.nodes[src].parent;
        if !self.can(ancien_parent, PERM_W) || !self.can(parent, PERM_W) {
            return Err("permission refus\u{e9}e");
        }
        if !Node::nom_acceptable(nom) {
            return Err("nom invalide");
        }
        match self.find_child(parent, nom) {
            Some(existant) if existant == src => return Ok(()),
            Some(_) => return Err("un \u{e9}l\u{e9}ment de ce nom existe d\u{e9}j\u{e0}"),
            None => {}
        }
        // Les listes d'enfants suivent : jamais d'ecriture directe de `parent`.
        if !self.nodes[src].set_name(nom) {
            return Err("nom invalide");
        }
        self.change_parent(src, parent);
        self.touche(ancien_parent);
        self.touche(parent);
        Ok(())
    }

    /// Les noeuds de l'arbre de `src`, racine comprise, parents avant enfants.
    fn arbre(&self, src: usize) -> Result<Vec<usize>, &'static str> {
        let mut vus = alloc::vec![src];
        let mut i = 0;
        while i < vus.len() {
            let courant = vus[i];
            i += 1;
            if self.nodes[courant].kind == NodeKind::Dir {
                vus.extend(self.enfants(courant));
            }
            if vus.len() > MAX_NODES / 2 {
                return Err("arbre trop grand");
            }
        }
        Ok(vus)
    }

    /// Supprime `src` et tout ce qu'il contient. Rend le nombre de noeuds
    /// liberes. Refuse sans rien liberer si le dossier parent n'est pas
    /// inscriptible ou si l'arbre contient un noeud en lecture seule.
    pub fn supprime_arbre(&mut self, src: usize) -> Result<usize, &'static str> {
        if !self.noeud_valide(src) {
            return Err("element introuvable");
        }
        let parent = self.nodes[src].parent;
        if !self.can(parent, PERM_W) {
            return Err("permission refus\u{e9}e");
        }
        let arbre = self.arbre(src)?;
        if arbre.iter().any(|&n| backing::est_systeme(n)) {
            return Err("contient un \u{e9}l\u{e9}ment en lecture seule (image syst\u{e8}me)");
        }
        // Les enfants avant leurs parents : l'arbre est parcouru parents d'abord.
        for &n in arbre.iter().rev() {
            self.libere_noeud(n);
        }
        self.touche(parent);
        Ok(arbre.len())
    }

    /// Retire l'arbre `src` sans demander de droits : une cle USB qui s'en va
    /// n'en demande pas. Rend le nombre de noeuds liberes.
    pub fn retire_arbre(&mut self, src: usize) -> Result<usize, &'static str> {
        let arbre = self.arbre(src)?;
        for &n in arbre.iter().rev() {
            self.libere_noeud(n);
        }
        Ok(arbre.len())
    }

    /// Copie `src` (et tout ce qu'il contient) sous `parent`, nomme `nom`.
    /// Rend le noeud de la copie, et les gros fichiers (origine, copie encore
    /// vide) dont `remplit_gros` duplique les pages une fois le verrou rendu.
    pub fn copie(&mut self, src: usize, parent: usize, nom: &str) -> Result<(usize, Vec<(usize, usize)>), &'static str> {
        if !self.noeud_valide(src) {
            return Err("element introuvable");
        }
        if !self.dossier_valide(parent) {
            return Err("destination introuvable");
        }
        if self.est_sous(parent, src) {
            return Err("un dossier ne peut pas se copier dans lui-m\u{ea}me");
        }
        if !self.can(parent, PERM_W) {
            return Err("permission refus\u{e9}e");
        }
        if !Node::nom_acceptable(nom) {
            return Err("nom invalide");
        }
        if self.find_child(parent, nom).is_some() {
            return Err("un \u{e9}l\u{e9}ment de ce nom existe d\u{e9}j\u{e0}");
        }
        let arbre = self.arbre(src)?;
        if arbre.iter().any(|&n| backing::est_systeme(n)) {
            return Err("contient un \u{e9}l\u{e9}ment en lecture seule (image syst\u{e8}me)");
        }
        if arbre.len() > self.free_nodes() {
            return Err("pas assez d'espace dans le syst\u{e8}me de fichiers");
        }
        // L'appelant les a repris en memoire (`atelier::reprend_arbre`).
        if arbre.iter().any(|&n| backing::atelier(n).is_some() || backing::cle(n).is_some()) {
            return Err("m\u{e9}moire insuffisante");
        }
        // Table : noeud d'origine -> noeud de la copie, parents d'abord.
        let mut copies: Vec<(usize, usize)> = Vec::with_capacity(arbre.len());
        let mut gros = Vec::new();
        for &n in &arbre {
            let (cible_parent, cible_nom) = if n == src {
                (parent, alloc::string::String::from(nom))
            } else {
                let p = copies.iter().find(|(o, _)| *o == self.nodes[n].parent).map(|(_, c)| *c);
                match p {
                    Some(p) => (p, alloc::string::String::from(self.nodes[n].name_str())),
                    None => return Err("arbre incoh\u{e9}rent"),
                }
            };
            let modele = self.nodes[n].clone();
            let idx = if modele.kind == NodeKind::Dir {
                self.mkdir_at(cible_parent, &cible_nom)
            } else {
                self.touch_at(cible_parent, &cible_nom)
            };
            let idx = match idx {
                Ok(i) => i,
                Err(raison) => {
                    // Defait ce qui vient d'etre cree : pas de copie a moitie.
                    for &(_, c) in copies.iter().rev() {
                        self.libere_noeud(c);
                    }
                    return Err(raison);
                }
            };
            self.nodes[idx].mode = modele.mode;
            self.nodes[idx].uid = modele.uid;
            self.nodes[idx].gid = modele.gid;
            match modele.kind {
                NodeKind::File if modele.creux != 0 => gros.push((n, idx)),
                NodeKind::File => {
                    self.nodes[idx].content = modele.content;
                    self.touche(idx);
                }
                NodeKind::Lien => self.devient_lien(idx, &modele.content),
                NodeKind::Dir | NodeKind::Prise => {}
            }
            copies.push((n, idx));
        }
        Ok((copies[0].1, gros))
    }
}

/// Copie entiere, contenus compris, ou rien. Ne pas tenir le verrou du RAMFS.
#[cfg(not(test))]
pub fn copie_entiere(src: usize, parent: usize, nom: &str) -> Result<usize, &'static str> {
    super::atelier::reprend_arbre(src);
    let (copie, gros) = super::ramfs::fs().copie(src, parent, nom)?;
    remplit_gros(&gros).inspect_err(|_| {
        let _ = super::ramfs::fs().supprime_arbre(copie);
    })?;
    Ok(copie)
}

/// Duplique les pages des gros fichiers d'une copie (BOUCHAUD_COPIE_GROS_V1).
/// Le verrou du RAMFS n'est pris que pour poser chaque contenu. Un echec laisse
/// a l'appelant le soin de retirer la copie entiere.
#[cfg(not(test))]
fn remplit_gros(gros: &[(usize, usize)]) -> Result<(), &'static str> {
    use crate::kernel::partage;
    const TRANCHE: usize = 1 << 20;
    for &(origine, copie) in gros {
        let _tenus = (partage::reference(origine), partage::reference(copie));
        let taille = super::ramfs::fs().nodes[origine].creux;
        let mut pages = partage::PagesNeuves::alloue(taille).ok_or("m\u{e9}moire insuffisante")?;
        let mut tranche = alloc::vec![0u8; TRANCHE.min(taille)];
        for debut in (0..taille).step_by(TRANCHE) {
            let n = TRANCHE.min(taille - debut);
            partage::lit_creux(origine, debut, &mut tranche[..n]);
            pages.remplit(debut, &tranche[..n]);
        }
        let mut systeme = super::ramfs::fs();
        if !partage::adopte(&mut systeme, copie, &mut pages, taille) {
            return Err("copie occup\u{e9}e");
        }
        systeme.touche(copie);
    }
    Ok(())
}
