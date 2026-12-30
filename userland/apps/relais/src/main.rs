//! Relais : un fichier passe d'un telephone a cet ordinateur, ou l'inverse, par le
//! reseau de la maison. Ni compte, ni cable, ni application a installer sur le
//! telephone : il scanne le code et sa page s'ouvre. Application native.
//!
//! Rien n'ecoute avant « Commencer », rien apres « Arrêter ». Le code change a
//! chaque fois ; sans lui, l'ordinateur ne repond rien d'utile. Un fichier recu
//! attend dans le dossier prive que la personne dise ou le ranger.

mod qr;
mod web;

use bo::{touche, Boite, Corps, Courrier, Document, Error, Event, File, Folder, Group, Poste, Quoi, Service, Stream, Toile, Window};
use std::io::{self, Read, Write};
use std::net::SocketAddrV4;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use web::Demande;

const PORT: u16 = 8080;
bo::application! { nom: "Relais", version: "1.0", api: "1.14", ecoute: 8080, icone: "../icone.rgba" }

const MARGE: i32 = 24;
const RANG: i32 = 44;
const BLOC: usize = 256 << 10;

/// Le fichier que le telephone peut prendre.
struct Pose { nom: String, taille: u64, fichier: File }
type Posee = Arc<Mutex<Option<Arc<Pose>>>>;

struct Recu { cle: String, nom: String, taille: u64, en_cours: bool }

enum Message {
    Ouvert(bo::Result<(Service, SocketAddrV4)>),
    Client(Stream),
    /// Le guichet s'est ferme : l'acces a ete retire.
    Coupe,
    Pose(bo::Result<Option<Pose>>),
    Avance(String, u64, u64),
    Pris(String),
    Arrive(Recu),
    Interrompu(String),
    Range(String, bo::Result<Option<String>>),
}

struct Relais {
    /// `None` : lancee hors d'Applications, elle ne garde rien et ne peut donc rien recevoir.
    prive: Option<Folder>,
    groupe: Group<Message>,
    demarre: bool,
    ouvert: Option<(String, qr::Qr)>,
    posee: Posee,
    recus: Vec<Recu>,
    survol: (i32, i32),
    message: String,
}

fn hasard() -> String {
    const LETTRES: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut o = [0; 8];
    bo::hasard(&mut o);
    o.iter().map(|&b| LETTRES[b as usize % LETTRES.len()] as char).collect()
}

/// Ce qui etait arrive en entier et attend encore ; le reste s'efface.
fn en_attente(prive: &Folder) -> Vec<Recu> {
    let Ok(noms) = prive.liste() else { return Vec::new() };
    let noms: Vec<String> = noms.into_iter().map(|e| e.nom).collect();
    let mut recus = Vec::new();
    for n in noms.iter().filter_map(|n| n.strip_prefix("recu-")) {
        let entier = noms.iter().any(|m| m.strip_prefix("entier-") == Some(n));
        match (entier, n.split_once(' '), prive.fichier(&format!("recu-{n}")).and_then(|f| f.taille())) {
            (true, Some((_, nom)), Ok(taille)) => recus.push(Recu { cle: n.into(), nom: nom.into(), taille, en_cours: false }),
            _ => jette(prive, n),
        }
    }
    recus
}

fn jette(prive: &Folder, cle: &str) {
    // La marque d'abord : une coupure ne laisse jamais un fichier dit entier sans contenu.
    let _ = prive.retire(&format!("entier-{cle}"));
    let _ = prive.retire(&format!("recu-{cle}"));
}

/// Une demande du telephone, jusqu'au bout.
fn sert(p: &Poste<Message>, mut s: Stream, code: &str, posee: &Posee) {
    s.delai(Duration::from_secs(20));
    if let Err(e) = repond(p, &mut s, code, posee) { bo::journal(&format!("RELAIS client={:?}", e.kind())); }
    s.termine(Duration::from_secs(20));
}

fn repond(p: &Poste<Message>, s: &mut Stream, code: &str, posee: &Posee) -> io::Result<()> {
    let (demande, corps) = web::lis(s, code)?;
    let pose = posee.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match (demande, pose) {
        (Demande::Page, pose) => web::repond(s, "200 OK", "text/html", web::page(code, pose.as_deref().map(|f| (f.nom.as_str(), f.taille))).as_bytes()),
        (Demande::Prendre, Some(f)) => {
            s.write_all(web::tete_fichier(&f.nom, f.taille).as_bytes())?;
            let (mut fait, mut bloc) = (0, vec![0; BLOC]);
            while fait < f.taille && !p.arrete() {
                let voulu = (f.taille - fait).min(BLOC as u64) as usize;
                let n = f.fichier.lis_a(fait, &mut bloc[..voulu])?;
                // Raccourci pendant l'envoi : couper vaut mieux que completer.
                if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
                s.write_all(&bloc[..n])?;
                fait += n as u64;
                p.envoie(Message::Avance(f.nom.clone(), fait, f.taille));
            }
            p.envoie(Message::Pris(f.nom.clone()));
            Ok(())
        }
        (Demande::Donner { nom, taille }, _) => match recoit(p, s, &nom, taille, corps) {
            Ok(r) => { p.envoie(Message::Arrive(r)); web::repond(s, "200 OK", "text/plain", b"ok") }
            Err(e) => { p.envoie(Message::Interrompu(nom)); Err(e) }
        },
        _ => web::repond(s, "404 Not Found", "text/plain", "Rien ici.".as_bytes()),
    }
}

fn recoit(p: &Poste<Message>, s: &mut Stream, nom: &str, taille: u64, mut corps: Vec<u8>) -> io::Result<Recu> {
    let prive = Folder::prive()?;
    let cle = format!("{} {nom}", hasard());
    let mut ecrit = || -> io::Result<()> {
        let f = prive.cree(&format!("recu-{cle}"))?;
        corps.truncate(taille.min(usize::MAX as u64) as usize);
        f.ecris_a(0, &corps)?;
        let (mut fait, mut bloc) = (corps.len() as u64, vec![0; BLOC]);
        while fait < taille {
            if p.arrete() { return Err(io::ErrorKind::Interrupted.into()); }
            let voulu = (taille - fait).min(BLOC as u64) as usize;
            let n = s.read(&mut bloc[..voulu])?;
            if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
            f.ecris_a(fait, &bloc[..n])?;
            fait += n as u64;
            p.envoie(Message::Avance(nom.into(), fait, taille));
        }
        f.durable()?;
        prive.cree(&format!("entier-{cle}"))?.durable()?;
        Ok(())
    };
    ecrit().inspect_err(|_| jette(&prive, &cle))?;
    Ok(Recu { cle, nom: nom.into(), taille, en_cours: false })
}

/// La personne choisit ou ranger ; le fichier quitte alors le dossier prive.
fn range(cle: &str, nom: &str) -> bo::Result<Option<String>> {
    let prive = Folder::prive()?;
    let Some(d) = Document::enregistre(nom)? else { return Ok(None) };
    let (source, vers) = (prive.fichier(&format!("recu-{cle}"))?, d.a_ecrire()?);
    let taille = source.taille()?;
    vers.retaille(0)?;
    let (mut fait, mut bloc) = (0, vec![0; BLOC]);
    while fait < taille {
        let n = source.lis_a(fait, &mut bloc)?;
        if n == 0 { return Err(Error::Materiel); }
        vers.ecris_a(fait, &bloc[..n])?;
        fait += n as u64;
    }
    vers.durable()?;
    jette(&prive, cle);
    Ok(Some(d.nom().into()))
}

fn choisit() -> bo::Result<Option<Pose>> {
    let Some(d) = Document::ouvre()? else { return Ok(None) };
    let fichier = d.fichier()?;
    Ok(Some(Pose { nom: d.nom().into(), taille: fichier.taille()?, fichier }))
}

fn commencer(l: i32, h: i32) -> Boite { Boite::neuve((l - 200) / 2, h / 2 + 34, 200, 46) }
fn carte() -> Boite { Boite::neuve(MARGE, MARGE, 232, 232) }
fn choisir(l: i32) -> Boite { Boite::neuve(280, 168, (l - 280 - MARGE).min(230), 40) }
fn retirer(l: i32) -> Boite { let c = choisir(l); Boite::neuve(c.x + c.w + 12, c.y, 100, 40) }
fn arreter(l: i32, h: i32) -> Boite { Boite::neuve(l - MARGE - 104, h - 42, 104, 32) }
fn rang(l: i32, i: usize) -> Boite { Boite::neuve(MARGE, 300 + i as i32 * RANG, l - 2 * MARGE, RANG - 6) }
/// Ce qui tient au-dessus du pied.
fn visibles(h: i32) -> usize { ((h - 52 - 300) / RANG).max(1) as usize }
fn ranger(l: i32, i: usize) -> Boite { let r = rang(l, i); Boite::neuve(r.x + r.w - 206, r.y + 4, 120, 30) }
fn jeter(l: i32, i: usize) -> Boite { let r = rang(l, i); Boite::neuve(r.x + r.w - 80, r.y + 4, 72, 30) }

impl Relais {
    fn neuf() -> io::Result<Relais> {
        let prive = Folder::prive().ok();
        let recus = prive.as_ref().map(en_attente).unwrap_or_default();
        Ok(Relais { prive, groupe: Group::neuf()?, demarre: false, ouvert: None, posee: Posee::default(), recus, survol: (-1, -1), message: String::new() })
    }

    fn commence(&mut self) {
        if self.demarre { return; }
        self.message.clear();
        self.demarre = self.groupe.lance(|p| {
            let debut = Instant::now();
            // Le guichet precedent met un instant a se fermer.
            let service = loop {
                match Service::ouvre(PORT) {
                    Err(Error::ExisteDeja) if debut.elapsed() < Duration::from_secs(3) => std::thread::sleep(Duration::from_millis(100)),
                    r => break r,
                }
            };
            p.envoie(Message::Ouvert(service.and_then(|s| s.adresse().map(|a| (s, a)))));
        }).is_ok();
    }

    /// Lacher le groupe arrete le guichet et les envois en cours.
    fn arrete(&mut self, message: &str) -> io::Result<()> {
        self.groupe = Group::neuf()?;
        (self.demarre, self.ouvert) = (false, None);
        *self.posee.lock().unwrap_or_else(|e| e.into_inner()) = None;
        for r in &mut self.recus { r.en_cours = false; }
        self.message = message.into();
        bo::journal("RELAIS arrete=1");
        Ok(())
    }

    fn recoit(&mut self, w: &mut Window, m: Message) -> io::Result<()> {
        match m {
            Message::Ouvert(Ok((service, adresse))) => {
                let lien = format!("http://{adresse}/{}", hasard());
                #[cfg(feature = "banc")]
                bo::journal(&format!("RELAIS lien={lien}"));
                bo::journal("RELAIS ouvert=1");
                let Some(q) = qr::code(&lien) else { return self.arrete("Cette adresse ne tient pas dans un code.") };
                self.ouvert = Some((lien, q));
                self.groupe.lance(move |p| while !p.arrete() {
                    match service.accueille(Duration::from_millis(300)) {
                        Ok(c) => { p.envoie(Message::Client(c)); }
                        Err(Error::Delai) => {}
                        Err(_) => { p.envoie(Message::Coupe); return; }
                    }
                })?;
            }
            Message::Ouvert(Err(e)) => {
                bo::journal(&format!("RELAIS ouvert={e:?}"));
                self.arrete(match e {
                    Error::Refuse => "Sans votre accord, aucun appareil ne peut joindre Relais. Cela se change dans Permissions.",
                    Error::ExisteDeja => "Une autre application attend déjà des appareils à cette place.",
                    Error::Introuvable => "Cet ordinateur n'est sur aucun réseau. Connectez-le, puis recommencez.",
                    _ => "Relais n'a pas pu s'ouvrir. Recommencez dans un instant.",
                })?;
            }
            Message::Client(c) => {
                let Some((lien, _)) = &self.ouvert else { return Ok(()) };
                let (code, posee) = (lien.rsplit('/').next().unwrap_or("").to_string(), self.posee.clone());
                self.groupe.lance(move |p| sert(p, c, &code, &posee))?;
            }
            Message::Coupe => self.arrete("L'accès au réseau local a été retiré.")?,
            Message::Pose(Ok(Some(f))) => {
                bo::journal(&format!("RELAIS pose=\"{}\" octets={}", f.nom, f.taille));
                self.message = "Sur le téléphone, rechargez la page pour le voir.".into();
                *self.posee.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
            }
            Message::Pose(Ok(None)) => {}
            Message::Pose(Err(e)) => self.message = format!("Ce fichier ne s'ouvre pas : {e}."),
            Message::Avance(nom, fait, total) => self.message = format!("{nom} : {} %", fait * 100 / total.max(1)),
            Message::Pris(nom) => { bo::journal(&format!("RELAIS pris=\"{nom}\"")); self.message = format!("« {nom} » est sur le téléphone."); }
            Message::Arrive(r) => {
                bo::journal(&format!("RELAIS recu=\"{}\" octets={}", r.nom, r.taille));
                self.message = "Choisissez où le ranger.".into();
                let _ = w.previens(&format!("« {} » est arrivé.", r.nom));
                self.recus.insert(0, r);
            }
            Message::Interrompu(nom) => { bo::journal("RELAIS interrompu=1"); self.message = format!("« {nom} » n'est pas arrivé en entier : il est effacé."); }
            Message::Range(cle, r) => {
                bo::journal(&format!("RELAIS range={r:?}"));
                for x in self.recus.iter_mut().filter(|x| x.cle == cle) { x.en_cours = false; }
                match r {
                    Ok(Some(nom)) => { self.recus.retain(|x| x.cle != cle); self.message = format!("« {nom} » est rangé."); }
                    Ok(None) => {}
                    Err(e) => self.message = format!("Il n'a pas pu être rangé : {e}. Il reste ici."),
                }
            }
        }
        Ok(())
    }

    fn clic(&mut self, (l, h): (i32, i32), x: i32, y: i32) -> io::Result<()> {
        if self.ouvert.is_none() {
            if commencer(l, h).contient(x, y) { self.commence(); }
            return Ok(());
        }
        if arreter(l, h).contient(x, y) { return self.arrete(""); }
        if choisir(l).contient(x, y) { return self.groupe.lance(|p| { p.envoie(Message::Pose(choisit())); }); }
        if retirer(l).contient(x, y) { *self.posee.lock().unwrap_or_else(|e| e.into_inner()) = None; return Ok(()); }
        for (i, r) in self.recus.iter_mut().take(visibles(h)).enumerate().filter(|(_, r)| !r.en_cours) {
            if ranger(l, i).contient(x, y) {
                r.en_cours = true;
                let (cle, nom) = (r.cle.clone(), r.nom.clone());
                return self.groupe.lance(move |p| { let fait = range(&cle, &nom); p.envoie(Message::Range(cle, fait)); });
            }
            if jeter(l, i).contient(x, y) {
                if let Some(d) = &self.prive { jette(d, &r.cle); }
                self.recus.remove(i);
                return Ok(());
            }
        }
        Ok(())
    }

    fn dessine(&self, t: &mut Toile) {
        let (l, h, p) = (t.l, t.h, t.palette);
        let bouton = |t: &mut Toile, b: Boite, mot: &str, plein: bool, actif: bool| {
            t.pave(b, 11, if plein && actif { p.accent } else { p.champ }, 0xff);
            if actif && b.contient(self.survol.0, self.survol.1) { t.pave(b, 11, p.survol, p.survol_opacite); }
            let encre = if !actif { p.encre_tenue } else if plein { p.sur_accent } else { p.encre };
            t.texte_centre(b.x, b.w, b.y + (b.h - 16) / 2, mot, encre, Corps::C13, true);
        };
        t.bande(Boite::neuve(0, 0, l, h), p.contenu);
        let Some((lien, q)) = &self.ouvert else {
            t.texte_centre(0, l, h / 2 - 66, "Un fichier, du téléphone à l'ordinateur", p.encre, Corps::C16, true);
            t.texte_centre(0, l, h / 2 - 34, "Ou l'inverse. Le téléphone scanne un code, sans rien installer.", p.encre_douce, Corps::C13, false);
            t.texte_centre(0, l, h / 2 - 12, "Tout reste sur votre réseau.", p.encre_douce, Corps::C13, false);
            bouton(t, commencer(l, h), if self.demarre { "Un instant…" } else { "Commencer" }, true, !self.demarre);
            let message = if self.message.is_empty() && !self.recus.is_empty() {
                format!("{} en attente d'être rangé{}.", if self.recus.len() == 1 { "Un fichier".into() } else { format!("{} fichiers", self.recus.len()) }, if self.recus.len() == 1 { "" } else { "s" })
            } else { self.message.clone() };
            let message = t.polices.tient(&message, l - 2 * MARGE, Corps::C13, false);
            return t.texte_centre(0, l, h / 2 + 100, &message, p.encre, Corps::C13, false);
        };
        // Noir sur blanc quel que soit le theme : un appareil photo lit mal l'inverse.
        let c = carte();
        t.pave(c, 14, 0xffffff, 0xff);
        let (pas, bord) = (7, (c.w - 7 * qr::COTE as i32) / 2);
        for (y, ligne) in q.iter().enumerate() {
            for (x, _) in ligne.iter().enumerate().filter(|(_, n)| **n) {
                t.bande(Boite::neuve(c.x + bord + x as i32 * pas, c.y + bord + y as i32 * pas, pas, pas), 0x000000);
            }
        }
        let x = c.x + c.w + 24;
        t.texte(x, 30, "Scannez ce code avec le téléphone", p.encre, Corps::C16, true);
        t.texte(x, 60, "Il doit être sur le même réseau. Sans appareil photo :", p.encre_douce, Corps::C13, false);
        t.texte(x, 82, lien, p.encre, Corps::C13, true);
        let pose = self.posee.lock().unwrap_or_else(|e| e.into_inner()).clone();
        t.texte(x, 122, "À donner au téléphone", p.encre_douce, Corps::C13, true);
        let texte = pose.as_ref().map_or("Rien pour l'instant.".into(), |f| format!("{}, {}", f.nom, web::taille(f.taille)));
        let texte = t.polices.tient(&texte, l - x - MARGE, Corps::C13, false);
        t.texte(x, 142, &texte, p.encre, Corps::C13, false);
        bouton(t, choisir(l), if pose.is_some() { "En choisir un autre…" } else { "Choisir un fichier…" }, true, true);
        if pose.is_some() { bouton(t, retirer(l), "Retirer", false, true); }

        let reste = self.recus.len().saturating_sub(visibles(h));
        let titre = match (self.recus.len(), reste) {
            (0, _) => "Ce que le téléphone donne arrivera ici.".into(),
            (_, 0) => "Reçus".into(),
            (_, n) => format!("Reçus ({n} de plus en dessous)"),
        };
        t.texte(MARGE, 274, &titre, p.encre_douce, Corps::C13, !self.recus.is_empty());
        for (i, r) in self.recus.iter().take(visibles(h)).enumerate() {
            let b = rang(l, i);
            t.pave(b, 10, p.champ, 0x80);
            let texte = t.polices.tient(&format!("{}, {}", r.nom, web::taille(r.taille)), b.w - 234, Corps::C13, false);
            t.texte(b.x + 14, b.y + 11, &texte, p.encre, Corps::C13, false);
            bouton(t, ranger(l, i), "Ranger…", true, !r.en_cours);
            bouton(t, jeter(l, i), "Jeter", false, !r.en_cours);
        }
        t.bande(Boite::neuve(0, h - 52, l, 1), p.separateur);
        let message = t.polices.tient(&self.message, l - 2 * MARGE - 120, Corps::C13, false);
        t.texte(MARGE, h - 34, &message, p.encre, Corps::C13, false);
        bouton(t, arreter(l, h), "Arrêter", false, true);
    }
}

fn main() -> io::Result<()> {
    let mut w = Window::open("Relais")?;
    let mut r = Relais::neuf()?;
    bo::journal(&format!("RELAIS pret attente={}", r.recus.len()));
    loop {
        if !w.en_attente() { w.presente(|t| r.dessine(t))?; }
        match w.attend_groupe(&mut r.groupe, None) {
            Quoi::Groupe(Courrier::Message(m)) => r.recoit(&mut w, m)?,
            Quoi::Groupe(Courrier::Interrompu) => {}
            Quoi::Fenetre(Event::Fermeture) => return Ok(()),
            Quoi::Fenetre(Event::Appui { x, y }) => r.clic(w.taille(), x, y)?,
            Quoi::Fenetre(Event::Touche { code: touche::ENTREE, .. }) if r.ouvert.is_none() => r.commence(),
            Quoi::Fenetre(Event::Survol { x, y }) => r.survol = (x, y),
            Quoi::Fenetre(_) => {}
        }
    }
}
