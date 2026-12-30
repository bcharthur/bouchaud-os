//! Les partages que leur application n'a pas encore pris (BOUCHAUD_PARTAGE_V1).
//!
//! Peu de places pour tout le systeme : chacune se rend d'elle-meme. L'application
//! choisie s'arrete avant d'ecouter : aussitot. Elle s'est figee : au bout de
//! `DUREE_MS`, plus que la patience de celle qui envoie.
//!
//! Rien ne se ferme ici : ce qui part est rendu a l'appelant, hors de son verrou.

use alloc::string::String;
use alloc::vec::Vec;

pub const MAX: usize = 8;
pub const DUREE_MS: u64 = 60_000;

pub struct Attente<B> {
    pub chemin: String,
    pub genre: String,
    pub de: String,
    pub bout: B,
    ouverte: bool,
    depuis_ms: u64,
}

pub struct Attentes<B>(Vec<Attente<B>>);

impl<B> Attentes<B> {
    pub const fn neuves() -> Self { Self(Vec::new()) }

    /// Rend l'attente quand il n'y a plus de place.
    pub fn ajoute(&mut self, chemin: String, genre: String, de: String, bout: B, maintenant_ms: u64) -> Result<(), B> {
        if self.0.len() >= MAX { return Err(bout); }
        self.0.push(Attente { chemin, genre, de, bout, ouverte: false, depuis_ms: maintenant_ms });
        Ok(())
    }

    /// L'application a mettre devant, une fois par partage.
    pub fn a_ouvrir(&mut self) -> Option<String> {
        self.0.iter_mut().find(|a| !a.ouverte).map(|a| { a.ouverte = true; a.chemin.clone() })
    }

    pub fn prend(&mut self, chemin: &str) -> Option<Attente<B>> {
        let i = self.0.iter().position(|a| a.ouverte && a.chemin == chemin)?;
        Some(self.0.remove(i))
    }

    fn retire(&mut self, part: impl Fn(&Attente<B>) -> bool) -> Vec<Attente<B>> {
        let (partent, restent) = core::mem::take(&mut self.0).into_iter().partition(part);
        self.0 = restent;
        partent
    }

    /// Cette application ne s'est pas ouverte, ou vient de s'arreter. Un partage
    /// qui ne l'a pas encore fait ouvrir la relancera.
    pub fn renonce(&mut self, chemin: &str) -> Vec<Attente<B>> { self.retire(|a| a.ouverte && a.chemin == chemin) }

    pub fn perimees(&mut self, maintenant_ms: u64) -> Vec<Attente<B>> {
        if self.0.is_empty() { return Vec::new(); }
        self.retire(|a| maintenant_ms.saturating_sub(a.depuis_ms) >= DUREE_MS)
    }
}
