//! BOUCHAUD_HISTORIQUE_V1 -- tout ce que la machine a change, en un seul endroit :
//! quoi, quand, par qui, pourquoi, et comment revenir.
//!
//! Pur : le noyau note, ce module range, raconte et sait ce qui s'annule. Rien ne
//! quitte la machine.
use alloc::{format, string::String, vec::Vec};
use crate::incident::il_y_a;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fait {
    pub numero: u32,
    /// Secondes depuis 1970, heure universelle ; 0 : horloge absente.
    pub quand_s: i64,
    pub quoi: String,
    /// Qui, et pour quelle raison.
    pub pourquoi: String,
    /// Le reglage touche. Deux gestes de suite sur le meme n'en font qu'un.
    pub cle: String,
    /// Ce qui le defait ; vide : rien ne peut le defaire d'ici.
    pub retour: String,
    pub annule: bool,
}

const MAX: usize = 300;
/// Un curseur qu'on tire change cent fois : c'est un seul geste.
const MEME_GESTE_S: i64 = 20;

#[derive(Default)]
pub struct Historique { faits: Vec<Fait>, dernier: u32 }

/// Ce que le noyau constate.
pub struct Note<'a> { pub quoi: &'a str, pub pourquoi: &'a str, pub cle: &'a str, pub retour: &'a str }

impl Historique {
    pub const fn neuf() -> Self { Self { faits: Vec::new(), dernier: 0 } }

    pub fn note(&mut self, maintenant_s: i64, n: Note) {
        if let Some(f) = self.faits.last_mut() {
            if !n.cle.is_empty() && f.cle == n.cle && !f.annule && f.pourquoi == champ(n.pourquoi) && (0..=MEME_GESTE_S).contains(&(maintenant_s - f.quand_s)) {
                // Le retour reste celui d'avant le geste.
                (f.quoi, f.quand_s) = (champ(n.quoi), maintenant_s);
                return;
            }
        }
        self.dernier += 1;
        self.faits.push(Fait { numero: self.dernier, quand_s: maintenant_s, quoi: champ(n.quoi), pourquoi: champ(n.pourquoi),
            cle: champ(n.cle), retour: champ(n.retour), annule: false });
        let trop = self.faits.len().saturating_sub(MAX);
        self.faits.drain(..trop);
    }

    /// Ce qui defait ce fait, une seule fois. Un reglage change de nouveau depuis
    /// s'annule aussi : c'est la valeur d'avant CE geste que la personne demande.
    pub fn annule(&mut self, numero: u32) -> Option<String> {
        let f = self.faits.iter_mut().find(|f| f.numero == numero && !f.annule && !f.retour.is_empty())?;
        f.annule = true;
        Some(f.retour.clone())
    }

    /// Le retour n'a pas pu se faire : il reste possible.
    pub fn n_a_pas_pu(&mut self, numero: u32) {
        if let Some(f) = self.faits.iter_mut().find(|f| f.numero == numero) { f.annule = false; }
    }

    /// Le fait sur `cle` qu'on vient d'annuler. S'il y en a eu plusieurs, le plus
    /// recent repond pour tous : ils menent au meme reglage.
    pub fn dernier_annule(&self, cle: &str) -> Option<&Fait> { self.recents().find(|f| f.annule && f.cle == cle) }

    pub fn trouve(&self, numero: u32) -> Option<&Fait> { self.faits.iter().find(|f| f.numero == numero) }

    /// Les faits, le plus recent d'abord.
    pub fn recents(&self) -> impl Iterator<Item = &Fait> { self.faits.iter().rev() }

    /// Le dernier fait dont la cle commence ainsi.
    pub fn dernier_de(&self, cle: &str) -> Option<&Fait> { self.recents().find(|f| f.cle.starts_with(cle)) }

    pub fn exporte(&self) -> String {
        self.faits.iter().map(|f| format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", f.numero, f.quand_s, f.annule as u8, f.cle, f.retour, f.quoi, f.pourquoi)).collect()
    }

    /// Ajoute ce que le disque gardait, avant ce qui est arrive depuis.
    pub fn importe(&mut self, texte: &str) {
        let mut lus: Vec<Fait> = texte.lines().filter_map(|l| {
            let mut c = l.split('\t');
            Some(Fait { numero: c.next()?.parse().ok()?, quand_s: c.next()?.parse().ok()?, annule: c.next()? == "1",
                cle: c.next()?.into(), retour: c.next()?.into(), quoi: c.next().filter(|q| !q.is_empty())?.into(), pourquoi: c.next()?.into() })
        }).collect();
        let base = lus.iter().map(|f| f.numero).max().unwrap_or(0);
        lus.extend(self.faits.drain(..).map(|f| Fait { numero: f.numero.saturating_add(base), ..f }));
        lus.drain(..lus.len().saturating_sub(MAX));
        self.dernier = self.dernier.saturating_add(base);
        self.faits = lus;
    }

    /// `historique [mot]`
    pub fn raconte(&self, mot: &str, maintenant_s: i64) -> String {
        let mot = mot.to_lowercase();
        let mut t = String::new();
        for f in self.recents().filter(|f| mot.is_empty() || f.quoi.to_lowercase().contains(&mot) || f.cle.contains(&mot) || f.pourquoi.to_lowercase().contains(&mot)).take(20) {
            t.push_str(&format!("{:>4}  {}, {}.\n      {}.{}\n", f.numero, f.quoi, il_y_a(maintenant_s - f.quand_s), f.pourquoi,
                if f.annule { " Annulé depuis." } else if f.retour.is_empty() { "" } else { " Peut s'annuler." }));
        }
        if t.is_empty() { return if mot.is_empty() { "Rien n'a encore changé.".into() } else { format!("Rien de noté sur « {mot} ».") }; }
        if self.recents().any(|f| !f.annule && !f.retour.is_empty()) { t.push_str("Pour revenir en arrière : historique annule NUMERO\n"); }
        t
    }
}

/// Sans tabulation ni saut de ligne.
fn champ(t: &str) -> String { t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect() }

// --- les reglages, avec des mots ---------------------------------------------------

fn ecran(oui: bool) -> &'static str { if oui { "affiché" } else { "masqué" } }

/// Une ligne « cle=valeur » de la Personnalisation, dite a la personne. `None` :
/// rien ne vaut d'etre raconte.
pub fn dit_choix(cle: &str, avant: &str, apres: &str) -> Option<String> {
    let oui = apres == "1";
    let degre = |mots: [&str; 3]| mots.get(apres.parse::<usize>().unwrap_or(9)).map(|m| String::from(*m));
    Some(match cle {
        "sombre" => if oui { "Apparence sombre" } else { "Apparence claire" }.into(),
        "accent" if apres == "fond" => "La couleur suit le fond d'écran".into(),
        "accent" => "La couleur principale a changé".into(),
        "verre" => format!("Opacité du verre : {avant} → {apres} %"),
        "ombres" => format!("Ombres : {avant} → {apres} %"),
        "coins" => format!("Arrondi des coins : {avant} → {apres} %"),
        "loupe" => format!("Loupe de la barre : {avant} → {apres} %"),
        "flou" => format!("Flou du verre : {}", degre(["léger", "normal", "fort"])?),
        "contour" => format!("Liseré du verre : {}", degre(["aucun", "normal", "marqué"])?),
        "vitesse" => format!("Animations : {}", degre(["posées", "normales", "vives"])?),
        "animations" => format!("Mouvements : {}", degre(["complets", "réduits", "aucun"])?),
        "souple" => format!("Rebond des panneaux : {}", if oui { "oui" } else { "non" }),
        "bond" => format!("Saut des icônes à l'ouverture : {}", if oui { "oui" } else { "non" }),
        "processeur" => format!("Processeur, en haut : {}", ecran(oui)),
        "memoire" => format!("Mémoire, en haut : {}", ecran(oui)),
        "date" => format!("Date, en haut : {}", ecran(oui)),
        "controle" => format!("Widget des réglages rapides : {}", ecran(oui)),
        "calendrier" => format!("Widget du calendrier : {}", ecran(oui)),
        "machine" => format!("Widget de la machine : {}", ecran(oui)),
        "maj" => if oui { "Les applications se mettent à jour seules" } else { "Les applications ne se mettent plus à jour seules" }.into(),
        "barre" => "Les applications de la barre ont changé".into(),
        _ => return None,
    })
}

/// Les lignes « cle=valeur » qui different : (cle, avant, apres).
pub fn differences<'a>(avant: &'a str, apres: &'a str) -> Vec<(&'a str, &'a str, &'a str)> {
    apres.lines().filter_map(|l| l.split_once('=')).filter_map(|(cle, v)| {
        let vieux = avant.lines().filter_map(|l| l.split_once('=')).find(|a| a.0 == cle)?.1;
        (vieux != v).then_some((cle, vieux, v))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume<'a>(quoi: &'a str, retour: &'a str) -> Note<'a> { Note { quoi, pourquoi: "Vous, dans les réglages rapides", cle: "volume", retour } }

    #[test]
    fn un_curseur_tire_est_un_seul_geste_et_garde_la_valeur_d_avant() {
        let mut h = Historique::neuf();
        for (i, v) in [50, 60, 75].iter().enumerate() { h.note(1_000 + i as i64, volume(&format!("Volume : {v} %"), &format!("volume={}", 40 + i * 10))); }
        assert_eq!(h.recents().count(), 1);
        let f = h.recents().next().unwrap();
        assert_eq!((f.quoi.as_str(), f.retour.as_str(), f.numero), ("Volume : 75 %", "volume=40", 1));
        h.note(1_100, volume("Volume : 10 %", "volume=75"));
        assert_eq!(h.recents().count(), 2, "un autre geste, plus tard");
        h.note(1_101, Note { quoi: "Volume : 20 %", pourquoi: "L'Assistant, à votre demande", cle: "volume", retour: "volume=10" });
        assert_eq!(h.recents().count(), 3, "quelqu'un d'autre");
    }

    #[test]
    fn annuler_une_seule_fois_et_seulement_ce_qui_se_defait() {
        let mut h = Historique::neuf();
        h.note(1, volume("Volume : 75 %", "volume=40"));
        h.note(2, Note { quoi: "Bouchaud OS a été mis à jour", pourquoi: "p", cle: "systeme", retour: "" });
        assert_eq!(h.annule(2), None);
        assert_eq!(h.annule(9), None);
        assert_eq!(h.annule(1).as_deref(), Some("volume=40"));
        assert_eq!(h.annule(1), None);
        assert_eq!((h.dernier_annule("volume").map(|f| f.numero), h.dernier_annule("systeme").map(|f| f.numero)), (Some(1), None));
        h.n_a_pas_pu(1);
        assert_eq!(h.annule(1).as_deref(), Some("volume=40"));
        // Annule, le meme reglage ne se confond pas avec le suivant.
        h.note(2, volume("Volume : 40 %", "volume=75"));
        assert_eq!(h.recents().count(), 3);
    }

    #[test]
    fn le_disque_passe_avant_et_les_numeros_restent_uniques() {
        let mut vieux = Historique::neuf();
        for i in 0..400 { vieux.note(i * 100, Note { quoi: &format!("fait\t{i}\n"), pourquoi: "parce\tque", cle: "", retour: "" }); }
        let texte = vieux.exporte();
        assert_eq!(texte.lines().count(), MAX);
        let mut h = Historique::neuf();
        h.note(99_999, volume("Volume : 75 %", "volume=40"));
        h.importe(&format!("{texte}pas une ligne\n1\t2\n"));
        assert_eq!(h.recents().count(), MAX);
        assert_eq!(h.recents().next().unwrap().numero, 401);
        h.note(100_500, volume("Volume : 10 %", "volume=75"));
        let mut n: Vec<u32> = h.recents().map(|f| f.numero).collect();
        n.dedup();
        assert_eq!((n.len(), n[0]), (MAX, 402));
        assert_eq!(h.trouve(400).unwrap().quoi, "fait 399 ");
    }

    #[test]
    fn il_raconte_et_retrouve_par_mot() {
        let mut h = Historique::neuf();
        assert_eq!(h.raconte("", 0), "Rien n'a encore changé.");
        h.note(100, Note { quoi: "Apparence sombre", pourquoi: "Vous, dans les Réglages", cle: "perso.sombre", retour: "perso:sombre=0" });
        h.note(200, Note { quoi: "Carnet s'est arrêtée", pourquoi: "La machine n'avait plus assez de mémoire", cle: "incident", retour: "" });
        let t = h.raconte("", 3_900);
        assert!(t.contains("   1  Apparence sombre, il y a 1 heure.\n      Vous, dans les Réglages. Peut s'annuler."), "{t}");
        assert!(t.find("Carnet").unwrap() < t.find("Apparence").unwrap());
        assert!(!h.raconte("SOMBRE", 3_900).contains("Carnet"));
        assert_eq!(h.raconte("bluetooth", 0), "Rien de noté sur « bluetooth ».");
        assert_eq!(h.dernier_de("perso.").unwrap().numero, 1);
    }

    #[test]
    fn les_choix_se_disent_avec_des_mots() {
        let d = differences("sombre=0\nverre=62\nbarre=1,2\n", "sombre=1\nverre=62\nbarre=1\n");
        assert_eq!(d, [("sombre", "0", "1"), ("barre", "1,2", "1")]);
        assert_eq!(dit_choix("sombre", "0", "1").unwrap(), "Apparence sombre");
        assert_eq!(dit_choix("verre", "62", "80").unwrap(), "Opacité du verre : 62 → 80 %");
        assert_eq!(dit_choix("flou", "1", "7"), None);
        assert_eq!(dit_choix("inconnu", "1", "0"), None);
    }
}
