//! BOUCHAUD_ASSISTANT_AGIT_V1 : ce que l'Assistant fait quand on le lui demande.
//!
//! La PHRASE DE LA PERSONNE, et elle seule, est comprise par `agent-core`, qui
//! ne sait rendre qu'une ligne d'une courte liste (`agent-core::GESTES`). Ce que
//! dit le modele de langage ne passe jamais par ici : une page ou un document
//! piege qu'il resumerait ne peut rien declencher.
//!
//! Le NOYAU pose la question (`question.rs`), au-dessus des fenetres : aucune
//! application ne peut y repondre. Rien ne change avant l'accord, sauf ouvrir
//! une application, qui n'accorde ni ne modifie rien.
use crate::gui::apps::terminal_exec::{self, sur_place};
use crate::gui::atelier::question as g;
use alloc::{format, string::String, vec::Vec};
use bouchaud_agent_core::{geste, Risque};

/// Au-dela, ce n'est pas un geste demande en une phrase.
const PHRASE_MAX: usize = 400;

/// Le premier octet de la reponse au client ; un texte UTF-8 peut suivre.
const RIEN: u8 = 0;
const QUESTION: u8 = 1;
const FAIT: u8 = 2;
const ECHEC: u8 = 3;
const REFUSE: u8 = 4;

#[derive(Clone)]
pub struct Geste { pub phrase: String, pub ligne: String, pub dit: &'static str, pub danger: bool }

struct Etat {
    /// Le client servi (0 : aucun) : un geste a la fois.
    pid: u32,
    /// La question, et depuis quand elle est montree (0 : pas encore).
    attente: Option<(Geste, u64)>,
    cours: Option<u64>,
    a_dire: Vec<Vec<u8>>,
}

static ETAT: crate::kernel::sync::SpinLock<Etat> =
    crate::kernel::sync::SpinLock::new(Etat { pid: 0, attente: None, cours: None, a_dire: Vec::new() });

fn message(code: u8, texte: &str) -> Vec<u8> {
    let mut m = alloc::vec![code];
    m.extend_from_slice(texte.trim().as_bytes());
    m
}

/// L'Assistant transmet ce que la personne vient d'ecrire. Il recoit toujours
/// une reponse : `RIEN` lui rend la main.
pub fn demande(pid: u32, charge: &[u8], devant: bool) {
    let phrase = core::str::from_utf8(charge).ok().filter(|p| devant && p.len() <= PHRASE_MAX);
    let compris = phrase.and_then(|p| geste(p).map(|c| (p, c)));
    let mut e = ETAT.lock();
    if e.pid != 0 && e.pid != pid { drop(e); return occupe(pid); }
    *e = Etat { pid, attente: None, cours: None, a_dire: Vec::new() };
    let Some((phrase, p)) = compris else {
        e.a_dire.push(message(RIEN, ""));
        return;
    };
    // Le nom de la commande seul : ce qui est ecrit reste chez la personne.
    crate::serial_println!("BOUCHAUD_ASSISTANT_GESTE demande commande={} risque={:?}", p.ligne.split(' ').next().unwrap_or(""), p.risque);
    if p.risque == Risque::Lecture {
        drop(e);
        return execute(&p.ligne);
    }
    if !crate::gui::question::sollicite() {
        e.a_dire.push(message(REFUSE, ""));
        return;
    }
    let propre: String = phrase.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    e.a_dire.push(message(QUESTION, ""));
    e.attente = Some((Geste { phrase: propre, ligne: p.ligne, dit: p.dit, danger: p.risque == Risque::Danger }, 0));
}

/// Un second Assistant pendant une question : le sien s'en remet au modele.
static AUTRES: crate::kernel::sync::SpinLock<Vec<u32>> = crate::kernel::sync::SpinLock::new(Vec::new());
fn occupe(pid: u32) {
    let mut a = AUTRES.lock();
    if a.len() < 8 && !a.contains(&pid) { a.push(pid); }
}

fn execute(ligne: &str) {
    if sur_place(ligne) {
        // Verrouille l'ecran du bureau, ou arrete la machine sous lui.
        let sortie = crate::shell::run_capture(ligne, &mut 0);
        return conclut(crate::shell::last_status(), &sortie);
    }
    match terminal_exec::lance_shell(ligne, 0) {
        Some(n) => ETAT.lock().cours = Some(n),
        None => conclut(1, "Bouchaud Commande exécute déjà quelque chose : recommencez dans un instant."),
    }
}

fn conclut(code: i32, sortie: &str) {
    crate::serial_println!("BOUCHAUD_ASSISTANT_GESTE fini code={}", code);
    ETAT.lock().a_dire.push(message(if code == 0 { FAIT } else { ECHEC }, sortie));
}

/// Faut-il repeindre ? `couverte` : une autre question du systeme passe devant.
pub fn avance(couverte: bool, maintenant: u64) -> bool {
    match ETAT.lock().attente.as_mut() {
        Some((_, depuis)) if couverte => { *depuis = 0; false }
        Some((_, depuis)) if *depuis == 0 => { *depuis = maintenant.max(1); true }
        _ => false,
    }
}

pub fn montre() -> Option<Geste> { ETAT.lock().attente.as_ref().map(|(g, _)| g.clone()) }
pub fn pose() -> bool { ETAT.lock().attente.is_some() }
pub fn depuis() -> Option<u64> { ETAT.lock().attente.as_ref().map(|(_, d)| *d) }

pub fn clic(l: i32, h: i32, x: i32, y: i32, montre: Option<u64>, maintenant: u64) -> Option<bool> {
    let (geste, posee) = ETAT.lock().attente.clone()?;
    let age = if posee == 0 { 0 } else { maintenant.saturating_sub(crate::gui::question::depuis(posee, montre, maintenant)) };
    let reponse = g::clic(l, h, x, y, age);
    if matches!(reponse, g::Clic::Dehors | g::Clic::Rien) { return Some(reponse == g::Clic::Rien); }
    let a = crate::gui::question::Accord::Geste(geste);
    if reponse == g::Clic::Permettre { crate::gui::question::accorde(a) } else { a.refuse() }
    Some(true)
}

/// Le geste que la personne a lu, s'il attend toujours.
pub(crate) fn accepte(lu: &Geste) {
    let meme = {
        let mut e = ETAT.lock();
        let meme = e.attente.as_ref().is_some_and(|(g, _)| g.ligne == lu.ligne && g.phrase == lu.phrase);
        if meme { e.attente = None; }
        meme
    };
    crate::serial_println!("BOUCHAUD_ASSISTANT_GESTE accord={}", meme as u8);
    if meme { execute(&lu.ligne); }
}

pub(crate) fn refuse() {
    let mut e = ETAT.lock();
    if e.attente.take().is_none() { return; }
    e.a_dire.push(message(REFUSE, ""));
    drop(e);
    crate::serial_println!("BOUCHAUD_ASSISTANT_GESTE accord=0");
}

/// Porte les reponses au client `pid`, a chaque tour du bureau.
pub fn livre(pid: u32, mut envoie: impl FnMut(&[u8]) -> bool) {
    {
        let mut a = AUTRES.lock();
        if let Some(i) = a.iter().position(|p| *p == pid) { if envoie(&[RIEN]) { a.remove(i); } }
    }
    let cours = { let e = ETAT.lock(); if e.pid != pid { return } e.cours };
    if let Some(r) = cours.and_then(terminal_exec::resultat) {
        ETAT.lock().cours = None;
        conclut(r.code, &r.sortie);
    }
    let mut e = ETAT.lock();
    while let Some(m) = e.a_dire.first() {
        if !envoie(m) { return }
        e.a_dire.remove(0);
    }
    if e.attente.is_none() && e.cours.is_none() { e.pid = 0; }
}

/// Sa fenetre est fermee : sa question aussi.
pub fn oublie(pid: u32) {
    AUTRES.lock().retain(|p| *p != pid);
    let mut e = ETAT.lock();
    if e.pid == pid { *e = Etat { pid: 0, attente: None, cours: None, a_dire: Vec::new() }; }
}

/// La question, telle qu'elle est posee : (titre, demande, commande, note).
pub fn textes(g: &Geste) -> (String, String, String, &'static str) {
    (format!("{} ?", g.dit), format!("Vous avez écrit : « {} »", g.phrase), format!("$ {}", g.ligne),
     if g.danger { "Effet immédiat, sans retour en arrière automatique." } else { "Rien n'a encore changé." })
}
