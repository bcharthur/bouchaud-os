//! Le dessin de la fenetre. Chaque boite vient de `modele::Geometrie`, la meme
//! que celle du clic et du survol.

use crate::appli::Appli;
use crate::modele::{self as f, Action, Cible, Geometrie, Vue};
use bo::png::{decode, Image};
use bo::{Boite, Corps, Toile};

/// Les symboles de 16 px (masques teintes).
#[derive(Clone, Copy)]
enum S { Accueil, Documents, Images, Telechargements, Racine, Dossier, Grille, Liste, Precedent, Suivant, Parent, Copier, Alerte }

macro_rules! symbole {
    ($nom:literal) => {
        include_bytes!(concat!("../../../../src/assets/atelier/symboles/", $nom, "-16.png")) as &[u8]
    };
}
/// Dans l'ordre de `S`.
const SYMBOLES: [&[u8]; 13] = [symbole!("house"), symbole!("file-text"), symbole!("image"), symbole!("download"),
    symbole!("hard-drive"), symbole!("folder"), symbole!("layout-grid"), symbole!("list"), symbole!("chevron-left"),
    symbole!("chevron-right"), symbole!("arrow-up"), symbole!("copy"), symbole!("circle-alert")];

/// Une icone par raccourci, exige a la compilation.
const RACCOURCIS: [S; f::RACCOURCIS.len()] = [S::Accueil, S::Documents, S::Images, S::Telechargements, S::Dossier, S::Dossier,
    S::Racine, S::Dossier, S::Grille, S::Dossier];

macro_rules! type_fichier {
    ($nom:literal) => {
        [include_bytes!(concat!("../../../../src/assets/atelier/fichiers/", $nom, "-20.png")) as &[u8],
         include_bytes!(concat!("../../../../src/assets/atelier/fichiers/", $nom, "-48.png")) as &[u8]]
    };
}
/// Index : `modele::Genre`.
const TYPES_FICHIERS: [[&[u8]; 2]; 8] = [
    type_fichier!("dossier"),
    type_fichier!("fichier"),
    type_fichier!("texte"),
    type_fichier!("image"),
    type_fichier!("code"),
    type_fichier!("archive"),
    type_fichier!("executable"),
    type_fichier!("corbeille"),
];

pub struct Images {
    symboles: [Image; SYMBOLES.len()],
    types: [[Image; 2]; TYPES_FICHIERS.len()],
}

impl Images {
    pub fn charge() -> Images {
        // Embarquees et verifiees par `tools/verifie-assets-atelier.py`.
        let image = |o: &[u8]| decode(o).expect("icone embarquee illisible");
        Images { symboles: SYMBOLES.map(image), types: TYPES_FICHIERS.map(|t| t.map(image)) }
    }
}

struct Peintre<'a, 'b, 'c> {
    t: &'a mut Toile<'b>,
    a: &'c Appli,
    im: &'c Images,
    g: Geometrie,
}

pub fn dessine(t: &mut Toile, a: &Appli, im: &Images) {
    let g = Geometrie::new(t.l, t.h);
    let mut p = Peintre { t, a, im, g };
    p.barre();
    p.laterale();
    p.contenu();
    p.etat();
    p.menu();
}

impl Peintre<'_, '_, '_> {
    fn symbole(&mut self, s: S, x: i32, y: i32, rgb: u32, a: u8) {
        self.t.masque(&self.im.symboles[s as usize], x, y, rgb, a);
    }

    fn bouton(&mut self, c: Cible, s: S, actif: bool, choisi: bool) {
        let (b, p) = (self.g.bouton(c), self.t.palette);
        if choisi {
            self.t.pave(b, 8, p.accent, 0x2a);
        } else if actif && self.a.survol == c {
            self.t.pave(b, 8, p.survol, p.survol_opacite);
        }
        let encre = if !actif { p.encre_tenue } else if choisi { p.accent } else { p.encre_douce };
        self.symbole(s, b.x + (b.w - 16) / 2, b.y + (b.h - 16) / 2, encre, if actif { 0xff } else { 0x90 });
    }

    fn barre(&mut self) {
        let (b, p, a) = (self.g.barre(), self.t.palette, self.a);
        self.t.bande(b, p.titre_actif);
        self.t.bande(Boite { y: b.y + b.h - 1, h: 1, ..b }, p.separateur);
        self.bouton(Cible::Retour, S::Precedent, a.historique.peut_reculer(), false);
        self.bouton(Cible::Avance, S::Suivant, a.historique.peut_avancer(), false);
        self.bouton(Cible::Parent, S::Parent, a.dossier.parent().is_some(), false);
        self.bouton(Cible::VueGrille, S::Grille, true, a.vue == Vue::Grille);
        self.bouton(Cible::VueListe, S::Liste, true, a.vue == Vue::Liste);

        let zone = self.g.zone_ariane();
        if zone.w <= 0 {
            return;
        }
        self.t.pave(zone, 8, p.champ, 0xff);
        self.t.filet(zone, 8, p.filet, p.filet_opacite);
        let segs = a.ariane();
        let (boites, ellipse) = a.boites_ariane(self.t.polices, &self.g);
        for (k, (i, b)) in boites.into_iter().enumerate() {
            let ici = i + 1 == segs.len();
            if k > 0 {
                self.t.texte(b.x - f::SEPARATEUR_L + 5, b.y + 6, "›", p.encre_tenue, Corps::C13, false);
            }
            if a.survol == Cible::Segment(i) && !ici {
                self.t.pave(Boite { y: b.y + 3, h: b.h - 6, ..b }, 6, p.survol, p.survol_opacite);
            }
            let nom = self.t.polices.tient(&segs[i].1, b.w - 12, Corps::C13, ici);
            self.t.texte(b.x + 8, b.y + 6, &nom, if ici { p.encre } else { p.encre_douce }, Corps::C13, ici);
        }
        if let Some(e) = ellipse {
            self.t.texte(e.x + 4, e.y + 6, "…", p.encre_tenue, Corps::C13, false);
        }
    }

    fn laterale(&mut self) {
        let (lat, p, a) = (self.g.laterale(), self.t.palette, self.a);
        if lat.w == 0 {
            return;
        }
        self.t.bande(lat, p.lateral);
        self.t.bande(Boite { x: lat.x + lat.w - 1, w: 1, ..lat }, p.separateur);
        for (s, titre) in f::SECTIONS.iter().enumerate() {
            self.t.texte(lat.x + 18, self.g.titre_section(s) + 8, titre, p.encre_tenue, Corps::C12, true);
        }
        for (i, (libelle, _, _)) in f::RACCOURCIS.iter().enumerate() {
            let (b, existe) = (self.g.raccourci(i), a.raccourcis[i]);
            let courant = existe && a.chemin_raccourci(i) == a.dossier;
            if courant {
                self.t.pave(b, 8, p.accent, 0x24);
            } else if existe && a.survol == Cible::Raccourci(i) {
                self.t.pave(b, 8, p.survol, p.survol_opacite);
            }
            let (encre, glyphe) = if !existe { (p.encre_tenue, p.encre_tenue) }
                else { (p.encre, if courant { p.accent } else { p.encre_douce }) };
            self.symbole(RACCOURCIS[i], b.x + 10, b.y + 7, glyphe, 0xff);
            let mut place = b.w - 42;
            if !existe {
                // Absent : dit, pas cree.
                // Elle nait avec le premier fichier jete.
                let etat = if f::RACCOURCIS[i].0 == "Corbeille" { "vide" } else { "absent" };
                self.t.texte_droite(b.x + b.w - 8, b.y + 8, etat, p.encre_tenue, Corps::C12, false);
                place -= self.t.polices.largeur(etat, Corps::C12, false) + 6;
            }
            let nom = self.t.polices.tient(libelle, place, Corps::C13, courant);
            self.t.texte(b.x + 34, b.y + 7, &nom, encre, Corps::C13, courant);
        }
    }

    fn contenu(&mut self) {
        let (c, p, a) = (self.g.contenu(), self.t.palette, self.a);
        self.t.bande(c, p.contenu);
        if a.entrees.is_empty() {
            self.t.texte_centre(c.x, c.w, c.y + c.h / 2 - 8, "Ce dossier est vide", p.encre_tenue, Corps::C13, false);
        }
        let (col_type, col_taille) = (c.x + c.w - 250, c.x + c.w - 24);
        if a.vue == Vue::Liste {
            self.t.texte(c.x + 50, c.y + 7, "Nom", p.encre_tenue, Corps::C12, true);
            self.t.texte(col_type, c.y + 7, "Type", p.encre_tenue, Corps::C12, true);
            self.t.texte_droite(col_taille, c.y + 7, "Taille", p.encre_tenue, Corps::C12, true);
            self.t.bande(Boite { x: c.x + 12, y: c.y + f::ENTETE_LISTE_H - 1, w: c.w - 24, h: 1 }, p.separateur);
        }
        let defil = a.defil.min(self.g.defilement_max(a.entrees.len(), a.vue));
        for (i, e) in a.entrees.iter().enumerate() {
            let b = self.g.element(i, a.vue, defil);
            if b.w == 0 {
                continue;
            }
            let choisi = a.choisi.as_deref() == Some(&e.nom);
            let survole = a.survol == Cible::Element(i);
            let encre = if choisi { p.accent } else { p.encre };
            let genre = f::genre(&e.nom, e.dossier);
            let types = &self.im.types[genre as usize];
            if a.vue == Vue::Grille {
                let cadre = Boite { x: b.x + 4, y: b.y + 2, w: b.w - 8, h: b.h - 4 };
                if choisi {
                    self.t.pave(cadre, 10, p.accent, 0x26);
                    self.t.filet(cadre, 10, p.accent, 0x70);
                } else if survole {
                    self.t.pave(cadre, 10, p.survol, p.survol_opacite);
                }
                self.t.image(&types[1], b.x + (b.w - f::ICONE_GRILLE) / 2, b.y + 10);
                let nom = self.t.polices.tient(&e.nom, b.w - 12, Corps::C12, choisi);
                self.t.texte_centre(b.x, b.w, b.y + 20 + f::ICONE_GRILLE, &nom, encre, Corps::C12, choisi);
            } else {
                let cadre = Boite { y: b.y + 1, h: b.h - 2, ..b };
                if choisi {
                    self.t.pave(cadre, 6, p.accent, 0x26);
                } else if survole {
                    self.t.pave(cadre, 6, p.survol, p.survol_opacite);
                }
                self.t.image(&types[0], b.x + 14, b.y + 5);
                let nom = self.t.polices.tient(&e.nom, col_type - b.x - 56, Corps::C13, choisi);
                self.t.texte(b.x + 44, b.y + 7, &nom, encre, Corps::C13, choisi);
                self.t.texte(col_type, b.y + 8, f::libelle(genre), p.encre_douce, Corps::C12, false);
                let taille = if e.dossier { "—".into() } else { f::taille_lisible(e.octets) };
                self.t.texte_droite(col_taille, b.y + 8, &taille, p.encre_douce, Corps::C12, false);
            }
        }
    }

    fn etat(&mut self) {
        let (b, p) = (self.g.etat(), self.t.palette);
        self.t.bande(b, p.titre_actif);
        self.t.bande(Boite { h: 1, ..b }, p.separateur);
        if self.a.cle().is_some() {
            let s = self.g.sauvegarde();
            let survole = self.a.survol == Cible::Sauvegarde;
            self.t.pave(s, 6, p.accent, if self.a.tache.is_some() { 0x50 } else if survole { 0xff } else { 0xd8 });
            self.t.texte_centre(s.x, s.w, s.y + 3, "Sauvegarder Documents et Images", 0xffffff, Corps::C12, true);
            let etat = self.t.polices.tient(&self.a.etat(), s.x - 26, Corps::C12, false);
            self.t.texte(b.x + 14, b.y + 6, &etat, p.encre_douce, Corps::C12, false);
            return;
        }
        let support = self.a.support();
        let place = b.w - 40 - self.t.polices.largeur(support, Corps::C12, false);
        let etat = self.t.polices.tient(&self.a.etat(), place, Corps::C12, false);
        self.t.texte(b.x + 14, b.y + 6, &etat, p.encre_douce, Corps::C12, false);
        self.t.texte_droite(b.x + b.w - 14, b.y + 6, support, p.encre_tenue, Corps::C12, false);
    }

    fn menu(&mut self) {
        let Some(m) = &self.a.menu else { return };
        let p = self.t.palette;
        let boite = self.g.menu(m.x, m.y, m.actions.len());
        self.t.ombre(boite, 10, 6, 0x26);
        self.t.pave(boite, 10, p.champ, 0xff);
        self.t.filet(boite, 10, p.filet, p.filet_opacite);
        for (k, action) in m.actions.iter().enumerate() {
            let e = Geometrie::entree_menu(boite, k);
            let encre = if m.survol == Some(k) {
                self.t.pave(e, 6, p.accent, 0xff);
                0xffffff
            } else {
                p.encre
            };
            self.symbole(glyphe(*action), e.x + 10, e.y + 7, encre, 0xff);
            self.t.texte(e.x + 34, e.y + 7, f::libelle_action(*action, m.element.is_some()), encre, Corps::C13, false);
        }
    }
}

fn glyphe(a: Action) -> S {
    match a {
        Action::Ouvrir | Action::NouveauDossier | Action::Corbeille | Action::Restaurer | Action::Remettre => S::Dossier,
        Action::OuvrirNotes | Action::Proprietes | Action::Pourquoi | Action::NouveauFichier | Action::Renommer => S::Documents,
        Action::CopierChemin | Action::Copier | Action::Couper | Action::Coller => S::Copier,
        Action::VueGrille => S::Grille,
        Action::VueListe => S::Liste,
        Action::Supprimer | Action::ViderCorbeille => S::Alerte,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn toutes_les_icones_embarquees_se_decodent() {
        let im = super::Images::charge();
        assert!(im.symboles.iter().all(|i| (i.largeur, i.hauteur) == (16, 16)));
        assert!(im.types.iter().all(|[p, g]| (p.largeur, g.largeur) == (20, 48)));
    }
}
