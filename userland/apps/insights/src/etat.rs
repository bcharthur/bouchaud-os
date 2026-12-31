//! Ce que la fenetre montre, et les gestes. Rien ici ne dessine.

use crate::services::registre::{pire_de, Entree, Id, SERVICES_MAX};
use crate::services::texte::{self, Systeme};
use crate::services::vue::{self, Ligne, Replies, RACINES};
use bo::{touche, Boite};

pub const BARRE_H: i32 = 46;
pub const RESUME_H: i32 = 34;
pub const ENTETE_H: i32 = 24;
pub const LIGNE_H: i32 = 22;
pub const DETAIL_L: i32 = 340;
pub const DETAIL_H: i32 = 176;
/// En dessous, le detail passe en bas : il amputerait l'arbre.
const LARGEUR_DETAIL_A_DROITE: i32 = 1100;
pub const HAUT: i32 = BARRE_H + RESUME_H + ENTETE_H;

#[derive(Debug, PartialEq)]
pub enum Geste {
    Navigateur { demarre: bool },
}

pub struct Etat {
    pub systeme: Systeme,
    pub entrees: Vec<Entree>,
    pub lignes: Vec<Ligne>,
    replies: Replies,
    /// Pose une seule fois, sur une topologie CONNUE.
    initialise: bool,
    pub defil: usize,
    /// Un identifiant, pas un rang : le rang designe une autre ligne des qu'un
    /// groupe s'ouvre au-dessus.
    pub selection: Id,
    pub survol: (i32, i32),
    /// Le dernier releve n'a pas pu etre lu.
    pub muet: bool,
    hauteur: i32,
}

/// Ou va le detail, et ce qui reste a l'arbre : `(arbre, detail)`.
pub fn partage((l, h): (i32, i32)) -> (Boite, Boite) {
    if l >= LARGEUR_DETAIL_A_DROITE {
        (Boite::neuve(0, 0, l - DETAIL_L, h), Boite::neuve(l - DETAIL_L, 0, DETAIL_L, h))
    } else {
        let bas = (h - DETAIL_H).max(HAUT + LIGNE_H);
        (Boite::neuve(0, 0, l, bas), Boite::neuve(0, bas, l, h - bas))
    }
}

pub fn visibles(arbre: Boite) -> usize { ((arbre.h - HAUT) / LIGNE_H).max(1) as usize }

pub fn bouton(arbre: Boite) -> Boite { Boite::neuve(arbre.w - 172, 8, 160, 30) }

/// L'action que la ligne choisie propose. Rien de choisi, ou une ligne qui ne
/// concerne pas le navigateur : pas de bouton.
pub fn action_de(id: &str, navigateur: u64) -> Option<(&'static str, bool)> {
    if !id.starts_with("browser") {
        return None;
    }
    Some(if navigateur == 0 { ("Démarrer Nautile", true) } else { ("Arrêter Nautile", false) })
}

impl Etat {
    pub fn neuf() -> Etat {
        Etat {
            systeme: Systeme::default(), entrees: Vec::new(), lignes: Vec::new(), replies: Replies::neuf(),
            initialise: false, defil: 0, selection: Id::vide(), survol: (-1, -1), muet: false, hauteur: 0,
        }
    }

    pub fn nombre(&self) -> usize { self.entrees.len() }

    pub fn releve(&mut self) {
        match std::fs::read("/proc/bouchaud/services").ok().as_deref().and_then(|o| texte::lis(&String::from_utf8_lossy(o))) {
            Some((systeme, entrees)) => self.recoit(systeme, entrees),
            // Le dernier instantane reste, et la fenetre dit qu'il est vieux.
            None => self.muet = true,
        }
    }

    pub fn recoit(&mut self, systeme: Systeme, entrees: Vec<Entree>) {
        self.muet = false;
        self.systeme = systeme;
        self.entrees = entrees;
        // LE PANNEAU NE S'OUVRE PAS VIDE : d'abord ce qui va le plus mal.
        if self.selection.est_vide() && !self.entrees.is_empty() {
            self.selection = pire_de(&self.entrees).map_or(Id::depuis(RACINES[0]), |e| e.id);
        }
        self.aplatis();
    }

    fn aplatis(&mut self) {
        self.lignes.resize(SERVICES_MAX, Ligne::vide());
        let n = vue::lignes(&self.entrees, &self.replies, &mut self.lignes);
        self.lignes.truncate(n);
        self.defile(0);
    }

    /// La fenetre a cette taille.
    pub fn prepare(&mut self, taille: (i32, i32)) {
        let arbre = partage(taille).0;
        let change = arbre.h != self.hauteur;
        self.hauteur = arbre.h;
        if !self.initialise && !self.entrees.is_empty() {
            self.initialise = true;
            vue::repli_par_defaut(&self.entrees, &mut self.replies, visibles(arbre));
            self.aplatis();
        } else if change {
            self.defile(0);
        }
    }

    fn fenetre(&self) -> usize { visibles(Boite::neuve(0, 0, 0, self.hauteur)) }

    pub fn defile(&mut self, de: i32) {
        let bout = self.lignes.len().saturating_sub(self.fenetre()) as i32;
        self.defil = (self.defil as i32 + de).clamp(0, bout) as usize;
    }

    fn rang(&self) -> Option<usize> {
        self.lignes.iter().position(|l| l.entree.id.egale(self.selection.texte()))
    }

    fn choisis(&mut self, rang: usize) {
        let Some(l) = self.lignes.get(rang.min(self.lignes.len().saturating_sub(1))) else { return };
        self.selection = l.entree.id;
        let (rang, n) = (rang.min(self.lignes.len() - 1), self.fenetre());
        self.defil = self.defil.clamp((rang + 1).saturating_sub(n), rang);
    }

    pub fn clic(&mut self, taille: (i32, i32), x: i32, y: i32) -> Option<Geste> {
        let arbre = partage(taille).0;
        if bouton(arbre).contient(x, y) {
            let (_, demarre) = action_de(self.selection.texte(), self.systeme.navigateur)?;
            return Some(Geste::Navigateur { demarre });
        }
        if !arbre.contient(x, y) || y < HAUT { return None; }
        let vu = ((y - HAUT) / LIGNE_H) as usize;
        if vu >= self.fenetre() { return None; }
        let l = *self.lignes.get(self.defil + vu)?;
        self.selection = l.entree.id;
        // Le chevron plie ; ailleurs on choisit seulement. Un arbre qui se
        // referme des qu'on veut lire une ligne est intenable.
        if l.a_des_enfants && x < 24 + l.profondeur as i32 * 14 {
            self.replies.bascule(l.entree.id.texte());
            self.aplatis();
        }
        None
    }

    pub fn touche(&mut self, code: u32) {
        let page = self.fenetre();
        let ici = self.rang();
        match code {
            touche::HAUT => self.choisis(ici.map_or(0, |r| r.saturating_sub(1))),
            touche::BAS => self.choisis(ici.map_or(0, |r| r + 1)),
            touche::PAGE_HAUT => self.choisis(ici.map_or(0, |r| r.saturating_sub(page))),
            touche::PAGE_BAS => self.choisis(ici.map_or(0, |r| r + page)),
            touche::DEBUT => self.choisis(0),
            touche::FIN => self.choisis(usize::MAX),
            touche::GAUCHE | touche::DROITE => {
                let Some(l) = ici.map(|r| self.lignes[r]) else { return };
                if l.a_des_enfants && l.deploye == (code == touche::GAUCHE) {
                    self.replies.bascule(l.entree.id.texte());
                    self.aplatis();
                } else if code == touche::GAUCHE {
                    // Deja replie, ou une feuille : le parent.
                    let parent = l.entree.parent;
                    if let Some(r) = self.lignes.iter().position(|l| l.entree.id.egale(parent.texte())) { self.choisis(r) }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::registre::{declare_topologie, Etat as Sante, Registre};

    fn etat(change: impl FnOnce(&mut Registre)) -> Etat {
        let mut r = Registre::neuf();
        assert_eq!(declare_topologie(&mut r), 0);
        change(&mut r);
        let recu = texte::ecris(r.entrees(), &Systeme { navigateur: 7, ..Systeme::default() });
        let (s, entrees) = texte::lis(&recu).unwrap();
        let mut e = Etat::neuf();
        e.recoit(s, entrees);
        e.prepare((1040, 660));
        e
    }

    #[test]
    fn les_trois_racines_sont_la_et_le_pire_est_choisi() {
        let e = etat(|r| { r.etat("net.dns", Sante::Panne, 5); });
        for racine in RACINES { assert!(e.lignes.iter().any(|l| l.entree.id.egale(racine)), "{racine}"); }
        assert_eq!(e.selection.texte(), "net.dns");
        assert_eq!(etat(|_| {}).selection.texte(), RACINES[0]);
    }

    #[test]
    fn l_action_suit_la_ligne_choisie() {
        let mut e = etat(|_| {});
        let taille = (1040, 660);
        let b = bouton(partage(taille).0);
        assert_eq!(e.clic(taille, b.x + 5, b.y + 5), None, "le systeme ne se demarre pas d'ici");
        e.selection = Id::depuis("browser");
        assert_eq!(e.clic(taille, b.x + 5, b.y + 5), Some(Geste::Navigateur { demarre: false }));
        e.systeme.navigateur = 0;
        assert_eq!(e.clic(taille, b.x + 5, b.y + 5), Some(Geste::Navigateur { demarre: true }));
    }

    #[test]
    fn le_chevron_plie_et_la_ligne_ne_fait_que_choisir() {
        let mut e = etat(|_| {});
        let taille = (1040, 660);
        let r = e.lignes.iter().position(|l| l.a_des_enfants && l.deploye).unwrap();
        let (id, avant, y) = (e.lignes[r].entree.id, e.lignes.len(), HAUT + r as i32 * LIGNE_H + 4);
        e.clic(taille, 300, y);
        assert_eq!((e.selection.texte(), e.lignes.len()), (id.texte(), avant));
        e.clic(taille, 10, y);
        assert!(e.lignes.len() < avant);
        e.touche(touche::DROITE);
        assert_eq!(e.lignes.len(), avant);
    }

    #[test]
    fn la_ligne_choisie_au_clavier_reste_visible() {
        let mut e = etat(|_| {});
        e.prepare((800, 420));
        e.touche(touche::FIN);
        let n = e.fenetre();
        assert_eq!(e.rang(), Some(e.lignes.len() - 1));
        assert_eq!(e.defil, e.lignes.len().saturating_sub(n));
        for _ in 0..200 { e.touche(touche::HAUT); }
        assert_eq!((e.rang(), e.defil), (Some(0), 0));
        // Un arbre vide ne fait tomber personne.
        let mut vide = Etat::neuf();
        vide.prepare((10, 10));
        for c in 0..20 { vide.touche(c); }
        assert_eq!(vide.clic((1040, 660), 50, 300), None);
    }
}
