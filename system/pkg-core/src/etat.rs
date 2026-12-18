//! Etat d'installation : ce que la bibliotheque sait avoir installe.
//!
//! Persistant (`serialise` / `analyse`), format texte strict. Une ecriture
//! interrompue n'a pas la ligne `fin=` : elle est REFUSEE, jamais lue a moitie ;
//! l'appelant garde alors l'exemplaire precedent (ecriture atomique par
//! renommage, comme le reste de STATE).
//!
//!   bouchaud-paquets-v1
//!   <id>|<version>|<taille>|<explicite 0/1>|<dep1,dep2,...>     (par id croissant)
//!   fin=<nombre de lignes>
use crate::manifeste::{id_valide, Paquet};
use crate::version::Version;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installe {
    pub id: String,
    pub version_texte: String,
    pub version: Version,
    pub taille: u64,
    /// Demande par l'utilisateur (sinon : tiree comme dependance, orpheline si plus requise).
    pub explicite: bool,
    pub dependances: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Etat {
    items: Vec<Installe>,
}

impl Etat {
    pub fn get(&self, id: &str) -> Option<&Installe> {
        self.items.iter().find(|i| i.id == id)
    }
    pub fn tous(&self) -> &[Installe] {
        &self.items
    }
    pub fn taille_totale(&self) -> u64 {
        self.items.iter().map(|i| i.taille).sum()
    }
    /// Installe ou remplace (mise a jour). Une mise a jour garde `explicite`.
    pub fn ajoute(&mut self, p: &Paquet, explicite: bool) {
        let explicite = explicite || self.get(&p.id).map_or(false, |i| i.explicite);
        let nouveau = Installe {
            id: p.id.clone(), version_texte: p.version_texte.clone(), version: p.version.clone(),
            taille: p.taille, explicite, dependances: p.dependances.iter().map(|d| d.id.clone()).collect(),
        };
        match self.items.iter().position(|i| i.id == p.id) {
            Some(k) => self.items[k] = nouveau,
            None => self.items.push(nouveau),
        }
        self.items.sort_by(|a, b| a.id.cmp(&b.id));
    }
    pub fn retire(&mut self, id: &str) -> bool {
        let n = self.items.len();
        self.items.retain(|i| i.id != id);
        self.items.len() != n
    }

    pub fn serialise(&self) -> String {
        let mut s = String::from("bouchaud-paquets-v1\n");
        for i in &self.items {
            let _ = writeln!(s, "{}|{}|{}|{}|{}", i.id, i.version_texte, i.taille, i.explicite as u8, i.dependances.join(","));
        }
        let _ = writeln!(s, "fin={}", self.items.len());
        s
    }

    pub fn analyse(t: &str) -> Option<Etat> {
        let mut l = t.strip_suffix('\n')?.split('\n');
        if l.next()? != "bouchaud-paquets-v1" { return None; }
        let mut items: Vec<Installe> = Vec::new();
        let mut fin = None;
        for ligne in l {
            if let Some(n) = ligne.strip_prefix("fin=") {
                fin = Some(n.parse::<usize>().ok()?);
                continue;
            }
            if fin.is_some() { return None; } // rien apres `fin=`
            let mut c = ligne.split('|');
            let (id, vt, taille, expl, deps) = (c.next()?, c.next()?, c.next()?, c.next()?, c.next()?);
            if c.next().is_some() || !id_valide(id) { return None; }
            if items.last().map_or(false, |p| p.id.as_str() >= id) { return None; }
            let dependances: Vec<String> = if deps.is_empty() { Vec::new() } else {
                let v: Vec<String> = deps.split(',').map(|d| d.to_string()).collect();
                if !v.iter().all(|d| id_valide(d)) { return None; }
                v
            };
            items.push(Installe {
                id: id.to_string(), version_texte: vt.to_string(), version: Version::analyse(vt)?,
                taille: taille.parse().ok()?,
                explicite: match expl { "0" => false, "1" => true, _ => return None },
                dependances,
            });
        }
        if fin? != items.len() { return None; }
        Some(Etat { items })
    }
}
