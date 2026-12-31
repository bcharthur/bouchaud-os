//! BOUCHAUD_POURQUOI_V1 -- « pourquoi ce fichier a-t-il change ? » et « qui a
//! utilise Internet hier ? ».
//!
//! Pur : le noyau constate, ce module range et raconte. Rien ne quitte la machine.
use alloc::{format, string::{String, ToString}, vec::Vec};
use crate::incident::il_y_a;

/// Un nom venu d'un programme : ni tabulation, ni saut de ligne.
fn champ(t: &str) -> String { t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect() }

/// Le programme, comme la personne le connait. `None` : le systeme lui-meme.
pub fn qui(image: &str) -> Option<String> {
    let nom = image.rsplit('/').next().unwrap_or(image);
    if let Some(n) = nom.strip_suffix(".bo") { return Some(n.into()); }
    Some(match nom {
        "fichiers-gui" => "Fichiers",
        "notes-gui" => "Notes",
        "commande" | "commande-gui" | "outils" | "sh" | "bash" => "Le Terminal",
        "desktop" => "Le bureau",
        "bluetoothd" => "Le Bluetooth",
        "bo-ota" => "Les mises à jour",
        "bo-ia" | "assistant-gui" => "L'Assistant",
        "widget-radios" | "visuels-widgets" => "La météo du bureau",
        n if navigateur(n) => "Le navigateur",
        "" | "atelier-durable" | "ecriture-differee" | "init" | "console" => return None,
        n => return Some(n.trim_end_matches("-gui").into()),
    }.into())
}

/// Ce qu'une personne lit sur le Web ne s'inscrit pas : son navigateur n'est
/// compte qu'en entier.
pub fn navigateur(nom: &str) -> bool {
    ["ladybird", "webcontent", "requestserver", "navigateur"].iter().any(|n| nom.to_ascii_lowercase().starts_with(n))
}

// --- Les fichiers -----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct Trace { chemin: String, qui: String, depuis_s: i64, quand_s: i64, fois: u32 }

/// Qui a modifie chaque document en dernier.
#[derive(Default)]
pub struct Auteurs(Vec<Trace>);

const TRACES_MAX: usize = 1_000;

impl Auteurs {
    pub const fn neufs() -> Self { Self(Vec::new()) }

    pub fn note(&mut self, chemin: &str, qui: &str, maintenant_s: i64) {
        let chemin = champ(chemin);
        let i = self.0.iter().position(|t| t.chemin == chemin);
        let mut t = i.map(|i| self.0.remove(i)).filter(|t| t.qui == qui)
            .unwrap_or(Trace { chemin, qui: champ(qui), depuis_s: maintenant_s, quand_s: maintenant_s, fois: 0 });
        (t.quand_s, t.fois) = (maintenant_s, t.fois + 1);
        self.0.push(t);
        let trop = self.0.len().saturating_sub(TRACES_MAX);
        self.0.drain(..trop);
    }

    pub fn exporte(&self) -> String {
        self.0.iter().map(|t| format!("{}\t{}\t{}\t{}\t{}\n", t.quand_s, t.depuis_s, t.fois, t.qui, t.chemin)).collect()
    }

    /// Ce que le disque gardait passe avant ce qui est arrive depuis.
    pub fn importe(&mut self, texte: &str) {
        let recents = core::mem::take(&mut self.0);
        self.0 = texte.lines().filter_map(|l| {
            let mut c = l.splitn(5, '\t');
            Some(Trace { quand_s: c.next()?.parse().ok()?, depuis_s: c.next()?.parse().ok()?, fois: c.next()?.parse().ok()?, qui: c.next()?.into(), chemin: c.next()?.into() })
        }).filter(|t| !recents.iter().any(|r| r.chemin == t.chemin)).collect();
        self.0.extend(recents);
    }

    pub fn oublie(&mut self, qui: &str) { self.0.retain(|t| t.qui != qui); }

    /// `None` : rien de note sur ce fichier.
    pub fn raconte(&self, chemin: &str, maintenant_s: i64) -> Option<String> {
        let t = self.0.iter().rev().find(|t| t.chemin == chemin)?;
        let fois = if t.fois > 1 && t.quand_s - t.depuis_s >= 60 { format!(" C'est sa {}e écriture, la première {}.", t.fois, il_y_a(maintenant_s - t.depuis_s)) } else { String::new() };
        Some(format!("{} l'a modifié {}.{fois}", t.qui, il_y_a(maintenant_s - t.quand_s)))
    }

    /// Les derniers documents touches, le plus recent d'abord.
    pub fn recents(&self, maintenant_s: i64) -> String {
        self.0.iter().rev().take(15).map(|t| format!("  {} : {}, {}\n", t.chemin, t.qui, il_y_a(maintenant_s - t.quand_s))).collect()
    }

    /// Pour les Reglages : `document=nom<TAB>programme<TAB>quand`.
    pub fn lignes(&self, maintenant_s: i64) -> String {
        self.0.iter().rev().take(5).map(|t| format!("document={}\t{}\t{}\n", t.chemin.rsplit('/').next().unwrap_or(""), t.qui, il_y_a(maintenant_s - t.quand_s))).collect()
    }
}

// --- Internet ---------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct Usage { jour: i64, qui: String, ou: String, recus: u64, emis: u64, quand_s: i64 }

/// Ce que chaque programme a echange, par jour et par destination.
#[derive(Default)]
pub struct Internet(Vec<Usage>);

const JOURS_GARDES: i64 = 30;
const USAGES_MAX: usize = 1_000;

impl Internet {
    pub const fn neuf() -> Self { Self(Vec::new()) }

    /// `jour` : le numero du jour LOCAL.
    pub fn ajoute(&mut self, jour: i64, qui: &str, ou: &str, recus: u64, emis: u64, maintenant_s: i64) {
        let (qui, ou) = (champ(qui), if qui == "Le navigateur" { String::new() } else { champ(ou) });
        match self.0.iter_mut().find(|u| u.jour == jour && u.qui == qui && u.ou == ou) {
            Some(u) => (u.recus, u.emis, u.quand_s) = (u.recus.saturating_add(recus), u.emis.saturating_add(emis), maintenant_s),
            None => self.0.push(Usage { jour, qui, ou, recus, emis, quand_s: maintenant_s }),
        }
        self.0.retain(|u| u.jour > jour - JOURS_GARDES);
        let trop = self.0.len().saturating_sub(USAGES_MAX);
        self.0.drain(..trop);
    }

    pub fn oublie(&mut self, qui: &str) { self.0.retain(|u| u.qui != qui); }

    pub fn exporte(&self) -> String {
        self.0.iter().map(|u| format!("{}\t{}\t{}\t{}\t{}\t{}\n", u.jour, u.recus, u.emis, u.quand_s, u.qui, u.ou)).collect()
    }

    pub fn importe(&mut self, texte: &str) {
        let recents = core::mem::take(&mut self.0);
        self.0 = texte.lines().filter_map(|l| {
            let mut c = l.split('\t');
            Some(Usage { jour: c.next()?.parse().ok()?, recus: c.next()?.parse().ok()?, emis: c.next()?.parse().ok()?, quand_s: c.next()?.parse().ok()?, qui: c.next()?.into(), ou: c.next()?.into() })
        }).collect();
        for u in recents { self.ajoute(u.jour, &u.qui, &u.ou, u.recus, u.emis, u.quand_s); }
    }

    /// Un jour, du plus gourmand au moins gourmand : (programme, recus, emis, ou).
    fn jour(&self, jour: i64) -> Vec<(&str, u64, u64, Vec<&str>)> {
        let mut usages: Vec<&Usage> = self.0.iter().filter(|u| u.jour == jour).collect();
        usages.sort_by_key(|u| core::cmp::Reverse(u.recus + u.emis));
        let mut noms: Vec<(&str, u64, u64, Vec<&str>)> = Vec::new();
        for u in usages {
            let i = noms.iter().position(|n| n.0 == u.qui).unwrap_or_else(|| { noms.push((&u.qui, 0, 0, Vec::new())); noms.len() - 1 });
            (noms[i].1, noms[i].2) = (noms[i].1 + u.recus, noms[i].2 + u.emis);
            if !u.ou.is_empty() { noms[i].3.push(&u.ou); }
        }
        noms.sort_by_key(|n| core::cmp::Reverse(n.1 + n.2));
        noms
    }

    pub fn raconte(&self, jour: i64, nom_du_jour: &str) -> String {
        let noms = self.jour(jour);
        if noms.is_empty() { return format!("{nom_du_jour}, aucun programme n'a utilisé Internet.\n"); }
        let mut t = format!("{nom_du_jour}, {} :\n", if noms.len() == 1 { "un programme a utilisé Internet".to_string() } else { format!("{} programmes ont utilisé Internet", noms.len()) });
        for (qui, recus, emis, ou) in noms {
            t.push_str(&format!("  {qui} : {} reçus, {} envoyés\n", octets(recus), octets(emis)));
            for o in ou.iter().take(4) { t.push_str(&format!("      {o}\n")); }
            if ou.len() > 4 { t.push_str(&format!("      et {} autres adresses\n", ou.len() - 4)); }
            if qui == "Le navigateur" { t.push_str("      les sites visités ne sont pas retenus\n"); }
        }
        t
    }

    /// Pour les Reglages : `internet=JOURS<TAB>programme<TAB>volume<TAB>ou`,
    /// aujourd'hui (0) puis hier (1).
    pub fn lignes(&self, aujourd_hui: i64) -> String {
        (0..2).flat_map(|d| self.jour(aujourd_hui - d).into_iter().take(8).map(move |(qui, recus, emis, ou)| {
            let ou = match ou.len() { 0 if qui == "Le navigateur" => "Les sites visités ne sont pas retenus".into(), n if n > 2 => format!("{}, {} et {} autres", ou[0], ou[1], n - 2), _ => ou.join(", ") };
            format!("internet={d}\t{qui}\t{}\t{ou}\n", octets(recus + emis))
        })).collect()
    }
}

fn octets(n: u64) -> String {
    match n {
        0..=999 => format!("{n} o"),
        1_000..=999_999 => format!("{} Ko", n / 1_000),
        1_000_000..=999_999_999 => format!("{},{} Mo", n / 1_000_000, n % 1_000_000 / 100_000),
        _ => format!("{},{} Go", n / 1_000_000_000, n % 1_000_000_000 / 100_000_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_dernier_auteur_repond_du_fichier() {
        let mut a = Auteurs::neufs();
        a.note("/home/lettre.txt", "Notes", 1_000);
        a.note("/home/lettre.txt", "Notes", 1_300);
        assert_eq!(a.raconte("/home/lettre.txt", 1_420).unwrap(), "Notes l'a modifié il y a 2 minutes. C'est sa 2e écriture, la première il y a 7 minutes.");
        a.note("/home/lettre.txt", "Carnet", 1_400);
        assert!(a.raconte("/home/lettre.txt", 1_420).unwrap().starts_with("Carnet l'a modifié"));
        assert_eq!(a.lignes(1_420), "document=lettre.txt\tCarnet\tà l'instant\n");
        assert_eq!(a.raconte("/home/autre.txt", 1_420), None);
        let mut b = Auteurs::neufs();
        b.note("/home/lettre.txt", "Notes", 2_000);
        b.importe(&a.exporte());
        assert!(b.raconte("/home/lettre.txt", 2_000).unwrap().starts_with("Notes"), "le disque ne recouvre pas le present");
        assert_eq!(b.0.len(), 1);
    }

    #[test]
    fn les_traces_restent_bornees() {
        let mut a = Auteurs::neufs();
        for i in 0..1_500 { a.note(&format!("/home/{i}"), "Notes", i); }
        assert_eq!((a.0.len(), a.raconte("/home/0", 2_000)), (TRACES_MAX, None));
    }

    #[test]
    fn internet_se_raconte_par_jour_et_par_programme() {
        let mut i = Internet::neuf();
        i.ajoute(10, "Météo", "api.exemple.org", 12_000, 900, 5);
        i.ajoute(10, "Météo", "api.exemple.org", 1_000, 100, 6);
        i.ajoute(11, "Le navigateur", "un-site-prive.example", 2_500_000, 9_000, 7);
        assert_eq!(i.raconte(10, "Hier"), "Hier, un programme a utilisé Internet :\n  Météo : 13 Ko reçus, 1 Ko envoyés\n      api.exemple.org\n");
        assert_eq!(i.lignes(11), "internet=0\tLe navigateur\t2,5 Mo\tLes sites visités ne sont pas retenus\ninternet=1\tMétéo\t14 Ko\tapi.exemple.org\n");
        let t = i.raconte(11, "Aujourd'hui");
        assert!(t.contains("2,5 Mo") && !t.contains("un-site-prive") && !i.exporte().contains("un-site-prive"), "{t}");
        let mut j = Internet::neuf();
        j.ajoute(11, "Le navigateur", "", 500_000, 0, 8);
        j.importe(&i.exporte());
        assert!(j.raconte(11, "Aujourd'hui").contains("3,0 Mo"));
        j.ajoute(41, "Météo", "x", 1, 1, 9);
        assert!(j.raconte(10, "Ce jour-là").contains("aucun programme"), "trente jours, pas plus");
    }

    #[test]
    fn les_programmes_ont_un_nom() {
        assert_eq!(qui("/home/atelier/Applications/Mes courses.bo").as_deref(), Some("Mes courses"));
        assert_eq!(qui("/bin/fichiers-gui").as_deref(), Some("Fichiers"));
        assert_eq!(qui("/opt/ladybird/libexec/RequestServer").as_deref(), Some("Le navigateur"));
        assert_eq!(qui("ecriture-differee"), None);
    }
}
