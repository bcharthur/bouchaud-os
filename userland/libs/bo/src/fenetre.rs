//! Une fenetre du bureau, du cote de l'application.
//!
//! Le bureau confie deux descripteurs : le canal du protocole (`BO_GUI_FD`) et
//! la surface partagee (`BO_SURFACE_FD`). [`Window::presente`] dessine dans un
//! tampon prive puis ne recopie que les lignes qui ont change : le bureau ne
//! recompose que ce qui bouge.

use crate::canal::Channel;
use crate::capacite::Capability;
use crate::dessin::Toile;
use crate::groupe::{Courrier, Group};
use crate::police::Polices;
use crate::protocole::{Configure, Entete, Genre, Molette, Pointeur, Rect, Touche, Trame, CHARGE_MAX,
    FENETRE_PRINCIPALE, TAILLE_ENTETE};
use crate::theme::{self, Palette};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::sync::Arc;
use std::time::Duration;

/// Ce qui arrive a une fenetre. La liste s'allonge d'une version a l'autre : une
/// application ignore ce qu'elle ne connait pas (`_ => {}`), et reste compilable.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// Une touche s'enfonce : code de [`crate::touche`], point de code.
    Touche { code: u32, unicode: u32, modificateurs: u32 },
    Appui { x: i32, y: i32 },
    AppuiDroit { x: i32, y: i32 },
    Survol { x: i32, y: i32 },
    /// `delta` positif : vers le haut.
    Molette { delta: i32, x: i32, y: i32 },
    PressePapiers(Vec<u8>),
    /// L'etat du bureau, pour le programme qui en dessine la barre.
    Bureau(Vec<u8>),
    /// La zone utile a change ; [`Window::taille`] donne la nouvelle.
    Taille,
    /// La fenetre se ferme : l'application se termine.
    Fermeture,
    /// Une autre application, `de`, envoie un contenu de ce genre : la personne
    /// l'a voulu. Le canal va dans les deux sens (BOUCHAUD_PARTAGE_V1).
    Recu { genre: String, de: String, canal: Arc<Channel> },
    /// Le descripteur de rang `n` passe a [`Window::attend`] a du nouveau.
    Autre(usize),
    /// Rien pendant le delai demande.
    Delai,
}

#[repr(C)]
pub(crate) struct PollFd {
    pub(crate) fd: i32,
    pub(crate) events: i16,
    pub(crate) revents: i16,
}
const POLLIN: i16 = 1;
const POLLOUT: i16 = 4;
extern "C" {
    fn poll(fds: *mut PollFd, n: u64, ms: i32) -> i32;
    fn mmap(ou: *mut u8, taille: usize, prot: i32, drapeaux: i32, fd: i32, decalage: i64) -> *mut u8;
    fn munmap(ou: *mut u8, taille: usize) -> i32;
}

/// La memoire partagee avec le bureau. `pas` en pixels.
struct Surface {
    ou: *mut u32,
    octets: usize,
    pas: usize,
    l: usize,
    h: usize,
}

impl Surface {
    fn projette(fd: RawFd, l: usize, h: usize, pas: usize) -> io::Result<Surface> {
        let octets = pas.checked_mul(h).filter(|_| l > 0 && h > 0 && pas % 4 == 0 && pas / 4 >= l)
            .ok_or(io::Error::new(ErrorKind::InvalidInput, "surface incoherente"))?;
        // SAFETY : projection neuve ; `Surface` en est l'unique proprietaire.
        let ou = unsafe { mmap(std::ptr::null_mut(), octets, 1 | 2, 1, fd, 0) };
        if ou as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Surface { ou: ou.cast(), octets, pas: pas / 4, l, h })
    }

    /// Recopie les lignes differentes de `px` (`l` de large) ; rend
    /// `[debut, fin[`, ou rien si tout est deja la.
    fn recopie(&mut self, px: &[u32], l: usize) -> Option<(usize, usize)> {
        assert!(l <= self.l);
        let mut touche: Option<(usize, usize)> = None;
        for (y, ligne) in px.chunks_exact(l).take(self.h).enumerate() {
            // SAFETY : `y < self.h` et `l <= self.l <= self.pas` : la ligne est
            // dans la projection. Le bureau ne fait que lire cette memoire.
            let cible = unsafe { std::slice::from_raw_parts_mut(self.ou.add(y * self.pas), l) };
            if cible != ligne {
                cible.copy_from_slice(ligne);
                touche = Some((touche.map_or(y, |t| t.0), y + 1));
            }
        }
        touche
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY : la projection faite par `projette`, rendue une seule fois.
        unsafe { munmap(self.ou.cast(), self.octets); }
    }
}

/// Ce que rend [`Window::attend_groupe`].
pub enum Quoi<M> { Fenetre(Event), Groupe(Courrier<M>) }

pub struct Window {
    canal: File,
    surface: Surface,
    polices: Polices,
    serie: u32,
    l: usize,
    h: usize,
    tampon: Vec<u32>,
    recu: Vec<u8>,
    file: VecDeque<Event>,
    boutons: u32,
}

fn env(nom: &str) -> io::Result<usize> {
    std::env::var(nom).ok().and_then(|v| v.parse().ok())
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, format!("{nom} absent : a lancer depuis le bureau")))
}

/// Attend qu'un descripteur soit pret. Faux si le delai passe.
pub(crate) fn pret(fds: &mut [PollFd], delai: Option<Duration>) -> io::Result<bool> {
    let ms = delai.map_or(-1, |d| d.as_millis().min(i32::MAX as u128) as i32);
    loop {
        // SAFETY : `fds` est une tranche valide pendant tout l'appel.
        let n = unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, ms) };
        if n >= 0 {
            return Ok(n > 0);
        }
        let e = io::Error::last_os_error();
        if e.kind() != ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

impl Window {
    /// Ouvre la fenetre que le bureau a preparee pour ce programme.
    pub fn open(titre: &str) -> io::Result<Window> {
        let (l, h) = (env("BO_SURFACE_WIDTH")?, env("BO_SURFACE_HEIGHT")?);
        let surface = Surface::projette(env("BO_SURFACE_FD")? as RawFd, l, h, env("BO_SURFACE_STRIDE")?)?;
        // SAFETY : le bureau a ouvert ce descripteur pour ce programme, et rien
        // d'autre ici ne le possede.
        let canal = unsafe { File::from_raw_fd(env("BO_GUI_FD")? as RawFd) };
        let mut w = Window { canal, surface, polices: Polices::charge(), serie: 1, l: 0, h: 0, tampon: Vec::new(),
            recu: Vec::new(), file: VecDeque::new(), boutons: 0 };
        let mut salut = [0u8; 8];
        salut[..4].copy_from_slice(&1u32.to_le_bytes());
        salut[4..].copy_from_slice(&std::process::id().to_le_bytes());
        w.demande(Genre::Hello, &salut)?;
        w.titre(titre)?;
        // La taille arrive juste apres ; sans elle, toute la surface.
        while w.l == 0 && pret(&mut [PollFd { fd: w.canal.as_raw_fd(), events: POLLIN, revents: 0 }],
            Some(Duration::from_secs(1)))? {
            w.lit()?;
        }
        if w.l == 0 {
            (w.l, w.h) = (w.surface.l, w.surface.h);
        }
        crate::journal(&format!("APP_GUI_PRETE titre={titre} pid={} police={}", std::process::id(),
            (w.polices.largeur("a", crate::Corps::C13, false) > 0) as u8));
        Ok(w)
    }

    /// La zone utile, en pixels.
    pub fn taille(&self) -> (i32, i32) { (self.l as i32, self.h as i32) }
    pub fn polices(&self) -> &Polices { &self.polices }
    pub fn titre(&mut self, titre: &str) -> io::Result<()> { self.demande(Genre::SetTitle, titre.as_bytes()) }
    /// Remplace le presse-papiers du bureau.
    pub fn copie(&mut self, texte: &str) -> io::Result<()> { self.demande(Genre::PressePapiersEcrit, texte.as_bytes()) }

    /// Previent la personne quand la fenetre n'est plus devant : une bulle, au
    /// nom de l'application, qui la ramene d'un clic. Le systeme se tait si la
    /// fenetre est devant, et au-dela de trois avis en trente secondes.
    ///
    /// Avant l'API 1.12 le bureau ne connait pas ce message et fermerait son
    /// canal : l'appel ne fait alors rien. Une application qui n'a pas de sens
    /// sans avis le declare, `api: "1.12"`, et ne s'ouvre pas sur ces systemes.
    pub fn previens(&mut self, phrase: &str) -> io::Result<()> {
        if crate::version() < (1, 12) { return Ok(()); }
        self.demande(Genre::Previent, phrase.as_bytes())
    }

    /// Envoie un message au bureau. Une charge trop longue est refusee, jamais
    /// tronquee.
    pub fn demande(&mut self, genre: Genre, charge: &[u8]) -> io::Result<()> {
        if charge.len() > CHARGE_MAX as usize {
            return Err(io::Error::new(ErrorKind::InvalidInput, "message trop long"));
        }
        let mut m = Vec::with_capacity(TAILLE_ENTETE + charge.len());
        m.extend(Entete::neuf(genre, charge.len() as u32, self.serie).encode());
        m.extend(charge);
        self.serie = self.serie.wrapping_add(1);
        let mut reste = &m[..];
        while !reste.is_empty() {
            match self.canal.write(reste) {
                Ok(0) => return Err(ErrorKind::BrokenPipe.into()),
                Ok(n) => reste = &reste[n..],
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    let f = PollFd { fd: self.canal.as_raw_fd(), events: POLLOUT, revents: 0 };
                    if !pret(&mut [f], Some(Duration::from_secs(1)))? {
                        return Err(ErrorKind::TimedOut.into());
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Le prochain evenement. `autres` : des descripteurs a surveiller aussi.
    pub fn attend(&mut self, autres: &[RawFd], delai: Option<Duration>) -> Event {
        loop {
            if let Some(e) = self.file.pop_front() {
                return e;
            }
            let mut fds: Vec<PollFd> = std::iter::once(self.canal.as_raw_fd()).chain(autres.iter().copied())
                .map(|fd| PollFd { fd, events: POLLIN, revents: 0 }).collect();
            match pret(&mut fds, delai) {
                Ok(true) => {}
                Ok(false) => return Event::Delai,
                Err(_) => return Event::Fermeture,
            }
            // Le bureau d'abord : ce que fait la personne passe avant le reste.
            if fds[0].revents != 0 && self.lit().is_err() {
                return Event::Fermeture;
            }
            if self.file.is_empty() {
                if let Some(n) = fds[1..].iter().position(|f| f.revents != 0) {
                    return Event::Autre(n);
                }
            }
        }
    }

    /// Le prochain evenement OU le prochain message d'un travail du groupe
    /// (BOUCHAUD_GROUPE_V1) : une seule attente pour tout. La personne d'abord.
    pub fn attend_groupe<M: Send + 'static>(&mut self, groupe: &mut Group<M>, delai: Option<Duration>) -> Quoi<M> {
        match self.attend(&[], Some(Duration::ZERO)) {
            Event::Delai => {}
            e => return Quoi::Fenetre(e),
        }
        loop {
            if let Some(m) = groupe.prends() { return Quoi::Groupe(m); }
            match self.attend(&[groupe.fd()], delai) {
                Event::Autre(_) => {}
                e => return Quoi::Fenetre(e),
            }
        }
    }

    /// Reste-t-il des evenements deja recus ? Dessiner peut attendre la fin.
    pub fn en_attente(&self) -> bool { !self.file.is_empty() }

    fn lit(&mut self) -> io::Result<()> {
        let mut o = [0u8; 8192];
        match self.canal.read(&mut o) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => self.recu.extend_from_slice(&o[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => return Ok(()),
            Err(e) => return Err(e),
        }
        let recu = std::mem::take(&mut self.recu);
        let mut debut = 0;
        while let Some(e) = Entete::decode(&recu[debut..]) {
            if !e.valide() || e.taille_charge > CHARGE_MAX {
                return Err(ErrorKind::InvalidData.into());
            }
            let charge = debut + TAILLE_ENTETE;
            let fin = charge + e.taille_charge as usize;
            if fin > recu.len() {
                break;
            }
            self.recoit(Genre::depuis_u16(e.genre), &recu[charge..fin]);
            debut = fin;
        }
        self.recu = recu[debut..].to_vec();
        Ok(())
    }

    fn recoit(&mut self, genre: Option<Genre>, charge: &[u8]) {
        match genre {
            Some(Genre::Configure) => if let Some(c) = Configure::decode(charge) {
                let (l, h) = ((c.largeur as usize).min(self.surface.l), (c.hauteur as usize).min(self.surface.h));
                if l > 0 && h > 0 && (l, h) != (self.l, self.h) {
                    (self.l, self.h) = (l, h);
                    self.file.push_back(Event::Taille);
                }
            },
            Some(Genre::Key) => if let Some(t) = Touche::decode(charge).filter(|t| t.appui != 0) {
                self.file.push_back(Event::Touche { code: t.code, unicode: t.unicode, modificateurs: t.modificateurs });
            },
            Some(Genre::Pointer) => if let Some(p) = Pointeur::decode(charge) {
                let (x, y) = (p.x, p.y);
                let neufs = p.boutons & !self.boutons;
                self.boutons = p.boutons;
                // Seule la derniere position compte, tant qu'aucun appui ne suit.
                if matches!(self.file.back(), Some(Event::Survol { .. })) {
                    self.file.pop_back();
                }
                self.file.push_back(Event::Survol { x, y });
                if neufs & 1 != 0 { self.file.push_back(Event::Appui { x, y }); }
                if neufs & 2 != 0 { self.file.push_back(Event::AppuiDroit { x, y }); }
            },
            Some(Genre::Wheel) => if let Some(m) = Molette::decode(charge) {
                self.file.push_back(Event::Molette { delta: m.delta, x: m.x, y: m.y });
            },
            Some(Genre::PressePapiers) => self.file.push_back(Event::PressePapiers(charge.to_vec())),
            Some(Genre::EtatBureau) => self.file.push_back(Event::Bureau(charge.to_vec())),
            Some(Genre::Partage) if charge.len() > 8 => {
                let (poignee, reste) = charge.split_at(8);
                // Prise d'abord : refusee, elle se ferme et l'autre l'apprend.
                let poignee = Capability::depuis(u64::from_le_bytes(poignee.try_into().unwrap_or_default()));
                let reste = String::from_utf8_lossy(reste);
                let (genre, de) = reste.split_once('\0').unwrap_or((&reste, ""));
                if let Ok(canal) = Channel::recu(poignee) {
                    self.file.push_back(Event::Recu { genre: genre.into(), de: de.into(), canal: Arc::new(canal) });
                }
            },
            Some(Genre::CloseRequest) => self.file.push_back(Event::Fermeture),
            // Un message plus recent que cette application : ignore.
            _ => {}
        }
    }

    /// Dessine la fenetre et annonce au bureau les lignes qui ont change.
    pub fn presente(&mut self, dessine: impl FnOnce(&mut Toile)) -> io::Result<()> {
        self.tampon.resize(self.l * self.h, 0);
        dessine(&mut Toile { px: &mut self.tampon, l: self.l as i32, h: self.h as i32, polices: &self.polices,
            palette: palette() });
        let Some((debut, fin)) = self.surface.recopie(&self.tampon, self.l) else { return Ok(()) };
        let degat = Rect::neuf(0, debut as i32, self.l as u32, (fin - debut) as u32);
        self.demande(Genre::FrameReady, &Trame { fenetre: FENETRE_PRINCIPALE, tampon: 0, degat }.encode())
    }
}

/// L'apparence du bureau et ses couleurs, accent choisi compris.
fn palette() -> Palette { std::fs::read_to_string("/proc/bouchaud/apparence").map_or(theme::SOMBRE, |t| lit_palette(&t)) }

/// Ce que publie `reglages::publie` : l'apparence, puis une couleur par ligne.
/// Ce qui manque ou ne se lit pas garde sa valeur d'origine.
fn lit_palette(texte: &str) -> Palette {
    let mut lignes = texte.lines();
    let mut p = if lignes.next().is_some_and(|l| l.starts_with('c')) { theme::CLAIRE } else { theme::SOMBRE };
    // `carte`, puis `succes`, `alerte`, `violet` et `cyan` n'ont pas de place ici.
    let (mut a, mut b, mut c, mut d, mut e) = (0, 0, 0, 0, 0);
    for ou in [&mut p.encre, &mut p.encre_douce, &mut p.encre_tenue, &mut p.contenu, &mut p.lateral, &mut p.champ, &mut a, &mut p.survol,
        &mut p.accent, &mut p.danger, &mut b, &mut c, &mut d, &mut e, &mut p.sur_accent] {
        if let Some(v) = lignes.next().filter(|l| l.len() == 6 && !l.starts_with('+')).and_then(|l| u32::from_str_radix(l, 16).ok()) { *ou = v; }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_couleurs_du_bureau_sont_celles_de_l_application() {
        // L'ordre des lignes est celui du noyau.
        let noyau = include_str!("../../../../src/gui/atelier/reglages.rs");
        assert!(noyau.contains("for c in [p.encre, p.encre_douce, p.encre_tenue, p.contenu, p.lateral, p.champ, carte, p.survol, p.accent,\n        p.danger, succes, alerte, violet, cyan, p.sur_accent] {"));
        let texte: String = (1..=15).map(|i| format!("{i:06x}\n")).collect();
        let p = lit_palette(&format!("sombre\n{texte}"));
        assert_eq!((p.encre, p.champ, p.survol, p.accent, p.danger, p.sur_accent), (1, 6, 8, 9, 10, 15));
        assert_eq!(p.separateur, theme::SOMBRE.separateur);
        // Un bureau plus ancien ou un fichier abime : les couleurs d'origine.
        assert_eq!(lit_palette("claire").accent, theme::CLAIRE.accent);
        assert_eq!(lit_palette("").accent, theme::SOMBRE.accent);
        assert_eq!(lit_palette("claire\nzzzzzz\n12\n+12345\n").encre_tenue, theme::CLAIRE.encre_tenue);
    }
}
