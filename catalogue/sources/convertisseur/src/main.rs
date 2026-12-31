//! Convertisseur : une valeur, toutes ses unites a la fois. Ecrite avec le kit,
//! sans rien d'autre du systeme.

mod unites;

use bo::saisie::Saisie;
use bo::{touche, Boite, Corps, Event, Folder, Toile, Window};
use unites::{ecris, lis, GENRES};

bo::application! { nom: "Convertisseur", version: "1.0", api: "1.11", icone: "../icone.rgba" }

const MARGE: i32 = 24;
const ETAT: &str = "etat";

struct Vue { prive: Option<Folder>, genre: usize, unite: usize, saisie: Saisie, survol: (i32, i32) }

fn onglet(l: i32, i: usize) -> Boite {
    let w = (l - 2 * MARGE + 8) / GENRES.len() as i32;
    Boite::neuve(MARGE + i as i32 * w, 20, w - 8, 34)
}
fn champ(l: i32) -> Boite { Boite::neuve(MARGE, 70, l - 2 * MARGE, 52) }
fn rang(l: i32, i: usize) -> Boite { Boite::neuve(MARGE, 138 + i as i32 * 46, l - 2 * MARGE, 40) }

impl Vue {
    fn ouvre() -> Vue {
        let prive = Folder::prive().ok();
        let garde = prive.as_ref().and_then(|d| d.lis(ETAT).ok()).and_then(|o| String::from_utf8(o).ok()).unwrap_or_default();
        let mut mots = garde.split(' ');
        let mut nombre = |max: usize| mots.next().and_then(|m| m.parse().ok()).filter(|&n| n < max).unwrap_or(0);
        let genre = nombre(GENRES.len());
        let unite = nombre(GENRES[genre].1.len());
        let mut v = Vue { prive, genre, unite, saisie: Saisie::default(), survol: (-1, -1) };
        for c in mots.next().filter(|t| lis(t).is_some()).unwrap_or("1").chars() { v.tape(c); }
        v
    }

    fn tape(&mut self, c: char) {
        if let Some(g) = touche::geste(touche::CARACTERE, c as u32) { self.saisie.geste(g, false, 18); }
    }

    fn garde(&self) {
        if let Some(d) = &self.prive { let _ = d.remplace(ETAT, format!("{} {} {}", self.genre, self.unite, self.saisie.texte().trim()).as_bytes()); }
    }

    fn clic(&mut self, l: i32, x: i32, y: i32) {
        if let Some(i) = (0..GENRES.len()).find(|&i| onglet(l, i).contient(x, y)) { (self.genre, self.unite) = (i, 0); }
        else if let Some(i) = (0..GENRES[self.genre].1.len()).find(|&i| rang(l, i).contient(x, y)) {
            // La ligne choisie devient la depart, avec la valeur qu'elle montrait.
            if let Some(v) = lis(self.saisie.texte()) {
                let texte = ecris(unites::convertis(self.genre, self.unite, i, v)).replace('\u{202f}', "");
                self.saisie = Saisie::default();
                for c in texte.chars() { self.tape(c); }
            }
            self.unite = i;
        } else { return; }
        self.garde();
    }

    fn dessine(&self, t: &mut Toile) {
        let (l, h, p) = (t.l, t.h, t.palette);
        let sous = |b: Boite| b.contient(self.survol.0, self.survol.1);
        t.bande(Boite::neuve(0, 0, l, h), p.contenu);
        let (_, unites) = GENRES[self.genre];
        for (i, (nom, _)) in GENRES.iter().enumerate() {
            let (b, choisi) = (onglet(l, i), i == self.genre);
            t.pave(b, 11, if choisi { p.accent } else { p.champ }, 0xff);
            if sous(b) && !choisi { t.pave(b, 11, p.survol, p.survol_opacite); }
            t.texte_centre(b.x, b.w, b.y + 9, nom, if choisi { p.sur_accent } else { p.encre }, Corps::C13, choisi);
        }
        let c = champ(l);
        t.pave(c, 14, p.champ, 0xff);
        t.filet(c, 14, p.accent, 0x90);
        t.texte(c.x + 18, c.y + 17, self.saisie.texte(), p.encre, Corps::C16, true);
        t.bande(Boite::neuve(c.x + 18 + t.polices.largeur(self.saisie.avant(), Corps::C16, true), c.y + 15, 1, 22), p.accent);
        t.texte_droite(c.x + c.w - 18, c.y + 18, unites[self.unite].0, p.encre_douce, Corps::C14, false);
        let valeur = lis(self.saisie.texte());
        for (i, u) in unites.iter().enumerate() {
            let r = rang(l, i);
            if i == self.unite { t.pave(r, 11, p.accent, 0x30); } else if sous(r) { t.pave(r, 11, p.survol, p.survol_opacite); }
            t.texte(r.x + 18, r.y + 12, u.0, p.encre_douce, Corps::C14, false);
            let texte = valeur.map_or("—".into(), |v| ecris(unites::convertis(self.genre, self.unite, i, v)));
            t.texte_droite(r.x + r.w - 18, r.y + 12, &format!("{texte} {}", u.1), p.encre, Corps::C14, true);
        }
        t.texte(MARGE, h - 28, if valeur.is_some() { "Un clic sur une ligne la choisit comme départ." } else { "Écrivez un nombre, par exemple 12,5." }, p.encre_tenue, Corps::C13, false);
    }
}

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Convertisseur")?;
    let mut v = Vue::ouvre();
    bo::journal(&format!("CONVERTISSEUR pret genre={} valeur={}", v.genre, v.saisie.texte()));
    loop {
        if !w.en_attente() { w.presente(|t| v.dessine(t))?; }
        match w.attend(&[], None) {
            Event::Fermeture => return Ok(()),
            Event::Touche { code, unicode, modificateurs } => {
                if code == touche::ECHAP { v.saisie = Saisie::default(); }
                else if let Some(g) = touche::geste(code, unicode) { v.saisie.geste(g, modificateurs & touche::CTRL != 0, 18); }
                v.garde();
            }
            Event::Appui { x, y } => v.clic(w.taille().0, x, y),
            Event::Survol { x, y } => v.survol = (x, y),
            _ => {}
        }
    }
}
