//! BOUCHAUD_AVANT_V1 -- `/avant` : le grand volume tel qu'il etait.
//!
//! Un dossier par etat garde, nomme par sa date. Il se lit comme n'importe quel
//! dossier et ne se modifie jamais (`security::chemins::fige`) : reprendre un
//! fichier, c'est le copier. Aucune commande n'efface un etat ; il s'en va avec
//! l'age, ou quand la place manque (`atelier_format::avant_a_oublier`).
//!
//! Les noeuds d'un etat ne se creent que lorsqu'on y entre, pour deux dates a la
//! fois : un depot en compte des dizaines de milliers. Leur contenu reste sur le
//! disque, a la place qu'il a toujours eue.

use super::atelier;
use super::atelier_format::Avant;
use super::ramfs::fs;
use crate::kernel::sync::SleepMutex;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

pub const RACINE: &str = "/avant";
const OUVERTS_MAX: usize = 2;

struct Jour { etat: Avant, nom: String, noeud: usize, ouvert: bool }

/// Toujours pris avant le RAMFS, jamais en tenant autre chose que la transaction.
static JOURS: SleepMutex<Vec<Jour>> = SleepMutex::new(Vec::new());

/// « 2026-12-30 23h40 », a l'heure de la personne.
fn nom_de(date: u64) -> String {
    let local = date as i64 + crate::arch::x86_64::fuseau::decalage_paris_s(date as i64);
    let (a, m, j) = crate::arch::x86_64::fuseau::date_de(local.div_euclid(86_400));
    let s = local.rem_euclid(86_400);
    alloc::format!("{a:04}-{m:02}-{j:02} {:02}h{:02}", s / 3600, s / 60 % 60)
}

/// Les etats que garde le disque. Appele par la transaction, avant que la place
/// d'un etat oublie ne serve a autre chose.
pub fn montre(etats: impl Iterator<Item = Avant>) {
    let etats: Vec<Avant> = etats.collect();
    let mut jours = JOURS.lock();
    if jours.len() == etats.len() && jours.iter().zip(&etats).all(|(j, e)| j.etat == *e) { return; }
    let mut systeme = fs();
    jours.retain(|j| {
        let garde = etats.contains(&j.etat);
        if !garde { let _ = systeme.retire_arbre(j.noeud); }
        garde
    });
    let racine = match systeme.resolve(RACINE, 0) {
        Some(i) => i,
        None => match systeme.mkdir_at(0, &RACINE[1..]) { Ok(i) => i, Err(_) => return },
    };
    (systeme.nodes[racine].mode, systeme.nodes[racine].uid, systeme.nodes[racine].gid) = (0o555, 0, 0);
    for etat in etats {
        if jours.iter().any(|j| j.etat == etat) { continue; }
        let base = nom_de(etat.date);
        // L'heure qui se repete en octobre, ou une horloge remise.
        let nom = (1..).map(|n| if n == 1 { base.clone() } else { alloc::format!("{base} ({n})") })
            .find(|n| systeme.find_child(racine, n).is_none()).unwrap_or(base);
        let Ok(noeud) = systeme.mkdir_at(racine, &nom) else { continue };
        let n = &mut systeme.nodes[noeud];
        (n.mode, n.uid, n.gid, n.mtime) = (0o500, 0, 0, etat.date);
        jours.push(Jour { etat, nom, noeud, ouvert: false });
    }
    // Du plus ancien au plus recent : le premier ouvert est le premier referme.
    jours.sort_by_key(|j| j.etat.date);
}

/// Un appel systeme nomme `chemin` : si c'est dans un etat d'avant, ses noeuds
/// existent au retour. Ne pas tenir le RAMFS.
pub fn ouvre(chemin: &str) {
    let Some(reste) = chemin.strip_prefix("/avant/") else { return };
    let nom = reste.split('/').next().unwrap_or("");
    let mut jours = JOURS.lock();
    let Some(i) = jours.iter().position(|j| j.nom == nom && !j.ouvert) else { return };
    if jours.iter().filter(|j| j.ouvert).count() >= OUVERTS_MAX {
        if let Some(j) = jours.iter_mut().find(|j| j.ouvert) {
            referme(j);
        }
    }
    let (etat, noeud) = (jours[i].etat, jours[i].noeud);
    let debut = crate::kernel::timer::monotonic_ms();
    let fait = atelier::table_avant(&etat).ok_or("table").and_then(|t| peuple(noeud, &t));
    match fait {
        Ok(entrees) => {
            jours[i].ouvert = true;
            crate::serial_println!("BOUCHAUD_AVANT_OUVERT jour=\"{}\" entrees={} ms={}", jours[i].nom, entrees,
                crate::kernel::timer::monotonic_ms().saturating_sub(debut));
        }
        Err(raison) => {
            // Jamais un etat a moitie : il passerait pour entier.
            referme(&mut jours[i]);
            crate::serial_println!("BOUCHAUD_AVANT_ILLISIBLE jour=\"{}\" raison={}", jours[i].nom, raison);
        }
    }
}

fn referme(j: &mut Jour) {
    let mut systeme = fs();
    let enfants: Vec<usize> = systeme.enfants(j.noeud).collect();
    for e in enfants { let _ = systeme.retire_arbre(e); }
    systeme.nodes[j.noeud].mtime = j.etat.date;
    j.ouvert = false;
}

fn peuple(racine: usize, entrees: &[super::atelier_format::Entree]) -> Result<usize, &'static str> {
    let mut dossiers: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dates: Vec<(usize, u64, u32)> = Vec::new();
    for e in entrees {
        let (parent, nom) = match e.chemin.rsplit_once('/') {
            Some((p, nom)) => (*dossiers.get(p).ok_or("parent")?, nom),
            None => (racine, e.chemin.as_str()),
        };
        let lien = if super::liens::est_lien(e.mode) { Some(atelier::contenu_avant(&e.contenu).ok_or("lien")?) } else { None };
        let mut systeme = fs();
        let i = if e.dossier { systeme.mkdir_at(parent, nom)? } else { systeme.touch_at(parent, nom)? };
        if let Some(cible) = &lien {
            systeme.devient_lien(i, cible);
        } else if e.contenu.octets != 0 {
            super::backing::register_avant(i, e.contenu);
        }
        let n = &mut systeme.nodes[i];
        (n.mode, n.uid, n.gid) = (e.mode & 0o7777, e.uid, e.gid);
        if e.dossier { dossiers.insert(&e.chemin, i); }
        dates.push((i, e.mtime, e.mtime_ns));
    }
    // En dernier : chaque creation a touche son dossier.
    let mut systeme = fs();
    for (i, s, ns) in dates {
        (systeme.nodes[i].mtime, systeme.nodes[i].mtime_ns) = (s, ns);
    }
    Ok(entrees.len())
}
