//! Carnet : des lignes a faire. Application native (BOUCHAUD_API_NATIVE_V1).
//!
//! Ses lignes vivent dans son dossier prive, sans question. « Copier dans
//! Documents » est le seul moment ou elle demande quelque chose a la personne.

use bo::saisie::Saisie;
use bo::{touche, Boite, Corps, Error, Event, Folder, Task, Toile, Window};

bo::application! { nom: "Carnet", version: "1.0", documents: oui, icone: "../icone.rgba" }

const LIGNES: &str = "lignes";
const RANG: i32 = 40;
const MARGE: i32 = 24;
const LISTE: i32 = 136;
const PIED: i32 = 60;

struct Ligne { faite: bool, texte: String }

struct Carnet {
    /// `None` : lancee hors d'Applications, elle ne garde rien.
    prive: Option<Folder>,
    lignes: Vec<Ligne>,
    saisie: Saisie,
    defil: usize,
    survol: (i32, i32),
    message: String,
    copie: Option<Task<bo::Result<()>>>,
}

fn lit(o: &[u8]) -> Vec<Ligne> {
    String::from_utf8_lossy(o).lines().filter_map(|l| {
        let (marque, texte) = l.split_once(' ')?;
        Some(Ligne { faite: marque == "x", texte: texte.into() })
    }).collect()
}

fn ecrit(lignes: &[Ligne], faite: &str, a_faire: &str) -> Vec<u8> {
    lignes.iter().map(|l| format!("{} {}\n", if l.faite { faite } else { a_faire }, l.texte)).collect::<String>().into_bytes()
}

fn rang(l: i32, i: usize) -> Boite { Boite::neuve(MARGE, LISTE + i as i32 * RANG, l - 2 * MARGE, RANG - 4) }
fn croix(r: Boite) -> Boite { Boite::neuve(r.x + r.w - 34, r.y + 4, 28, 28) }
fn bouton(h: i32) -> Boite { Boite::neuve(MARGE, h - PIED + 12, 196, 36) }
fn visibles(h: i32) -> usize { ((h - LISTE - PIED) / RANG).max(1) as usize }

impl Carnet {
    fn ouvre() -> Carnet {
        let (prive, mut message) = match Folder::prive() {
            Ok(d) => (Some(d), String::new()),
            Err(_) => (None, "Placez Carnet dans Applications pour qu'il garde vos lignes.".into()),
        };
        let lignes = match prive.as_ref().map(|d| d.lis(LIGNES)) {
            Some(Ok(o)) => lit(&o),
            Some(Err(Error::Introuvable)) | None => Vec::new(),
            // Ne pas ecrire par-dessus ce qu'on n'a pas su lire.
            Some(Err(e)) => {
                message = format!("Vos lignes n'ont pas pu être lues : {e}.");
                return Carnet { prive: None, message, ..Carnet::vide() };
            }
        };
        Carnet { prive, lignes, message, ..Carnet::vide() }
    }
    fn vide() -> Carnet {
        Carnet { prive: None, lignes: Vec::new(), saisie: Saisie::default(), defil: 0, survol: (-1, -1), message: String::new(), copie: None }
    }

    /// Chaque changement est sur le disque avant la suite.
    fn change(&mut self) {
        if let Some(d) = &self.prive {
            self.message = d.remplace(LIGNES, &ecrit(&self.lignes, "x", "-")).err()
                .map_or(String::new(), |e| format!("Non enregistré : {e}."));
        }
        bo::journal(&format!("CARNET lignes={} faites={}", self.lignes.len(), self.lignes.iter().filter(|l| l.faite).count()));
    }

    fn touche(&mut self, code: u32, unicode: u32, modificateurs: u32) {
        if code == touche::ENTREE {
            let texte = self.saisie.prend();
            if texte.trim().is_empty() { return; }
            self.lignes.insert(0, Ligne { faite: false, texte: texte.trim().into() });
            self.defil = 0;
            self.change();
        } else if let Some(g) = touche::geste(code, unicode) {
            self.saisie.geste(g, modificateurs & touche::CTRL != 0, 200);
        }
    }

    fn clic(&mut self, (l, h): (i32, i32), x: i32, y: i32) {
        if bouton(h).contient(x, y) && self.copie.is_none() && !self.lignes.is_empty() {
            let contenu = ecrit(&self.lignes, "[x]", "[ ]");
            // La question attend la personne : hors de la boucle de la fenetre.
            self.copie = Task::lance(move |_| Folder::documents()?.remplace("Carnet.txt", &contenu)).ok();
            self.message.clear();
        }
        let Some(i) = (0..visibles(h)).find(|&i| rang(l, i).contient(x, y)) else { return };
        let n = i + self.defil;
        if n >= self.lignes.len() { return; }
        if croix(rang(l, i)).contient(x, y) { self.lignes.remove(n); } else { self.lignes[n].faite ^= true; }
        self.defile(h, 0);
        self.change();
    }

    fn defile(&mut self, h: i32, de: i32) {
        self.defil = (self.defil as i32 + de).clamp(0, self.lignes.len().saturating_sub(visibles(h)) as i32) as usize;
    }

    fn copie_finie(&mut self) {
        self.message = match self.copie.take().and_then(Task::resultat) {
            Some(Ok(())) => "Copié dans Documents : Carnet.txt.".into(),
            Some(Err(Error::Refuse)) => "Pas de copie : l'accès aux documents est refusé.".into(),
            Some(Err(e)) => format!("Pas de copie : {e}."),
            None => "La copie s'est interrompue.".into(),
        };
        bo::journal(&format!("CARNET copie=\"{}\"", self.message));
    }

    fn dessine(&self, t: &mut Toile) {
        let (l, h, p) = (t.l, t.h, t.palette);
        let sous = |b: Boite| b.contient(self.survol.0, self.survol.1);
        t.bande(Boite::neuve(0, 0, l, h), p.contenu);
        t.texte(MARGE, 22, "Carnet", p.encre, Corps::C16, true);
        let reste = self.lignes.iter().filter(|l| !l.faite).count();
        t.texte_droite(l - MARGE, 25, &match reste { 0 => "Tout est fait".into(), n => format!("{n} à faire") }, p.encre_tenue, Corps::C13, false);

        let champ = Boite::neuve(MARGE, 58, l - 2 * MARGE, 44);
        t.pave(champ, 12, p.champ, 0xff);
        t.filet(champ, 12, p.accent, 0x70);
        let (texte, encre) = if self.saisie.est_vide() { ("Ajouter une ligne, puis Entrée", p.encre_tenue) } else { (self.saisie.texte(), p.encre) };
        let texte = t.polices.tient(texte, champ.w - 32, Corps::C14, false);
        t.texte(champ.x + 16, champ.y + 14, &texte, encre, Corps::C14, false);
        let curseur = (champ.x + 16 + t.polices.largeur(self.saisie.avant(), Corps::C14, false)).min(champ.x + champ.w - 14);
        t.bande(Boite::neuve(curseur, champ.y + 13, 1, 18), p.accent);

        if self.lignes.is_empty() {
            t.texte_centre(0, l, LISTE + 40, "Rien à faire pour l'instant.", p.encre_tenue, Corps::C14, false);
        }
        for (i, ligne) in self.lignes.iter().skip(self.defil).take(visibles(h)).enumerate() {
            let r = rang(l, i);
            if sous(r) { t.pave(r, 10, p.survol, p.survol_opacite); }
            let rond = Boite::neuve(r.x + 10, r.y + 9, 18, 18);
            if ligne.faite { t.pave(rond, 9, p.accent, 0xff) } else { t.filet(rond, 9, p.encre_tenue, 0xff) }
            let texte = t.polices.tient(&ligne.texte, r.w - 90, Corps::C14, false);
            let encre = if ligne.faite { p.encre_tenue } else { p.encre };
            t.texte(r.x + 42, r.y + 10, &texte, encre, Corps::C14, false);
            if ligne.faite {
                t.bande(Boite::neuve(r.x + 42, r.y + 19, t.polices.largeur(&texte, Corps::C14, false), 1), encre);
            }
            if sous(r) {
                let c = croix(r);
                if sous(c) { t.pave(c, 14, p.survol, p.survol_opacite); }
                t.texte_centre(c.x, c.w, c.y + 6, "×", p.encre_douce, Corps::C14, true);
            }
        }

        t.bande(Boite::neuve(0, h - PIED, l, 1), p.separateur);
        let b = bouton(h);
        let actif = !self.lignes.is_empty() && self.copie.is_none();
        t.pave(b, 10, if actif { p.accent } else { p.champ }, if actif && sous(b) { 0xe0 } else { 0xff });
        t.texte_centre(b.x, b.w, b.y + 10, "Copier dans Documents", if actif { p.sur_accent } else { p.encre_tenue }, Corps::C13, true);
        let message = t.polices.tient(&self.message, l - b.x - b.w - 16 - MARGE, Corps::C13, false);
        t.texte(b.x + b.w + 16, b.y + 10, &message, p.encre_douce, Corps::C13, false);
    }
}

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Carnet")?;
    let mut c = Carnet::ouvre();
    bo::journal(&format!("CARNET pret lignes={}", c.lignes.len()));
    loop {
        if !w.en_attente() { w.presente(|t| c.dessine(t))?; }
        let fds: Vec<_> = c.copie.iter().map(Task::fd).collect();
        match w.attend(&fds, None) {
            Event::Fermeture => return Ok(()),
            Event::Touche { code, unicode, modificateurs } => c.touche(code, unicode, modificateurs),
            Event::Appui { x, y } => c.clic(w.taille(), x, y),
            Event::Survol { x, y } => c.survol = (x, y),
            Event::Molette { delta, .. } => c.defile(w.taille().1, -delta.signum()),
            Event::Autre(_) => c.copie_finie(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_lignes_font_un_aller_retour() {
        let o = ecrit(&[Ligne { faite: true, texte: "du pain - et du lait".into() }, Ligne { faite: false, texte: "été".into() }], "x", "-");
        let lues = lit(&o);
        assert_eq!(lues.iter().map(|l| (l.faite, l.texte.as_str())).collect::<Vec<_>>(), [(true, "du pain - et du lait"), (false, "été")]);
        assert_eq!(ecrit(&lues, "x", "-"), o);
        assert!(lit(b"abime").is_empty());
    }
}
