//! BOUCHAUD_GROUPE_V1 : plusieurs travaux, un seul endroit ou attendre.
//!
//! Chaque travail envoie des messages d'UN type a la fenetre, qui les recoit dans
//! la meme boucle que les gestes de la personne ([`crate::Window::attend_groupe`]).
//! Ni verrou a partager, ni fil oublie : lacher le groupe arrete ses travaux. Un
//! travail qui panique le dit au lieu de disparaitre ; dans une application batie
//! avec `panic = "abort"`, elle tombe et le systeme l'explique a la personne.

use crate::canal::{Channel, Message};
use crate::capacite::{Error, Result};
use crate::tache::Suivi;
use std::collections::VecDeque;
use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Travaux menes de front, sans autre precision ; les suivants attendent leur tour.
const DE_FRONT: usize = 6;
/// Messages en attente : au-dela, qui envoie attend que la fenetre suive.
const EN_ATTENTE: usize = 256;

type Travail<M> = Box<dyn FnOnce(&Poste<M>) + Send>;

struct Commun<M> { suivi: Suivi, reveil: PipeWriter, sonne: AtomicBool, actifs: AtomicUsize, de_front: usize, file: Mutex<VecDeque<Travail<M>>> }

impl<M> Commun<M> {
    /// Un octet au plus dans le tube, quel que soit le nombre de messages.
    fn sonne(&self) { if !self.sonne.swap(true, SeqCst) { let _ = (&self.reveil).write_all(b"."); } }
    fn suivant(&self) -> Option<Travail<M>> { if self.suivi.arrete() { None } else { self.file.lock().unwrap_or_else(|e| e.into_inner()).pop_front() } }
}

/// Ce qu'un travail recoit pour parler a la fenetre.
pub struct Poste<M> { commun: Arc<Commun<M>>, envoi: SyncSender<Option<M>> }

impl<M> Poste<M> {
    /// Faux : plus personne n'ecoute, le travail peut finir.
    pub fn envoie(&self, m: M) -> bool { self.depose(Some(m)) }
    fn depose(&self, m: Option<M>) -> bool {
        let recu = !self.arrete() && self.envoi.send(m).is_ok();
        self.commun.sonne();
        recu
    }
    /// Le groupe est lache ou arrete. A verifier souvent.
    pub fn arrete(&self) -> bool { self.commun.suivi.arrete() }
}

pub struct Group<M> { commun: Arc<Commun<M>>, envoi: SyncSender<Option<M>>, courrier: Receiver<Option<M>>, reveil: PipeReader }

/// Ce qu'on trouve dans le courrier du groupe.
#[derive(Debug, PartialEq, Eq)]
pub enum Courrier<M> { Message(M), /** Un travail a panique : son resultat ne viendra pas. */ Interrompu }

struct Garde<'a, M>(&'a Poste<M>);
impl<M> Drop for Garde<'_, M> {
    fn drop(&mut self) { if std::thread::panicking() { self.0.depose(None); } }
}

impl<M: Send + 'static> Group<M> {
    pub fn neuf() -> std::io::Result<Group<M>> { Group::de_front(DE_FRONT) }

    /// `n` travaux de front au lieu de six : pour qui sert plusieurs appareils et
    /// doit garder des places a la personne.
    pub fn de_front(n: usize) -> std::io::Result<Group<M>> {
        let (reveil, ecrit) = std::io::pipe()?;
        let (envoi, courrier) = sync_channel(EN_ATTENTE);
        let commun = Commun { suivi: Suivi::default(), reveil: ecrit, sonne: AtomicBool::new(false), actifs: AtomicUsize::new(0), de_front: n.clamp(1, 32), file: Mutex::default() };
        Ok(Group { commun: Arc::new(commun), envoi, courrier, reveil })
    }

    /// Mene `travail` a cote de la fenetre ; au-dela du nombre de front, il attend.
    pub fn lance(&self, travail: impl FnOnce(&Poste<M>) + Send + 'static) -> std::io::Result<()> {
        self.commun.file.lock().unwrap_or_else(|e| e.into_inner()).push_back(Box::new(travail));
        if self.commun.actifs.fetch_add(1, SeqCst) >= self.commun.de_front { self.commun.actifs.fetch_sub(1, SeqCst); return Ok(()); }
        self.fil(|p| loop {
            while let Some(t) = p.commun.suivant() {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { let _garde = Garde(p); t(p) }));
            }
            p.commun.actifs.fetch_sub(1, SeqCst);
            // Un travail pose entre la file vide et ce decompte n'aurait eu personne.
            if p.commun.file.lock().unwrap_or_else(|e| e.into_inner()).is_empty() || p.arrete()
                || p.commun.actifs.fetch_add(1, SeqCst) >= p.commun.de_front && { p.commun.actifs.fetch_sub(1, SeqCst); true } { return; }
        }).inspect_err(|_| { self.commun.actifs.fetch_sub(1, SeqCst); })
    }

    /// Chaque message de `canal` rejoint ceux du groupe, jusqu'a sa fermeture,
    /// annoncee par [`Error::Ferme`].
    pub fn ecoute(&self, canal: Arc<Channel>, traduit: impl Fn(Result<Message>) -> M + Send + 'static) -> std::io::Result<()> {
        self.fil(move |p| while !p.arrete() {
            match canal.recoit(Duration::from_millis(500)) {
                Err(Error::Delai) => {}
                r => { let fin = r.is_err(); if !p.envoie(traduit(r)) || fin { return; } }
            }
        })
    }

    fn fil(&self, f: impl FnOnce(&Poste<M>) + Send + 'static) -> std::io::Result<()> {
        let poste = Poste { commun: self.commun.clone(), envoi: self.envoi.clone() };
        std::thread::Builder::new().name("bo-groupe".into()).spawn(move || f(&poste)).map(|_| ())
    }

    /// Le prochain message, sans attendre.
    pub fn prends(&mut self) -> Option<Courrier<M>> {
        let lit = |g: &Self| g.courrier.try_recv().ok().map(|m| m.map_or(Courrier::Interrompu, Courrier::Message));
        if let Some(m) = lit(self) { return Some(m); }
        // Eteindre, PUIS relire : un message arrive entre les deux n'est pas perdu.
        if self.commun.sonne.load(SeqCst) {
            let _ = self.reveil.read(&mut [0u8; 1]);
            self.commun.sonne.store(false, SeqCst);
        }
        lit(self)
    }

    /// Lisible quand un message attend.
    pub fn fd(&self) -> RawFd { self.reveil.as_raw_fd() }
}

impl<M> Drop for Group<M> {
    fn drop(&mut self) {
        self.commun.suivi.arrete_tout();
        self.commun.file.lock().unwrap_or_else(|e| e.into_inner()).clear();
        // Ceux qui attendaient de la place : leur envoi echoue des que `courrier` part.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tout(g: &mut Group<usize>, n: usize) -> (Vec<usize>, usize) {
        let (mut v, mut rates) = (Vec::new(), 0);
        while v.len() + rates < n {
            match g.prends() {
                Some(Courrier::Message(m)) => v.push(m),
                Some(Courrier::Interrompu) => rates += 1,
                None => { let mut fds = [crate::fenetre::PollFd { fd: g.fd(), events: 1, revents: 0 }]; assert!(crate::fenetre::pret(&mut fds, Some(Duration::from_secs(10))).unwrap(), "reveil perdu"); }
            }
        }
        v.sort();
        (v, rates)
    }

    #[test]
    fn tout_arrive_meme_plus_que_de_place() {
        let mut g = Group::neuf().unwrap();
        for i in 0..40 { g.lance(move |p| for j in 0..50 { assert!(p.envoie(i * 50 + j)); }).unwrap(); }
        assert_eq!(tout(&mut g, 2000), ((0..2000).collect(), 0));
        // Le groupe ressert une fois ses fils partis.
        std::thread::sleep(Duration::from_millis(50));
        g.lance(|p| { p.envoie(7); }).unwrap();
        assert_eq!(tout(&mut g, 1), (vec![7], 0));
    }

    #[test]
    fn un_travail_qui_panique_le_dit_et_n_arrete_pas_les_autres() {
        let mut g = Group::neuf().unwrap();
        for i in 0..12 { g.lance(move |p| { assert!(i % 4 != 0, "essai"); p.envoie(i); }).unwrap(); }
        assert_eq!(tout(&mut g, 12), (vec![1, 2, 3, 5, 6, 7, 9, 10, 11], 3));
    }

    #[test]
    fn lacher_le_groupe_arrete_ses_travaux() {
        let finis = Arc::new(AtomicUsize::new(0));
        let g = Group::<usize>::neuf().unwrap();
        for _ in 0..DE_FRONT { let f = finis.clone(); g.lance(move |p| { while p.envoie(1) {} f.fetch_add(1, SeqCst); }).unwrap(); }
        let jamais = finis.clone();
        g.lance(move |_| { jamais.fetch_add(100, SeqCst); }).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        drop(g);
        for _ in 0..200 { if finis.load(SeqCst) == DE_FRONT { break; } std::thread::sleep(Duration::from_millis(10)); }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(finis.load(SeqCst), DE_FRONT, "tous finis, et celui qui attendait n'a jamais commence");
    }
}
