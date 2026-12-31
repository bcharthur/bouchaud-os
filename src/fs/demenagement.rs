//! BOUCHAUD_DEMENAGEMENT_V1 : Documents, Images, Telechargements et la corbeille
//! passent de `/persist` (64 Mio) au grand volume (64 Gio, versions d'avant,
//! chiffrement), quand la personne le demande dans les Reglages.
//!
//! Un dossier vide y mene deja (`dossiers::relie_au_grand_volume`). Un dossier rempli
//! se deplace ainsi :
//!   1. copie dans le grand volume, puis commit ; `/persist` n'a pas bouge ;
//!   2. chaque copie est relue et comparee ;
//!   3. sous une seule prise du systeme de fichiers, si rien n'a change depuis et si
//!      aucun fichier n'est ouvert, le dossier devient un lien vers sa copie.
//! Une coupure a n'importe quel instant laisse les originaux, ou le lien et sa copie.
//! La fois suivante reprend les copies deja faites.

use super::ramfs::{fs, FileSystem, NodeKind};
use super::{atelier, backing, dossiers};
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use core::sync::atomic::{AtomicU8, Ordering::{AcqRel, Acquire, Release}};

const REPOS: u8 = 0;
const EN_COURS: u8 = 1;
const FAIT: u8 = 2;
const OUVERT: u8 = 3;
const ECHEC: u8 = 4;
static ETAT: AtomicU8 = AtomicU8::new(REPOS);

/// Une application peut enregistrer pendant la copie : on recommence, un peu.
const ESSAIS: usize = 4;

type Raison = &'static str;
const CHANGE: Raison = "modifie-pendant-la-copie";
const FICHIER_OUVERT: Raison = "fichier-ouvert";

pub fn etat() -> &'static str {
    ["repos", "en_cours", "fait", "ouvert", "echec"][ETAT.load(Acquire) as usize]
}

/// Le dossier de `/persist` qui porte encore quelque chose, s'il y en a un sous ce nom.
fn source(fs: &FileSystem, personnel: &str, nom: &str) -> Option<usize> {
    let n = fs.find_child(fs.resolve(personnel, 0)?, nom)?;
    (fs.nodes[n].kind == NodeKind::Dir && fs.enfants(n).next().is_some()).then_some(n)
}

/// Fichiers et octets encore a l'etroit. `None` : rien a deplacer, ou nulle part.
pub fn reste() -> Option<(usize, u64)> {
    if !atelier::pret() || !super::persistance::zone_disponible() { return None; }
    let personnel = dossiers::dossier_personnel();
    let fs = fs();
    let (mut fichiers, mut octets) = (0, 0u64);
    for (nom, _) in dossiers::AU_GRAND_VOLUME {
        let Some(arbre) = source(&fs, &personnel, nom).and_then(|n| fs.arbre(n).ok()) else { continue };
        for n in arbre.into_iter().filter(|&n| fs.nodes[n].kind != NodeKind::Dir) {
            fichiers += 1;
            octets += fs.nodes[n].taille_logique() as u64;
        }
    }
    (fichiers != 0).then_some((fichiers, octets))
}

/// Ce qui dit qu'un element n'a pas bouge depuis sa copie.
#[derive(PartialEq, Eq)]
struct Empreinte { noeud: usize, parent: usize, nom: String, version: u64, droits: (u16, u16, u16) }

fn empreinte(fs: &FileSystem, n: usize) -> Empreinte {
    let e = &fs.nodes[n];
    Empreinte { noeud: n, parent: e.parent, nom: e.name_str().into(), version: e.version, droits: (e.mode, e.uid, e.gid) }
}

fn contenu(fs: &FileSystem, n: usize) -> Result<Vec<u8>, Raison> {
    let e = &fs.nodes[n];
    // Le contenu de `/persist` est entier en memoire.
    if backing::is_disk_backed(n) { return Err("contenu-sur-disque"); }
    let mut v = Vec::new();
    v.try_reserve_exact(e.taille_logique()).map_err(|_| "memoire")?;
    if e.creux != 0 {
        v.resize(e.taille_logique(), 0);
        crate::kernel::partage::lit_garde(n, &mut v);
    } else {
        v.extend_from_slice(&e.content);
    }
    Ok(v)
}

/// Le meme contenu est-il deja la-bas ? Ne tient aucun verrou.
fn identique(copie: usize, octets: &[u8]) -> bool {
    match backing::atelier(copie) {
        Some(e) => {
            let mut lu = alloc::vec![0; octets.len()];
            e.octets as usize == octets.len() && atelier::lit_contenu(&e, 0, &mut lu) == octets.len() && lu == octets
        }
        None => fs().nodes[copie].content == octets,
    }
}

/// Une copie en cours : l'original, et ce qu'elle a cree dans le grand volume.
struct Copie { originaux: Vec<Empreinte>, fichiers: Vec<(usize, usize)>, crees: Vec<usize> }

impl Copie {
    /// Rien ne mene encore a ces copies : elles s'en vont.
    fn retire(&self) {
        let mut fs = fs();
        for &n in self.crees.iter().rev() { fs.libere_noeud(n); }
    }

    fn fait(&mut self, depuis: usize, vers: usize) -> Result<(), Raison> {
        self.originaux = {
            let fs = fs();
            fs.arbre(depuis).map_err(|_| "arbre")?.into_iter().map(|n| empreinte(&fs, n)).collect()
        };
        let mut place = BTreeMap::from([(depuis, vers)]);
        for i in 1..self.originaux.len() {
            let (o, chez) = (&self.originaux[i], *place.get(&self.originaux[i].parent).ok_or(CHANGE)?);
            let n = o.noeud;
            let (genre, mtime, octets) = {
                let fs = fs();
                if !fs.nodes[n].used || empreinte(&fs, n) != *o { return Err(CHANGE); }
                let genre = fs.nodes[n].kind;
                if !matches!(genre, NodeKind::Dir | NodeKind::File | NodeKind::Lien) { return Err("genre-inconnu"); }
                (genre, (fs.nodes[n].mtime, fs.nodes[n].mtime_ns), if genre == NodeKind::Dir { Vec::new() } else { contenu(&fs, n)? })
            };
            // Une copie d'avant une coupure ressert ; un autre fichier du meme nom reste.
            let mut nom = o.nom.clone();
            let mut essai = 1;
            let (copie, neuve) = loop {
                let la = fs().find_child(chez, &nom);
                match la {
                    None => {
                        let mut fs = fs();
                        let c = if genre == NodeKind::Dir { fs.mkdir_at(chez, &nom) } else { fs.touch_at(chez, &nom) };
                        break (c.map_err(|_| "creation")?, true);
                    }
                    Some(c) => {
                        let meme_genre = fs().nodes[c].kind == genre;
                        if meme_genre && (genre == NodeKind::Dir || identique(c, &octets)) { break (c, false); }
                    }
                }
                essai += 1;
                if essai > 50 { return Err("noms-pris"); }
                nom = autre_nom(&o.nom, essai);
            };
            if neuve {
                self.crees.push(copie);
                let mut fs = fs();
                match genre {
                    NodeKind::Lien => fs.devient_lien(copie, &octets),
                    NodeKind::File if !fs.write_node_bytes(copie, &octets) => return Err("ecriture"),
                    _ => {}
                }
                let e = &mut fs.nodes[copie];
                (e.mode, e.uid, e.gid) = o.droits;
                (e.mtime, e.mtime_ns) = mtime;
            }
            if genre == NodeKind::Dir { place.insert(n, copie); } else { self.fichiers.push((n, copie)); }
        }
        Ok(())
    }

    /// Sur le disque, et relisible.
    fn verifie(&self) -> Result<(), Raison> {
        atelier::synchronise().map_err(|_| "commit")?;
        for &(n, copie) in &self.fichiers {
            let octets = { let fs = fs(); if !fs.nodes[n].used { return Err(CHANGE); } contenu(&fs, n)? };
            if !identique(copie, &octets) { return Err(CHANGE); }
        }
        Ok(())
    }

    /// Le dossier devient un lien vers sa copie : d'un seul geste, ou pas du tout.
    fn bascule(&self, depuis: usize, nom: &str, vers: &str) -> Result<(), Raison> {
        let mut fs = fs();
        let arbre = fs.arbre(depuis).map_err(|_| CHANGE)?;
        if arbre.len() != self.originaux.len() || arbre.iter().zip(&self.originaux).any(|(&n, o)| empreinte(&fs, n) != *o) { return Err(CHANGE); }
        // Un programme qui le tient ecrirait dans un fichier que plus rien ne nomme.
        if arbre.iter().any(|&n| crate::kernel::partage::etat(n).is_some_and(|(ouverts, projetes, _)| ouverts + projetes != 0)) { return Err(FICHIER_OUVERT); }
        let (ou, compte) = (fs.nodes[depuis].parent, (fs.nodes[depuis].uid, fs.nodes[depuis].gid));
        for &n in arbre.iter().rev() { fs.libere_noeud(n); }
        // Les places viennent d'etre rendues : il y en a une pour le lien.
        let lien = fs.touch_at(ou, nom).map_err(|_| "lien")?;
        fs.devient_lien(lien, vers.as_bytes());
        (fs.nodes[lien].uid, fs.nodes[lien].gid) = compte;
        Ok(())
    }
}

/// `Lettre.txt` devient `Lettre (2).txt`.
fn autre_nom(nom: &str, n: usize) -> String {
    match nom.rsplit_once('.') {
        Some((base, suffixe)) if !base.is_empty() => format!("{base} ({n}).{suffixe}"),
        _ => format!("{nom} ({n})"),
    }
}

fn un_dossier(personnel: &str, nom: &str, dossier: &str) -> Result<usize, Raison> {
    let vers = format!("{}/{dossier}", atelier::RACINE);
    let mut raison = CHANGE;
    for _ in 0..ESSAIS {
        let (depuis, la) = {
            let fs = fs();
            let Some(n) = source(&fs, personnel, nom) else { return Ok(0) };
            (n, fs.resolve(&vers, 0).ok_or("destination")?)
        };
        let mut copie = Copie { originaux: Vec::new(), fichiers: Vec::new(), crees: Vec::new() };
        match copie.fait(depuis, la).and_then(|()| copie.verifie()).and_then(|()| copie.bascule(depuis, nom, &vers)) {
            Ok(()) => return Ok(copie.fichiers.len()),
            Err(r) => { copie.retire(); raison = r; }
        }
        if raison != CHANGE { break; }
        crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(500).max(1));
    }
    Err(raison)
}

fn tout() -> Result<usize, Raison> {
    if !atelier::pret() || !super::persistance::zone_disponible() { return Err("pas-de-grand-volume"); }
    let personnel = dossiers::dossier_personnel();
    dossiers::relie_au_grand_volume();
    let (mut fichiers, mut refus) = (0, None);
    for (nom, dossier) in dossiers::AU_GRAND_VOLUME {
        match un_dossier(&personnel, nom, dossier) {
            Ok(n) => fichiers += n,
            Err(r) => {
                crate::serial_println!("BOUCHAUD_DEMENAGEMENT dossier={} refus={}", nom, r);
                refus = Some(r);
            }
        }
    }
    super::persistance::synchronise().map_err(|_| "persist")?;
    // Les anciennes copies en clair n'ont plus rien a faire a cote d'un volume chiffre.
    if super::chiffrement::actif() && super::persistance::oublie_le_mot_de_passe().is_none() {
        crate::serial_println!("BOUCHAUD_DEMENAGEMENT traces=a-refaire");
    }
    match refus { None => Ok(fichiers), Some(r) => Err(r) }
}

/// Demande par la personne, dans les Reglages. Le travail se fait a cote.
pub fn lance() -> bool {
    if ETAT.swap(EN_COURS, AcqRel) == EN_COURS { return false; }
    let parti = crate::kernel::task::spawn_noyau(fil, "demenagement");
    if !parti { ETAT.store(ECHEC, Release); }
    parti
}

fn fil() -> ! {
    use crate::gui::notifications::{pose, Cible, Icone};
    let debut = crate::kernel::timer::monotonic_ms();
    let fin = tout();
    crate::serial_println!("BOUCHAUD_DEMENAGEMENT fin={} fichiers={} ms={}", fin.err().unwrap_or("ok"), fin.unwrap_or(0),
        crate::kernel::timer::monotonic_ms() - debut);
    match fin {
        Ok(n) => {
            if n != 0 { crate::kernel::historique::note(&format!("{n} fichiers ont rejoint le grand espace"), "Vous, dans les Réglages", "", ""); }
            pose(Icone::Stockage, "Vos fichiers ont plus de place", "Ils sont au même endroit pour vous, avec leurs versions d'avant.", Cible::Aucune);
        }
        Err(r) if r == FICHIER_OUVERT || r == CHANGE =>
            pose(Icone::Alerte, "Un de vos fichiers est encore ouvert", "Fermez-le, puis recommencez. Rien n'a été perdu.", Cible::Aucune),
        Err(_) => pose(Icone::Alerte, "Vos fichiers n'ont pas pu bouger", "Ils sont restés où ils étaient.", Cible::Aucune),
    }
    ETAT.store(match fin { Ok(_) => FAIT, Err(r) if r == FICHIER_OUVERT || r == CHANGE => OUVERT, Err(_) => ECHEC }, Release);
    crate::kernel::task::exit_current(0)
}
