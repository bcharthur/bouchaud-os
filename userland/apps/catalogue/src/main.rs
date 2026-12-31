//! Catalogue : trouver une application et l'obtenir (BOUCHAUD_CATALOGUE_V1).
//!
//! Elle lit une liste signee, telecharge, verifie l'empreinte, puis PROPOSE : le
//! bureau montre qui a signe et ce que l'application pourra demander, et c'est la
//! personne qui installe. Rien n'est envoye : ni compte, ni machine, ni recherche.

mod catalogue;

use bo::protocole::Genre;
use bo::saisie::Saisie;
use bo::{touche, Boite, Corps, Error, Event, Folder, Site, Task, Toile, Window};
use catalogue::{Bouton, Catalogue, Faute, Fiche};
use std::time::Duration;

#[cfg(not(feature = "banc"))]
mod service {
    use bouchaud_update_core::editeur::Signataire;
    pub const HOTE: &str = "raw.githubusercontent.com:443";
    pub const RACINE: &str = "/bcharthur/bouchaud-os/main/catalogue/";
    include!("cle.rs");
    bo::application! {
        nom: "Catalogue", version: "1.0", api: "1.13",
        reseau: ["raw.githubusercontent.com:443"], icone: "../icone.rgba"
    }
}
/// Le serveur de `tools/ci/banc_catalogue.py`. Jamais livre.
#[cfg(feature = "banc")]
mod service {
    use bouchaud_update_core::editeur::Signataire;
    pub const HOTE: &str = env!("BO_CATALOGUE_HOTE");
    pub const RACINE: &str = "/";
    include!(env!("BO_CATALOGUE_CLE"));
    bo::application!(@note concat!("api=1.13\nnom=Catalogue\nversion=1.0\nreseau=", env!("BO_CATALOGUE_HOTE"), "\n"));
    bo::application!(@icone "../icone.rgba");
}

const NUMERO: &str = "numero";
const COPIE: &str = "catalogue";
const MARGE: i32 = 24;
const HAUT: i32 = 78;
const RANG: i32 = 86;
const PIED: i32 = 40;

enum Recu { Liste(Result<Vec<u8>, Error>), Fichier(Fiche, Result<Vec<u8>, Error>) }

struct Vue {
    prive: Option<Folder>,
    connu: u64,
    liste: Catalogue,
    installees: Vec<(String, String)>,
    cherche: Saisie,
    choisi: usize,
    defile: i32,
    survol: (i32, i32),
    message: String,
    tache: Option<Task<Recu>>,
    /// L'application en cours de telechargement.
    arrive: Option<String>,
    /// Combien de fois encore demander ce qui est installe.
    a_suivre: u32,
}

fn telecharge(chemin: &str) -> Result<Vec<u8>, Error> {
    let r = Site::vers(service::HOTE)?.max(catalogue::OCTETS_MAX).lis(&format!("{}{chemin}", service::RACINE))?;
    if r.statut == 200 { Ok(r.corps) } else { Err(Error::Introuvable) }
}

fn dit(e: Error) -> &'static str {
    match e {
        Error::Refuse => "Internet n'est pas permis à Catalogue. Cela se change dans Permissions.",
        Error::PasSur => "La connexion n'est pas sûre : rien n'a été téléchargé.",
        Error::Introuvable | Error::Invalide => "Le catalogue a mal répondu. Réessayez plus tard.",
        _ => "Le catalogue ne répond pas. Vérifiez qu'Internet est connecté.",
    }
}

fn champ(l: i32) -> Boite { Boite::neuve(MARGE, 18, l - 2 * MARGE, 42) }
fn bouton(r: Boite) -> Boite { Boite::neuve(r.x + r.w - 140, r.y + 22, 124, 34) }

impl Vue {
    fn ouvre() -> Vue {
        let prive = Folder::prive().ok();
        let lit = |nom: &str| prive.as_ref().and_then(|d| d.lis(nom).ok());
        let connu = lit(NUMERO).and_then(|o| String::from_utf8(o).ok()?.trim().parse().ok()).unwrap_or(0);
        // La derniere copie se relit tout de suite ; sa signature aussi.
        let liste = lit(COPIE).and_then(|o| catalogue::lis(&o, &service::cle(), connu).ok()).unwrap_or_default();
        Vue { prive, connu, liste, installees: Vec::new(), cherche: Saisie::default(), choisi: 0, defile: 0, survol: (-1, -1),
            message: String::new(), tache: None, arrive: None, a_suivre: 0 }
    }

    fn rafraichit(&mut self) {
        self.message.clear();
        self.tache = Task::lance(|_| Recu::Liste(telecharge("catalogue.txt"))).ok();
    }

    fn montrees(&self) -> Vec<&Fiche> {
        let q = self.cherche.texte().trim().to_lowercase();
        self.liste.fiches.iter().filter(|f| q.is_empty() || f.nom.to_lowercase().contains(&q) || f.resume.to_lowercase().contains(&q)).collect()
    }

    fn installee(&self, nom: &str) -> Option<&str> { self.installees.iter().find(|i| i.0 == nom).map(|i| i.1.as_str()) }

    fn rang(&self, l: i32, i: usize) -> Boite { Boite::neuve(MARGE, HAUT + i as i32 * RANG - self.defile, l - 2 * MARGE, RANG - 10) }

    fn borne(&mut self, h: i32) {
        let trop = self.montrees().len() as i32 * RANG - (h - HAUT - PIED);
        self.defile = self.defile.clamp(0, trop.max(0));
        self.choisi = self.choisi.min(self.montrees().len().saturating_sub(1));
    }

    fn agit(&mut self, w: &mut Window, i: usize) -> std::io::Result<()> {
        let Some(f) = self.montrees().get(i).map(|f| (*f).clone()) else { return Ok(()) };
        self.choisi = i;
        if f.bouton(self.installee(&f.nom)) == Bouton::Ouvrir { return w.demande(Genre::Catalogue, format!("ouvre\t{}", f.nom).as_bytes()); }
        if self.tache.is_some() { return Ok(()); }
        self.message.clear();
        self.arrive = Some(f.nom.clone());
        self.tache = Task::lance(move |_| { let r = telecharge(&f.chemin); Recu::Fichier(f, r) }).ok();
        Ok(())
    }

    fn recoit(&mut self, w: &mut Window) -> std::io::Result<()> {
        self.arrive = None;
        match self.tache.take().and_then(Task::resultat) {
            Some(Recu::Liste(Ok(o))) => match catalogue::lis(&o, &service::cle(), self.connu) {
                Ok(c) => {
                    bo::journal(&format!("CATALOGUE numero={} applications={}", c.numero, c.fiches.len()));
                    if let Some(d) = &self.prive {
                        let _ = d.remplace(NUMERO, c.numero.to_string().as_bytes()).and_then(|()| d.remplace(COPIE, &o));
                    }
                    (self.connu, self.liste) = (c.numero, c);
                }
                Err(e) => {
                    bo::journal(&format!("CATALOGUE refuse={e:?}"));
                    self.message = match e {
                        Faute::Signature => "La liste reçue n'est pas signée par Bouchaud : elle est ignorée.",
                        Faute::Ancien => "La liste reçue est plus ancienne que la vôtre : elle est ignorée.",
                        Faute::Illisible => "La liste reçue est faite pour un système plus récent.",
                    }.into();
                }
            },
            Some(Recu::Fichier(f, Ok(o))) if f.est(&o) => {
                let fichier = format!("{}.bo", f.nom);
                match self.prive.as_ref().map(|d| d.remplace(&fichier, &o)) {
                    Some(Ok(())) => {
                        bo::journal(&format!("CATALOGUE propose={}", f.nom));
                        w.demande(Genre::Catalogue, format!("installe\t{fichier}").as_bytes())?;
                        self.a_suivre = 120;
                    }
                    _ => self.message = format!("{} n'a pas pu être enregistré.", f.nom),
                }
            }
            Some(Recu::Fichier(f, Ok(_))) => {
                bo::journal(&format!("CATALOGUE refuse=Empreinte nom={}", f.nom));
                self.message = format!("Ce qui est arrivé n'est pas {} : rien n'a été installé.", f.nom);
            }
            Some(Recu::Liste(Err(e)) | Recu::Fichier(_, Err(e))) => {
                bo::journal(&format!("CATALOGUE echec={e:?}"));
                self.message = dit(e).into();
            }
            None => self.message = "La demande s'est interrompue.".into(),
        }
        Ok(())
    }

    /// Le bureau dit ce qui est installe : une ligne par application.
    fn apprend(&mut self, o: &[u8]) -> bool {
        let neuves: Vec<_> = String::from_utf8_lossy(o).lines().filter_map(|l| l.split_once('\t')).map(|(n, v)| (n.to_string(), v.to_string())).collect();
        let change = neuves != self.installees;
        self.installees = neuves;
        change
    }

    fn touche(&mut self, w: &mut Window, code: u32, unicode: u32, modificateurs: u32) -> std::io::Result<()> {
        let n = self.montrees().len();
        if code == touche::ENTREE { return if n > 0 { self.agit(w, self.choisi) } else { self.rafraichit(); Ok(()) }; }
        if code == touche::ECHAP { self.cherche = Saisie::default(); }
        else if code == touche::HAUT { self.choisi = self.choisi.saturating_sub(1); }
        else if code == touche::BAS { self.choisi = (self.choisi + 1).min(n.saturating_sub(1)); }
        else if let Some(g) = touche::geste(code, unicode) { self.cherche.geste(g, modificateurs & touche::CTRL != 0, 60); self.choisi = 0; }
        // Le choix reste a la vue.
        let (y, h) = (self.choisi as i32 * RANG, w.taille().1 - HAUT - PIED);
        self.defile = self.defile.clamp((y + RANG - h).min(y), y);
        Ok(())
    }

    fn dessine(&self, t: &mut Toile) {
        let (l, h, p) = (t.l, t.h, t.palette);
        let sous = |b: Boite| b.contient(self.survol.0, self.survol.1);
        t.bande(Boite::neuve(0, 0, l, h), p.contenu);
        let montrees = self.montrees();
        for (i, f) in montrees.iter().enumerate() {
            let r = self.rang(l, i);
            if r.y + r.h <= HAUT - 10 || r.y >= h - PIED { continue; }
            t.pave(r, 14, p.champ, 0xff);
            if i == self.choisi { t.filet(r, 14, p.accent, 0x90); }
            let pastille = Boite::neuve(r.x + 14, r.y + 14, 48, 48);
            t.pave(pastille, 13, p.accent, 0xff);
            let initiale: String = f.nom.chars().take(1).collect();
            t.texte_centre(pastille.x, pastille.w, pastille.y + 15, &initiale, p.sur_accent, Corps::C16, true);
            let (x, b) = (r.x + 78, bouton(r));
            t.texte(x, r.y + 11, &f.nom, p.encre, Corps::C14, true);
            let apres = x + t.polices.largeur(&f.nom, Corps::C14, true) + 10;
            let detail = t.polices.tient(&format!("{} · {}", f.version, f.auteur), b.x - 12 - apres, Corps::C13, false);
            t.texte(apres, r.y + 12, &detail, p.encre_tenue, Corps::C13, false);
            let resume = t.polices.tient(&f.resume, b.x - 12 - x, Corps::C13, false);
            t.texte(x, r.y + 33, &resume, p.encre_douce, Corps::C13, false);
            let acces = if f.acces == "aucun" { "Ne demande aucun accès".into() } else { format!("Pourra demander : {}", f.acces) };
            let acces = t.polices.tient(&acces, b.x - 12 - x, Corps::C13, false);
            t.texte(x, r.y + 53, &acces, p.encre_tenue, Corps::C13, false);
            let vient = self.arrive.as_deref() == Some(&f.nom);
            let quoi = f.bouton(self.installee(&f.nom));
            let plein = quoi != Bouton::Ouvrir && !vient && self.tache.is_none();
            t.pave(b, 17, if plein { p.accent } else { p.contenu }, if plein && sous(b) { 0xe0 } else { 0xff });
            if !plein && sous(b) && !vient { t.pave(b, 17, p.survol, p.survol_opacite); }
            t.texte_centre(b.x, b.w, b.y + 9, if vient { "Arrive…" } else { quoi.mot() }, if plein { p.sur_accent } else { p.encre }, Corps::C13, true);
        }
        if montrees.is_empty() {
            let (a, b) = if self.tache.is_some() { ("Un instant…", "Catalogue demande la liste.") }
                else if self.liste.fiches.is_empty() { ("Aucune liste pour l'instant", "Appuyez sur Entrée pour réessayer.") }
                else { ("Rien de ce nom", "Essayez un autre mot, ou Échap pour tout revoir.") };
            t.texte_centre(0, l, h / 2 - 20, a, p.encre, Corps::C16, true);
            t.texte_centre(0, l, h / 2 + 8, b, p.encre_douce, Corps::C13, false);
        }
        // La tete et le pied passent devant ce qui defile.
        t.bande(Boite::neuve(0, 0, l, HAUT - 6), p.contenu);
        let c = champ(l);
        t.pave(c, 12, p.champ, 0xff);
        t.filet(c, 12, p.accent, 0x70);
        let vide = self.cherche.est_vide();
        t.texte(c.x + 16, c.y + 13, if vide { "Chercher une application" } else { self.cherche.texte() }, if vide { p.encre_tenue } else { p.encre }, Corps::C14, false);
        t.bande(Boite::neuve((c.x + 16 + t.polices.largeur(self.cherche.avant(), Corps::C14, false)).min(c.x + c.w - 14), c.y + 12, 1, 18), p.accent);
        t.bande(Boite::neuve(0, h - PIED, l, PIED), p.contenu);
        t.bande(Boite::neuve(0, h - PIED, l, 1), p.separateur);
        let pied = if self.message.is_empty() { "Chaque application est vérifiée, puis vous décidez. Catalogue n'envoie rien sur vous." } else { &self.message };
        let pied = t.polices.tient(pied, l - 2 * MARGE, Corps::C13, false);
        t.texte(MARGE, h - 28, &pied, if self.message.is_empty() { p.encre_tenue } else { p.encre }, Corps::C13, false);
    }
}

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Catalogue")?;
    let mut v = Vue::ouvre();
    bo::journal(&format!("CATALOGUE pret connu={} applications={}", v.connu, v.liste.fiches.len()));
    v.rafraichit();
    w.demande(Genre::Catalogue, b"")?;
    loop {
        v.borne(w.taille().1);
        if !w.en_attente() { w.presente(|t| v.dessine(t))?; }
        let fds: Vec<_> = v.tache.iter().map(Task::fd).collect();
        // Une installation proposee se decide ailleurs : on regarde si elle a eu
        // lieu, un moment. Sinon on dort jusqu'au prochain geste.
        let delai = (v.a_suivre > 0).then_some(Duration::from_secs(1));
        match w.attend(&fds, delai) {
            Event::Fermeture => return Ok(()),
            Event::Delai => { v.a_suivre -= 1; w.demande(Genre::Catalogue, b"")?; }
            Event::Bureau(o) => if v.apprend(&o) { v.a_suivre = 0; },
            Event::Touche { code, unicode, modificateurs } => v.touche(&mut w, code, unicode, modificateurs)?,
            Event::Appui { x, y } => {
                let l = w.taille().0;
                if (HAUT - 6..w.taille().1 - PIED).contains(&y) {
                    if let Some(i) = (0..v.montrees().len()).find(|&i| bouton(v.rang(l, i)).contient(x, y)) { v.agit(&mut w, i)?; }
                }
            }
            Event::Molette { delta, .. } => v.defile -= delta * 40,
            Event::Survol { x, y } => v.survol = (x, y),
            Event::Autre(_) => v.recoit(&mut w)?,
            _ => {}
        }
    }
}
