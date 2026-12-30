//! Meteo : le temps qu'il fait dans la ville choisie. Application native.
//!
//! Sans compte ni position : elle n'envoie au service que la ville ecrite, puis
//! ses coordonnees au kilometre. La ville et le dernier releve restent dans le
//! dossier prive ; hors ligne il se relit, et la fenetre dit de quand il est.

mod json;
mod temps;

use bo::saisie::Saisie;
use bo::{touche, Boite, Channel, Corps, Error, Event, Folder, Network, Task, Toile, Window};
use std::time::{Duration, Instant};
use temps::{Ciel, Lieu, Temps};

#[cfg(not(feature = "banc"))]
mod service {
    pub const PREVISION: &str = "api.open-meteo.com:443";
    pub const LIEUX: &str = "geocoding-api.open-meteo.com:443";
    bo::application! {
        nom: "Météo", version: "1.1", api: "1.13",
        reseau: ["api.open-meteo.com:443", "geocoding-api.open-meteo.com:443"],
        icone: "../icone.rgba"
    }
}
/// Les serveurs de `tools/ci/banc_reseau_sur.py`. Jamais livre.
#[cfg(feature = "banc")]
mod service {
    pub const PREVISION: &str = env!("BO_METEO_PREVISION");
    pub const LIEUX: &str = env!("BO_METEO_LIEUX");
    bo::application!(@note concat!("api=1.11\nnom=Météo\nversion=1.0\nreseau=", env!("BO_METEO_PREVISION"),
        "\nreseau=", env!("BO_METEO_LIEUX"), "\n"));
    bo::application!(@icone "../icone.rgba");
}

const LIEU: &str = "lieu";
const RELEVE: &str = "releve";
const PAGE_MAX: usize = 256 << 10;
const FRAICHEUR: Duration = Duration::from_secs(30 * 60);
const MARGE: i32 = 24;
const RANG: i32 = 44;
const HAUT: i32 = 82;

enum Recu {
    Lieux(bo::Result<Vec<Lieu>>),
    Temps(bo::Result<(Temps, Vec<u8>)>),
    Envoi(bo::Result<Option<String>>),
}

struct Meteo {
    /// `None` : lancee hors d'Applications, elle ne garde rien.
    prive: Option<Folder>,
    lieu: Option<Lieu>,
    temps: Option<Temps>,
    /// Le releve vient d'arriver ; sinon c'est le dernier connu.
    frais: bool,
    essai: Option<Instant>,
    saisie: Saisie,
    trouves: Vec<Lieu>,
    choisi: usize,
    survol: (i32, i32),
    message: String,
    tache: Option<Task<Recu>>,
}

fn lit<T>(ou: &str, chemin: &str, comprend: impl Fn(&[u8]) -> Option<T>) -> bo::Result<(T, Vec<u8>)> {
    let page = Network::vers(ou)?.page(chemin, PAGE_MAX)?;
    if page.statut != 200 { return Err(Error::Introuvable); }
    comprend(&page.corps).map(|t| (t, page.corps)).ok_or(Error::Invalide)
}

fn dit(e: Error) -> String {
    match e {
        Error::Refuse => "Internet n'est pas permis à Météo. Cela se change dans Permissions.".into(),
        Error::PasSur => "La connexion n'est pas sûre : rien n'a été envoyé.".into(),
        Error::Introuvable | Error::Invalide => "Le service météo a mal répondu. Réessayez plus tard.".into(),
        _ => "Le service météo ne répond pas. Vérifiez qu'Internet est connecté.".into(),
    }
}

fn champ(l: i32) -> Boite { Boite::neuve(MARGE, 20, l - 2 * MARGE - 126, 42) }
fn bouton(l: i32) -> Boite { Boite::neuve(l - MARGE - 114, 20, 114, 42) }
fn envoyer(l: i32, h: i32) -> Boite { Boite::neuve(l - MARGE - 104, h - 35, 104, 30) }
fn rang(l: i32, i: usize) -> Boite { Boite::neuve(MARGE, HAUT + i as i32 * RANG, l - 2 * MARGE, RANG - 4) }

impl Meteo {
    fn ouvre() -> Meteo {
        let prive = Folder::prive().ok();
        let garde = |nom: &str| prive.as_ref().and_then(|d| d.lis(nom).ok());
        let lieu = garde(LIEU).and_then(|o| temps::relit(&o));
        let temps = lieu.as_ref().and_then(|_| garde(RELEVE)).and_then(|o| temps::temps(&o));
        Meteo {
            prive, lieu, temps, frais: false, essai: None, saisie: Saisie::default(), trouves: Vec::new(), choisi: 0,
            survol: (-1, -1), message: String::new(), tache: None,
        }
    }

    fn rafraichit(&mut self) {
        let Some(l) = self.lieu.clone() else { return };
        self.essai = Some(Instant::now());
        self.message.clear();
        self.tache = Task::lance(move |_| Recu::Temps(lit(service::PREVISION, &temps::demande(&l), temps::temps))).ok();
    }

    fn cherche(&mut self) {
        let ville = self.saisie.texte().trim().to_string();
        if ville.is_empty() { return; }
        self.message.clear();
        self.trouves.clear();
        self.tache = Task::lance(move |_| Recu::Lieux(lit(service::LIEUX, &temps::cherche(&ville), temps::lieux).map(|r| r.0))).ok();
    }

    fn va(&mut self, l: Lieu) {
        // Le releve d'une autre ville ne doit jamais passer pour le sien.
        if let Some(d) = &self.prive { let _ = d.retire(RELEVE); }
        self.garde(LIEU, &temps::range(&l));
        (self.lieu, self.temps, self.frais) = (Some(l), None, false);
        self.trouves.clear();
        self.saisie = Saisie::default();
        self.rafraichit();
    }

    /// Le releve en quelques lignes, pour l'application que la personne choisit.
    fn envoie(&mut self) {
        let (Some(l), Some(t)) = (&self.lieu, &self.temps) else { return };
        let mut texte = format!("{} : {}, {}\n", l.nom, temps::degres(t.degres), temps::ciel(t.code).1);
        for j in &t.jours {
            texte += &format!("{} : {} à {}, {}\n", temps::jour_de_semaine(&j.date), temps::degres(j.min), temps::degres(j.max), temps::ciel(j.code).1);
        }
        self.message.clear();
        self.tache = Task::lance(move |_| Recu::Envoi(Channel::partage_texte(&texte))).ok();
    }

    fn garde(&mut self, nom: &str, contenu: &[u8]) {
        if let Some(e) = self.prive.as_ref().and_then(|d| d.remplace(nom, contenu).err()) { self.message = format!("Non enregistré : {e}."); }
    }

    fn recoit(&mut self) {
        match self.tache.take().and_then(Task::resultat) {
            Some(Recu::Lieux(Ok(v))) => {
                bo::journal(&format!("METEO lieux={}", v.len()));
                if v.is_empty() { self.message = format!("Aucune ville trouvée pour « {} ».", self.saisie.texte().trim()); }
                (self.choisi, self.trouves) = (0, v);
            }
            Some(Recu::Temps(Ok((t, brut)))) => {
                bo::journal(&format!("METEO degres={} code={} jours={}", temps::degres(t.degres), t.code, t.jours.len()));
                self.garde(RELEVE, &brut);
                (self.temps, self.frais) = (Some(t), true);
            }
            Some(Recu::Lieux(Err(e)) | Recu::Temps(Err(e))) => {
                bo::journal(&format!("METEO echec={e:?} connu={}", self.temps.is_some() as u8));
                self.frais = false;
                self.message = dit(e);
            }
            Some(Recu::Envoi(r)) => {
                bo::journal(&format!("METEO envoi={r:?}"));
                self.message = match r {
                    Ok(None) => String::new(),
                    Ok(Some(nom)) => format!("Envoyé à {nom}."),
                    Err(e) => format!("Rien d'envoyé : {e}."),
                };
            }
            None => self.message = "La demande s'est interrompue.".into(),
        }
    }

    fn touche(&mut self, code: u32, unicode: u32, modificateurs: u32) {
        let n = self.trouves.len();
        if code == touche::ENTREE {
            if n > 0 { self.va(self.trouves[self.choisi].clone()) } else { self.cherche() }
        } else if code == touche::ECHAP {
            self.trouves.clear();
            self.saisie = Saisie::default();
            self.message.clear();
        } else if code == touche::HAUT && n > 0 {
            self.choisi = self.choisi.saturating_sub(1);
        } else if code == touche::BAS && n > 0 {
            self.choisi = (self.choisi + 1).min(n - 1);
        } else if let Some(g) = touche::geste(code, unicode) {
            self.trouves.clear();
            self.saisie.geste(g, modificateurs & touche::CTRL != 0, 80);
        }
    }

    fn clic(&mut self, (l, h): (i32, i32), x: i32, y: i32) {
        if envoyer(l, h).contient(x, y) && self.temps.is_some() && self.tache.is_none() { return self.envoie(); }
        if let Some(i) = (0..self.trouves.len()).find(|&i| rang(l, i).contient(x, y)) { return self.va(self.trouves[i].clone()); }
        if bouton(l).contient(x, y) && self.tache.is_none() {
            if self.saisie.est_vide() { self.rafraichit() } else { self.cherche() }
        }
    }

    fn dessine(&self, t: &mut Toile) {
        let (l, h, p) = (t.l, t.h, t.palette);
        let sous = |b: Boite| b.contient(self.survol.0, self.survol.1);
        t.bande(Boite::neuve(0, 0, l, h), p.contenu);
        let c = champ(l);
        t.pave(c, 12, p.champ, 0xff);
        t.filet(c, 12, p.accent, 0x70);
        let vide = self.saisie.est_vide();
        let (texte, encre) = if vide { ("Chercher une ville, puis Entrée", p.encre_tenue) } else { (self.saisie.texte(), p.encre) };
        let texte = t.polices.tient(texte, c.w - 32, Corps::C14, false);
        t.texte(c.x + 16, c.y + 13, &texte, encre, Corps::C14, false);
        let curseur = (c.x + 16 + t.polices.largeur(self.saisie.avant(), Corps::C14, false)).min(c.x + c.w - 14);
        t.bande(Boite::neuve(curseur, c.y + 12, 1, 18), p.accent);
        let b = bouton(l);
        let actif = (!vide || self.lieu.is_some()) && self.tache.is_none();
        t.pave(b, 12, if actif { p.accent } else { p.champ }, if actif && sous(b) { 0xe0 } else { 0xff });
        t.texte_centre(b.x, b.w, b.y + 13, if vide { "Actualiser" } else { "Chercher" }, if actif { p.sur_accent } else { p.encre_tenue }, Corps::C13, true);

        for (i, lieu) in self.trouves.iter().enumerate() {
            let r = rang(l, i);
            if i == self.choisi { t.pave(r, 10, p.accent, 0x38); }
            if sous(r) { t.pave(r, 10, p.survol, p.survol_opacite); }
            t.texte(r.x + 16, r.y + 12, &lieu.nom, p.encre, Corps::C14, true);
            let x = r.x + 28 + t.polices.largeur(&lieu.nom, Corps::C14, true);
            let precision = t.polices.tient(&lieu.precision, r.x + r.w - 12 - x, Corps::C13, false);
            t.texte(x, r.y + 13, &precision, p.encre_douce, Corps::C13, false);
        }
        if self.trouves.is_empty() {
            match &self.lieu {
                Some(lieu) => self.dessine_lieu(t, lieu),
                None => {
                    dessine_ciel(t, Ciel::Voile, true, (l - 120) / 2, 128, 120);
                    t.texte_centre(0, l, 276, "Quel temps fait-il chez vous ?", p.encre, Corps::C16, true);
                    t.texte_centre(0, l, 304, "Écrivez le nom de votre ville. Météo n'a besoin de rien d'autre.", p.encre_douce, Corps::C13, false);
                }
            }
        }

        t.bande(Boite::neuve(0, h - 40, l, 1), p.separateur);
        let pied = if self.tache.is_some() { "Un instant…" }
            else if !self.message.is_empty() { &self.message }
            else { "Données : Open-Meteo.com. Météo ne lui envoie que la ville choisie." };
        let pied = t.polices.tient(pied, l - 2 * MARGE - if self.temps.is_some() { 116 } else { 0 }, Corps::C13, false);
        if self.temps.is_some() {
            let b = envoyer(l, h);
            t.pave(b, 10, p.champ, 0xff);
            if sous(b) && self.tache.is_none() { t.pave(b, 10, p.survol, p.survol_opacite); }
            t.texte_centre(b.x, b.w, b.y + 7, "Envoyer…", if self.tache.is_none() { p.encre } else { p.encre_tenue }, Corps::C13, true);
        }
        t.texte(MARGE, h - 28, &pied, if self.message.is_empty() { p.encre_tenue } else { p.encre }, Corps::C13, false);
    }

    fn dessine_lieu(&self, t: &mut Toile, lieu: &Lieu) {
        let (l, h, p) = (t.l, t.h, t.palette);
        let nom = t.polices.tient(&lieu.nom, l / 2, Corps::C16, true);
        t.texte(MARGE, HAUT + 2, &nom, p.encre, Corps::C16, true);
        let precision = t.polices.tient(&lieu.precision, l / 2, Corps::C13, false);
        t.texte(MARGE, HAUT + 26, &precision, p.encre_douce, Corps::C13, false);
        let Some(m) = &self.temps else { return };
        let quand = temps::quand_lisible(&m.quand);
        let quand = if self.frais { quand } else { format!("Dernier relevé connu : {quand}") };
        t.texte_droite(l - MARGE, HAUT + 4, &quand, p.encre_tenue, Corps::C13, false);

        let y = HAUT + 58;
        let (dessin, mot) = temps::ciel(m.code);
        dessine_ciel(t, dessin, m.jour, MARGE, y, 104);
        let degres = temps::degres(m.degres);
        t.texte_grand(MARGE + 128, y + 6, &degres, p.encre, 5);
        let x = MARGE + 128 + 5 * t.polices.largeur(&degres, Corps::C16, false) + 20;
        t.texte(x, y + 26, mot, p.encre, Corps::C16, true);
        t.texte(x, y + 52, &format!("Vent {} km/h", m.vent.round() as i32), p.encre_douce, Corps::C13, false);

        let (n, haut) = (m.jours.len() as i32, y + 126);
        if n == 0 { return; }
        let (w, bas) = ((l - 2 * MARGE - 12 * (n - 1)) / n, (h - 54).min(haut + 140));
        for (i, j) in m.jours.iter().enumerate() {
            let b = Boite::neuve(MARGE + i as i32 * (w + 12), haut, w, bas - haut);
            t.pave(b, 14, p.champ, 0xff);
            let nom = if i == 0 && self.frais { "Auj." } else { temps::jour_de_semaine(&j.date) };
            t.texte_centre(b.x, b.w, b.y + 12, nom, p.encre_douce, Corps::C13, true);
            dessine_ciel(t, temps::ciel(j.code).0, true, b.x + (b.w - 48) / 2, b.y + 36, 48);
            t.texte_centre(b.x, b.w / 2 + 8, b.y + 98, &temps::degres(j.max), p.encre, Corps::C14, true);
            t.texte_centre(b.x + b.w / 2 - 8, b.w / 2 + 8, b.y + 98, &temps::degres(j.min), p.encre_tenue, Corps::C14, false);
        }
    }
}

/// Un ciel dans un carre de `c` pixels ; ses formes sont en centiemes du cote.
fn dessine_ciel(t: &mut Toile, ciel: Ciel, jour: bool, x: i32, y: i32, c: i32) {
    const NUAGE: u32 = 0xaebccf;
    const PLUIE: u32 = 0x4a9df5;
    const NEIGE: u32 = 0x8fc7ff;
    const ECLAIR: u32 = 0xffc53d;
    let astre = if jour { 0xffc53d } else { 0xc9d3ea };
    let barre = |t: &mut Toile, a: i32, b: i32, w: i32, h: i32, rgb: u32| {
        t.pave(Boite::neuve(x + a * c / 100, y + b * c / 100, (w * c / 100).max(2), (h * c / 100).max(2)), c, rgb, 0xff)
    };
    let rond = |t: &mut Toile, a: i32, b: i32, r: i32, rgb: u32| barre(t, a - r, b - r, 2 * r, 2 * r, rgb);
    if ciel == Ciel::Clair { return rond(t, 50, 50, 34, astre); }
    if ciel == Ciel::Brouillard {
        for (i, (a, w)) in [(20, 60), (10, 76), (18, 66), (28, 48)].into_iter().enumerate() { barre(t, a, 24 + 15 * i as i32, w, 7, NUAGE); }
        return;
    }
    if ciel == Ciel::Voile { rond(t, 66, 32, 24, astre); }
    rond(t, 30, 52, 18, NUAGE);
    rond(t, 52, 42, 24, NUAGE);
    rond(t, 74, 54, 16, NUAGE);
    barre(t, 14, 48, 74, 22, NUAGE);
    match ciel {
        Ciel::Pluie => for (a, b) in [(26, 76), (46, 80), (66, 76)] { barre(t, a, b, 6, 16, PLUIE); },
        Ciel::Neige => for (a, b) in [(29, 81), (50, 88), (70, 81)] { rond(t, a, b, 5, NEIGE); },
        Ciel::Orage => for i in 0..6 {
            barre(t, 54 - 2 * i, 64 + 3 * i, 8, 5, ECLAIR);
            barre(t, 50 - 2 * i, 80 + 3 * i, 8, 4, ECLAIR);
        },
        _ => {}
    }
}

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Météo")?;
    let mut m = Meteo::ouvre();
    bo::journal(&format!("METEO pret lieu={} connu={}", m.lieu.is_some() as u8, m.temps.is_some() as u8));
    m.rafraichit();
    loop {
        if !w.en_attente() { w.presente(|t| m.dessine(t))?; }
        let fds: Vec<_> = m.tache.iter().map(Task::fd).collect();
        // Rien a rafraichir : on dort jusqu'au prochain geste.
        let delai = m.essai.filter(|_| m.tache.is_none()).map(|e| FRAICHEUR.saturating_sub(e.elapsed()));
        match w.attend(&fds, delai) {
            Event::Fermeture => return Ok(()),
            Event::Touche { code, unicode, modificateurs } => m.touche(code, unicode, modificateurs),
            Event::Appui { x, y } => m.clic(w.taille(), x, y),
            Event::Survol { x, y } => m.survol = (x, y),
            Event::Autre(_) => m.recoit(),
            Event::Delai => m.rafraichit(),
            _ => {}
        }
    }
}
