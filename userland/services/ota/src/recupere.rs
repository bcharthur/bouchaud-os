//! BOUCHAUD_RECUPERE_V1 : `bo-ota --recupere LISTE DOSSIER`, pour un composant
//! trop gros pour l'image (le modele de l'Assistant).
//!
//! La liste vient de l'image signee : c'est elle, et non le serveur, qui dit
//! l'empreinte de chaque fichier. Un fichier n'a son nom qu'une fois verifie ;
//! une coupure reprend ou elle s'est arretee. Lignes : `sha256 taille nom url`.
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use bouchaud_tls::sha256::Sha256;

const BLOC: u64 = 16 << 20;
const TENTATIVES: u32 = 5;

struct Fichier<'a> { empreinte: &'a str, taille: u64, nom: &'a str, url: &'a str }

fn lis(texte: &str) -> Option<Vec<Fichier<'_>>> {
    let mut v = Vec::new();
    for l in texte.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut c = l.split_whitespace();
        let f = Fichier { empreinte: c.next()?, taille: c.next()?.parse().ok()?, nom: c.next()?, url: c.next()? };
        let nom_sur = !f.nom.starts_with('.') && f.nom.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if f.empreinte.len() != 64 || f.taille == 0 || !nom_sur || !f.url.starts_with("https://") || c.next().is_some() { return None; }
        v.push(f);
    }
    (!v.is_empty()).then_some(v)
}

fn empreinte(chemin: &Path) -> std::io::Result<String> {
    let mut f = File::open(chemin)?;
    let mut h = Sha256::new();
    let mut b = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 { return Ok(crate::hex(&h.finalize())); }
        h.update(&b[..n]);
    }
}

fn plage(url: &str, de: u64, n: u64) -> Result<Vec<u8>, String> {
    let mut derniere = String::new();
    for essai in 0..TENTATIVES {
        if essai != 0 { crate::dort_s(1 << essai); }
        match crate::web::get_plage(url, n as usize, Some((de, de + n - 1))) {
            Ok(r) if r.statut == 206 && r.corps.len() as u64 == n => return Ok(r.corps),
            Ok(r) => derniere = format!("statut={} octets={}/{}", r.statut, r.corps.len(), n),
            Err(crate::web::Echec::Confiance(l)) => return Err(l),
            Err(e) => derniere = format!("{:?}", e),
        }
        println!("RECUPERE_REPRISE essai={} {}", essai + 1, derniere);
    }
    Err(derniere)
}

fn un(f: &Fichier, dossier: &Path, deja: u64, total: u64) -> Result<(), String> {
    let final_ = dossier.join(f.nom);
    if fs::metadata(&final_).is_ok_and(|m| m.len() == f.taille) { return Ok(()); }
    let partiel = dossier.join(format!("{}.partiel", f.nom));
    let mut fait = fs::metadata(&partiel).map(|m| m.len()).unwrap_or(0);
    if fait > f.taille { let _ = fs::remove_file(&partiel); fait = 0; }
    let mut sortie = OpenOptions::new().create(true).append(true).open(&partiel).map_err(|e| format!("ecriture {}", e))?;
    while fait < f.taille {
        let corps = plage(f.url, fait, BLOC.min(f.taille - fait))?;
        sortie.write_all(&corps).map_err(|e| format!("ecriture {}", e))?;
        fait += corps.len() as u64;
        println!("RECUPERE octets={} total={}", deja + fait, total);
    }
    sortie.sync_all().map_err(|e| format!("ecriture {}", e))?;
    drop(sortie);
    let e = empreinte(&partiel).map_err(|e| format!("lecture {}", e))?;
    if e != f.empreinte {
        let _ = fs::remove_file(&partiel);
        return Err(format!("empreinte_differente nom={}", f.nom));
    }
    fs::rename(&partiel, &final_).map_err(|e| format!("renommage {}", e))
}

/// 0 : tout est la et verifie.
pub fn joue(liste: &str, dossier: &str) -> i32 {
    let texte = fs::read_to_string(liste).unwrap_or_default();
    let Some(fichiers) = lis(&texte) else { println!("RECUPERE_ECHEC raison=liste_illisible"); return 2 };
    let dossier = Path::new(dossier);
    if let Err(e) = fs::create_dir_all(dossier) { println!("RECUPERE_ECHEC raison=dossier {}", e); return 2; }
    let total: u64 = fichiers.iter().map(|f| f.taille).sum();
    let mut deja = 0;
    for f in &fichiers {
        if let Err(e) = un(f, dossier, deja, total) { println!("RECUPERE_ECHEC raison={}", e); return 1; }
        deja += f.taille;
        println!("RECUPERE octets={} total={}", deja, total);
    }
    println!("RECUPERE_OK fichiers={} octets={}", fichiers.len(), total);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_liste_est_stricte() {
        let e = "a".repeat(64);
        let bonne = format!("# liste\n{e} 12 modele-1.gguf https://exemple.org/m\n\n{e} 3 LICENCE https://exemple.org/l\n");
        assert_eq!(lis(&bonne).unwrap().len(), 2);
        for mauvaise in ["", "abc 12 m https://x/", &format!("{e} 0 m https://x/"), &format!("{e} 1 ../m https://x/"),
            &format!("{e} 1 .m https://x/"), &format!("{e} 1 m http://x/"), &format!("{e} 1 m https://x/ y"), &format!("{e} 1 m")] {
            assert!(lis(mauvaise).is_none(), "{mauvaise}");
        }
    }
}
