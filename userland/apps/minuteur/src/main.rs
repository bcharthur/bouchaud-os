//! Minuteur : il compte, et previent meme derriere une autre fenetre.
//! Application native ; elle ne demande rien.

mod compte;

use bo::{touche, Boite, Corps, Event, Folder, Son, Toile, Window};
use compte::{Compte, Etat};
use std::time::{Duration, Instant, SystemTime};

bo::application! { nom: "Minuteur", version: "1.0", api: "1.12", icone: "../icone.rgba" }

const CHOIX: [i32; 4] = [5, 10, 25, 45];
const HAUT: i32 = 52;

/// L'heure a l'ouverture, puis un temps qui ne recule jamais : regler l'horloge
/// de la machine ne deplace pas une sonnerie en cours.
struct Horloge(u64, Instant);
impl Horloge {
    fn lit(&self) -> u64 { self.0 + self.1.elapsed().as_millis() as u64 }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Geste { Choisit(i32), Regle(i32), Bascule, Remet }

/// Les boutons, de haut en bas.
fn boutons(l: i32) -> [(Boite, Geste); 8] {
    let x = (l - (4 * 84 + 3 * 12)) / 2;
    let pastille = |i: usize| (Boite::neuve(x + i as i32 * 96, 24, 84, 36), Geste::Choisit(CHOIX[i]));
    let m = l / 2;
    [pastille(0), pastille(1), pastille(2), pastille(3),
        (Boite::neuve(m - 190, HAUT + 62, 48, 48), Geste::Regle(-1)), (Boite::neuve(m + 142, HAUT + 62, 48, 48), Geste::Regle(1)),
        (Boite::neuve(m - 176, HAUT + 194, 170, 46), Geste::Bascule), (Boite::neuve(m + 6, HAUT + 194, 170, 46), Geste::Remet)]
}

struct Minuteur { compte: Compte, prive: Option<Folder>, survol: (i32, i32), message: String }

impl Minuteur {
    fn agit(&mut self, g: Geste, maintenant: u64) {
        match g {
            Geste::Choisit(m) => self.compte = Compte::neuf(m as u32 * 60),
            Geste::Regle(m) => self.compte.regle(m, maintenant),
            Geste::Bascule => self.compte.bascule(maintenant),
            Geste::Remet => self.compte.remet(),
        }
        self.garde();
    }

    fn garde(&mut self) {
        self.message = match self.prive.as_ref().map(|d| d.remplace("compte", self.compte.range().as_bytes())) {
            Some(Err(e)) => format!("Non enregistré : {e}."),
            _ => String::new(),
        };
        bo::journal(&format!("MINUTEUR {}", self.compte.range()));
    }

    fn dessine(&self, t: &mut Toile, maintenant: u64) {
        let (l, p, c) = (t.l, t.palette, &self.compte);
        t.bande(Boite::neuve(0, 0, l, t.h), p.contenu);
        let reste = c.reste(maintenant);
        for (b, g) in boutons(l) {
            let dessus = b.contient(self.survol.0, self.survol.1);
            let (texte, plein) = match g {
                Geste::Choisit(m) => (format!("{m} min"), c.etat == Etat::Pret && c.duree == m as u32 * 60),
                Geste::Regle(_) => (String::new(), false),
                Geste::Bascule => (match c.etat {
                    Etat::Pret => "Démarrer", Etat::Court(_) => "Pause", Etat::Pause(_) => "Reprendre", Etat::Fini(_) => "Recommencer",
                }.into(), true),
                Geste::Remet => ("Remettre à zéro".into(), false),
            };
            let (fond, encre) = if plein { (p.accent, p.sur_accent) } else { (p.encre, p.encre) };
            t.pave(b, if b.w == b.h { b.h / 2 } else { 12 }, fond, if plein { 0xff } else if dessus { 0x2c } else { 0x18 });
            t.texte_centre(b.x, b.w, b.y + (b.h - 18) / 2, &texte, encre, Corps::C14, true);
            if let Geste::Regle(m) = g {
                t.pave(Boite::neuve(b.x + 16, b.y + 23, 16, 2), 1, encre, 0xff);
                if m > 0 { t.pave(Boite::neuve(b.x + 23, b.y + 16, 2, 16), 1, encre, 0xff); }
            }
        }
        let heure = compte::horloge(reste);
        let f = if heure.len() > 5 { 4 } else { 5 };
        let large = t.polices.largeur(&heure, Corps::C16, false) * f;
        t.texte_grand((l - large) / 2, HAUT + 36, &heure, p.encre, f);
        // Ce qui est passe.
        let piste = Boite::neuve(l / 2 - 176, HAUT + 146, 352, 6);
        t.pave(piste, 3, p.encre, 0x20);
        let total = (c.prevue as u64 * 1000).max(reste);
        let fait = (piste.w as u64 * (total - reste) / total) as i32;
        if c.etat != Etat::Pret && fait > 0 { t.pave(Boite { w: fait.max(6), ..piste }, 3, p.accent, 0xff); }
        let dit = match c.etat {
            _ if !self.message.is_empty() => self.message.clone(),
            Etat::Fini(fin) => format!("Terminé {}.", compte::depuis(maintenant.saturating_sub(fin))),
            Etat::Court(_) => "Vous pouvez passer à autre chose : il vous préviendra.".into(),
            Etat::Pause(_) => "En pause.".into(),
            Etat::Pret => "Espace pour démarrer.".into(),
        };
        t.texte_centre(0, l, HAUT + 264, &dit, p.encre_douce, Corps::C13, false);
    }
}

/// Trois appels de deux notes, a cote de la fenetre. Sans carte son, ou sur un
/// systeme plus ancien, l'avis suffit.
fn sonne() {
    std::thread::spawn(|| {
        let joue = || -> bo::Result<()> {
            let son = Son::ouvre()?;
            for _ in 0..3 {
                son.note(880.0, Duration::from_millis(180), 0.4)?;
                son.note(1174.7, Duration::from_millis(320), 0.4)?;
                son.joue(&[0; 24_000])?;
            }
            son.termine()
        };
        bo::journal(&format!("MINUTEUR sonne={:?}", joue()));
    });
}

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Minuteur")?;
    let horloge = Horloge(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64), Instant::now());
    let prive = Folder::prive().ok();
    let compte = prive.as_ref().and_then(|d| d.lis("compte").ok()).and_then(|o| Compte::relit(&o)).unwrap_or(Compte::neuf(300));
    let mut m = Minuteur { compte, prive, survol: (-1, -1), message: String::new() };
    bo::journal(&format!("MINUTEUR pret {}", m.compte.range()));
    loop {
        let maintenant = horloge.lit();
        if m.compte.sonne(maintenant) {
            m.garde();
            sonne();
            w.previens(&compte::annonce(m.compte.prevue))?;
        }
        if !w.en_attente() { w.presente(|t| m.dessine(t, maintenant))?; }
        // Reveille au changement de chiffre ; immobile, il dort.
        let delai = match m.compte.etat {
            Etat::Court(_) => Some(Duration::from_millis((m.compte.reste(maintenant) - 1) % 1000 + 1)),
            Etat::Fini(_) => Some(Duration::from_secs(60)),
            _ => None,
        };
        match w.attend(&[], delai) {
            Event::Fermeture => return Ok(()),
            Event::Survol { x, y } => m.survol = (x, y),
            Event::Appui { x, y } => if let Some((_, g)) = boutons(w.taille().0).into_iter().find(|(b, _)| b.contient(x, y)) { m.agit(g, horloge.lit()) },
            Event::Touche { code, unicode, .. } => match (code, char::from_u32(unicode)) {
                (touche::CARACTERE, Some(' ')) | (touche::ENTREE, _) => m.agit(Geste::Bascule, horloge.lit()),
                (touche::HAUT, _) => m.agit(Geste::Regle(1), horloge.lit()),
                (touche::BAS, _) => m.agit(Geste::Regle(-1), horloge.lit()),
                (touche::ECHAP, _) => m.agit(Geste::Remet, horloge.lit()),
                _ => {}
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn aucun_bouton_n_en_recouvre_un_autre() {
        let b = super::boutons(640);
        for i in 0..b.len() {
            for j in 0..i {
                let (a, c) = (b[i].0, b[j].0);
                assert!(a.x + a.w <= c.x || c.x + c.w <= a.x || a.y + a.h <= c.y || c.y + c.h <= a.y, "{:?} {:?}", b[i].1, b[j].1);
            }
        }
    }
}
