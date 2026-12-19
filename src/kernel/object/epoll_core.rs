// NOTE : commentaires `//` et non `//!` -- ce fichier est inclus tel quel par
// le test hote `tools/fs/test_epoll.rs` (`#[path]`). Aucune dependance au noyau.
//
// BOUCHAUD_EPOLL_FRONT_V1 -- la liste d'interet d'une instance epoll.
//
// Le noyau ignorait EPOLLET et EPOLLONESHOT. La boucle de Bun (Claude Code)
// inscrit son `eventfd` de reveil en EPOLLET et ne le relit JAMAIS : sous
// Linux il n'est rendu qu'une fois par ecriture, ici il l'etait sans fin, et
// chaque boucle occupait un coeur des son premier reveil.
//
// L'objet surveille est designe par une identite `I` qui ne le garde pas en
// vie : un descripteur ferme puis reutilise n'est plus l'inscription d'avant.
use alloc::vec::Vec;

pub const EPOLLIN: u32 = 1;
pub const EPOLLOUT: u32 = 4;
pub const EPOLLRDHUP: u32 = 1 << 13;
pub const EPOLLONESHOT: u32 = 1 << 30;
pub const EPOLLET: u32 = 1 << 31;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Refus {
    /// `EEXIST`
    Existe,
    /// `ENOENT`
    Absent,
}

/// Activite d'un objet, par sens : change quand il DEVIENT lisible (ou
/// inscriptible) de nouveau, meme si personne ne l'a vu cesser de l'etre.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Empreinte {
    pub entree: u64,
    pub sortie: u64,
}

#[derive(Clone)]
pub struct Veille<I> {
    pub fd: i32,
    pub voulu: u32,
    pub donnee: u64,
    pub identite: I,
    /// Faux apres une livraison EPOLLONESHOT, jusqu'au prochain EPOLL_CTL_MOD.
    armee: bool,
    /// Etat au dernier examen ; `None` : jamais examinee (un front est du).
    vu: Option<(u32, Empreinte)>,
}

impl<I> Veille<I> {
    pub fn armee(&self) -> bool {
        self.armee
    }
}

pub struct Liste<I> {
    veilles: Vec<Veille<I>>,
    version: u64,
}

impl<I: Clone + PartialEq> Liste<I> {
    pub fn new() -> Self {
        Self { veilles: Vec::new(), version: 0 }
    }

    /// Change a chaque `epoll_ctl` : une attente sait si sa copie est perimee.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn copie(&self) -> Vec<Veille<I>> {
        self.veilles.clone()
    }

    fn neuve(fd: i32, voulu: u32, donnee: u64, identite: I) -> Veille<I> {
        Veille { fd, voulu, donnee, identite, armee: true, vu: None }
    }

    pub fn ajoute(&mut self, fd: i32, voulu: u32, donnee: u64, identite: I) -> Result<(), Refus> {
        if self.veilles.iter().any(|v| v.fd == fd && v.identite == identite) {
            return Err(Refus::Existe);
        }
        // Meme numero, autre objet : l'ancien descripteur a ete ferme.
        self.veilles.retain(|v| v.fd != fd);
        self.veilles.push(Self::neuve(fd, voulu, donnee, identite));
        self.version += 1;
        Ok(())
    }

    pub fn modifie(&mut self, fd: i32, voulu: u32, donnee: u64, identite: I) -> Result<(), Refus> {
        let v = self.veilles.iter_mut().find(|v| v.fd == fd && v.identite == identite).ok_or(Refus::Absent)?;
        *v = Self::neuve(fd, voulu, donnee, identite);
        self.version += 1;
        Ok(())
    }

    pub fn retire(&mut self, fd: i32, identite: &I) -> Result<(), Refus> {
        let avant = self.veilles.len();
        self.veilles.retain(|v| !(v.fd == fd && v.identite == *identite));
        if self.veilles.len() == avant {
            return Err(Refus::Absent);
        }
        self.version += 1;
        Ok(())
    }

    /// Juge un examen. `prets` : les bits prets parmi ceux demandes.
    /// `empreinte` : change a chaque activite de l'objet, et se lit AVANT
    /// `prets` (une activite entre les deux donne au pire un front de trop,
    /// jamais un front perdu). Rend les bits a livrer, 0 pour aucun.
    pub fn livre(&mut self, fd: i32, identite: &I, prets: u32, empreinte: Empreinte) -> u32 {
        let Some(v) = self.veilles.iter_mut().find(|v| v.fd == fd && v.identite == *identite) else { return 0 };
        if !v.armee {
            return 0;
        }
        let front = match v.vu {
            None => true,
            Some((bits, e)) => {
                prets & !bits != 0
                    || (prets & EPOLLIN != 0 && e.entree != empreinte.entree)
                    || (prets & EPOLLOUT != 0 && e.sortie != empreinte.sortie)
            }
        };
        v.vu = Some((prets, empreinte));
        if prets == 0 || (v.voulu & EPOLLET != 0 && !front) {
            return 0;
        }
        if v.voulu & EPOLLONESHOT != 0 {
            v.armee = false;
        }
        prets
    }
}
