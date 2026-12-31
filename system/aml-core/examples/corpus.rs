//! `cargo run --release --example corpus -- DOSSIER [MOT]` : charge les tables de vrais PC (sortie d'`acpidump`,
//! <https://github.com/linuxhw/ACPI>) et compte ce que l'interprete en tire. Les tables restent hors du depot.
use bouchaud_aml_core::{batterie::Mesure, ressources::{self, Ressource}, Chemin, Espace, Machine, Materiel, Valeur};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Une machine sans rien derriere : ce qu'on y ecrit se relit, le reste rend `repos`.
struct Vide { repos: u64, garde: HashMap<(u8, u64), u8>, us: u64 }

fn rang(e: Espace) -> u8 { match e { Espace::Memoire => 0, Espace::Ports => 1, Espace::Pci => 2, Espace::Embarque => 3, Espace::Cmos => 4, Espace::Autre(n) => 5 + n % 200 } }

impl Materiel for Vide {
    fn lit(&mut self, e: Espace, a: u64, n: u8) -> Option<u64> {
        Some((0..n as u64).rev().fold(0, |v, i| v << 8 | *self.garde.get(&(rang(e), a.wrapping_add(i))).unwrap_or(&(self.repos as u8)) as u64))
    }
    fn ecrit(&mut self, e: Espace, a: u64, n: u8, v: u64) -> bool {
        for i in 0..n as u64 { self.garde.insert((rang(e), a.wrapping_add(i)), (v >> (8 * i)) as u8); }
        true
    }
    fn dort(&mut self, us: u64) { self.us += us; }
    fn horloge(&mut self) -> u64 { self.us += 1; self.us * 10 }
}

/// (nom, octets) de chaque table du releve.
fn tables(t: &str) -> Vec<(String, Vec<u8>)> {
    let mut o: Vec<(String, Vec<u8>)> = vec![];
    for l in t.lines() {
        if let Some((n, _)) = l.split_once(" @ 0x") { o.push((n.trim().into(), vec![])); continue; }
        let (Some((_, reste)), Some(d)) = (l.split_once(": "), o.last_mut()) else { continue };
        if !l.starts_with(' ') { continue; }
        d.1.extend(reste.as_bytes().chunks(3).take(16).map_while(|c| u8::from_str_radix(std::str::from_utf8(c.get(..2)?).ok()?, 16).ok()));
    }
    o
}

fn fichiers(d: &Path, o: &mut Vec<PathBuf>) {
    let mut e: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).collect();
    e.sort();
    for p in e { if p.is_dir() { fichiers(&p, o) } else { o.push(p) } }
}

/// Un logement de batterie que le fabricant a laisse vide n'a pas de fiche.
fn garni(m: &Machine<Vide>, b: &Chemin) -> bool { m.existe(&b.plus("_BST")) }

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut liste = vec![];
    fichiers(Path::new(&a[1]), &mut liste);
    let mot = a.get(2).cloned().unwrap_or_default();
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let mut fautes: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for f in liste.iter().filter(|f| f.to_string_lossy().contains(&mot)) {
        let texte = String::from_utf8_lossy(&std::fs::read(f).unwrap()).into_owned();
        let ici = f.strip_prefix(&a[1]).unwrap().display().to_string();
        let mut compte = |k: &str| *n.entry(k.into()).or_default() += 1;
        let mut faute = |k: String| { let e = fautes.entry(k).or_insert((0, ici.clone())); e.0 += 1; };
        let mut t = tables(&texte);
        t.retain(|(n, _)| n == "DSDT" || n == "SSDT");
        t.sort_by_key(|(n, _)| n != "DSDT");
        if t.first().is_none_or(|t| t.0 != "DSDT") { compte("sans DSDT"); continue; }
        compte("machines");
        for repos in [0u64, 0xFF, 0x11] {
            let mut m = Machine::neuve(Vide { repos, garde: HashMap::new(), us: 0 });
            let mut entiere = true;
            for (n, o) in &t { if let Err(e) = m.charge(o) { entiere = false; if repos == 0 { faute(format!("table {n} {e:?} {}", if e == bouchaud_aml_core::Erreur::Absent { m.manque.clone() } else { String::new() })); } } }
            if repos == 0 && entiere { compte("toutes les tables lues"); }
            m.demarre();
            let app = m.appareils();
            let trouve = |m: &mut Machine<Vide>, id: &str| app.iter().filter(|a| m.porte(a, id)).cloned().collect::<Vec<Chemin>>();
            let (bat, capot, pave) = (trouve(&mut m, "PNP0C0A"), trouve(&mut m, "PNP0C0D"), trouve(&mut m, "PNP0C50"));
            let dit = format!("[{repos:#04x}]");
            if repos == 0 {
                if bat.iter().any(|b| garni(&m, b)) { compte("avec batterie"); }
                if !capot.is_empty() { compte("avec capot"); }
                if !pave.is_empty() { compte("avec pave I2C"); }
            }
            let mut lue = true;
            let garnies: Vec<Chemin> = bat.iter().filter(|b| garni(&m, b)).cloned().collect();
            // Comme le noyau : une batterie que `_STA` dit absente ne se lit pas.
            let garnies: Vec<Chemin> = garnies.into_iter().filter(|b| !m.existe(&b.plus("_STA")) || m.evalue(&b.plus("_STA"), &[]).map_or(true, |v| v.entier().is_none_or(|v| v & 0x10 != 0))).collect();
            if !garnies.is_empty() { compte(&format!("batterie presente {dit}")); }
            for b in &garnies {
                let fiche = if m.existe(&b.plus("_BIX")) { "_BIX" } else { "_BIF" };
                let (v, e) = (m.evalue(&b.plus(fiche), &[]), m.evalue(&b.plus("_BST"), &[]));
                for (q, r) in [(fiche, &v), ("_BST", &e), ("_STA", &m.evalue(&b.plus("_STA"), &[]))] {
                    match r { Err(e) => { lue = false; faute(format!("{q} {e:?} {} {dit}", if *e == bouchaud_aml_core::Erreur::Absent { m.manque.clone() } else { String::new() })) } Ok(Valeur::Rien) => { lue = false; faute(format!("{q} vide {dit}")) } _ => {} }
                }
                if let (Ok(v), Ok(e)) = (&v, &e) { let _ = Mesure::lis(v, fiche == "_BIX", e); }
            }
            if !garnies.is_empty() && lue { compte(&format!("batterie lue {dit}")); }
            for c in capot.iter().filter(|c| m.existe(&c.plus("_LID"))).cloned().collect::<Vec<_>>() { if let Err(e) = m.evalue(&c.plus("_LID"), &[]) { faute(format!("_LID {e:?} {dit}")); } }
            for p in &pave {
                match m.evalue(&p.plus("_CRS"), &[]) {
                    Err(e) => faute(format!("_CRS pave {e:?} {dit}")),
                    Ok(v) => if repos == 0 && v.brut().is_some_and(|b| ressources::lis(&b).iter().any(|r| matches!(r, Ressource::I2c { .. }))) { compte("pave avec adresse I2C") },
                }
            }
        }
    }
    for (k, v) in &n { println!("{v:6} {k}"); }
    println!("--- fautes");
    let mut f: Vec<_> = fautes.into_iter().collect();
    f.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
    for (k, (v, ou)) in f.into_iter().take(60) { println!("{v:6} {k}   ex: {ou}"); }
}
