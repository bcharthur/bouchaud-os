//! Un travail long hors de la boucle de la fenetre : elle reste vivante, suit
//! l'avancement et peut l'arreter.

use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Ce que le travail lit et publie pendant qu'il tourne.
#[derive(Default)]
pub struct Suivi {
    arrete: AtomicBool,
    fait: AtomicU64,
}

impl Suivi {
    /// La personne a-t-elle demande l'arret ? A verifier souvent.
    pub fn arrete(&self) -> bool { self.arrete.load(Relaxed) }
    pub(crate) fn arrete_tout(&self) { self.arrete.store(true, Relaxed); }
    pub fn avance(&self, n: u64) { self.fait.fetch_add(n, Relaxed); }
    pub fn fait(&self) -> u64 { self.fait.load(Relaxed) }
}

pub struct Task<R> {
    suivi: Arc<Suivi>,
    fin: Receiver<R>,
    reveil: PipeReader,
}

/// Reveille la boucle a la fin du travail, meme s'il panique.
struct Reveil(PipeWriter);
impl Drop for Reveil {
    fn drop(&mut self) { let _ = self.0.write_all(b"."); }
}

impl<R: Send + 'static> Task<R> {
    pub fn lance(travail: impl FnOnce(&Suivi) -> R + Send + 'static) -> std::io::Result<Self> {
        let (reveil, ecrit) = std::io::pipe()?;
        let (rend, fin) = channel();
        let suivi = Arc::new(Suivi::default());
        let s = suivi.clone();
        std::thread::Builder::new().name("bo-tache".into()).spawn(move || {
            let _reveil = Reveil(ecrit);
            let _ = rend.send(travail(&s));
        })?;
        Ok(Task { suivi, fin, reveil })
    }

    /// Le descripteur a surveiller dans [`crate::Window::attend`] : lisible
    /// quand le travail est fini.
    pub fn fd(&self) -> RawFd { self.reveil.as_raw_fd() }
    pub fn suivi(&self) -> &Suivi { &self.suivi }
    pub fn arrete(&self) { self.suivi.arrete.store(true, Relaxed); }

    /// Attend la fin. `None` : le travail s'est interrompu sans resultat.
    pub fn resultat(mut self) -> Option<R> {
        let _ = self.reveil.read(&mut [0u8; 1]);
        self.fin.recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rend_son_resultat_et_s_arrete_sur_demande() {
        let t = Task::lance(|s| { s.avance(3); 42 }).unwrap();
        assert_eq!((&t.reveil).read(&mut [0u8; 1]).unwrap(), 1);
        assert_eq!((t.suivi().fait(), t.resultat()), (3, Some(42)));

        let t = Task::lance(|s| { while !s.arrete() { std::thread::yield_now(); } "arrete" }).unwrap();
        t.arrete();
        assert_eq!(t.resultat(), Some("arrete"));
    }

    #[test]
    fn un_travail_qui_panique_reveille_la_boucle_sans_resultat() {
        let t: Task<u8> = Task::lance(|_| panic!("essai")).unwrap();
        assert_eq!(t.resultat(), None);
    }
}
