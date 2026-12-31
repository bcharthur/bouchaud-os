// SPDX-License-Identifier: MIT OR Apache-2.0
//! Une application vue du bureau : le noyau tient ses canaux, son protocole et sa
//! memoire (`src/gui/client.rs`) ; ici, le dernier etat connu et ses pixels, en lecture.

use alloc::string::String;
use alloc::vec::Vec;

use crate::appel::{self, EtatClient, Fiche};
use crate::gui::jauge::Jauge;
use crate::gui::protocole::Rect;
use crate::memoire::Projection;

pub const ENV_CONNEXION: &str = "BO_CONNEXION=1";
pub const CHEMIN_NAVIGATEUR: &str = "/bo-navigateur";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Etat { Demarrage, Actif, Termine }

pub struct Surface {
    pub node: usize,
    pub largeur: usize,
    pub hauteur: usize,
    pub pas: usize,
    pub tampons: usize,
    pixels: Projection,
}

impl Surface {
    fn de(f: &Fiche) -> Option<Self> {
        let pixels = Projection::neuve(f.prise, f.pas.checked_mul(f.hauteur)?.checked_mul(f.tampons)?)?;
        Some(Surface { node: f.noeud, largeur: f.largeur, hauteur: f.hauteur, pas: f.pas, tampons: f.tampons, pixels })
    }
    pub fn octets(&self) -> usize { self.pas * self.hauteur }
    pub fn copie_ligne(&self, y: usize, x: usize, compte: usize, dst: &mut [u32]) { self.copie_ligne_de(0, y, x, compte, dst) }
    pub fn copie_ligne_de(&self, tampon: usize, y: usize, x: usize, compte: usize, dst: &mut [u32]) {
        self.copie(tampon, y, x, compte.min(dst.len()), dst.as_mut_ptr() as *mut u8)
    }
    pub fn copie_ligne_de_octets(&self, tampon: usize, y: usize, x: usize, compte: usize, dst: &mut [u8]) {
        self.copie(tampon, y, x, compte.min(dst.len() / 4), dst.as_mut_ptr())
    }
    fn copie(&self, tampon: usize, y: usize, x: usize, compte: usize, vers: *mut u8) {
        if tampon >= self.tampons || y >= self.hauteur || x >= self.largeur { return; }
        self.pixels.copie(tampon * self.octets() + y * self.pas + x * 4, vers, compte.min(self.largeur - x) * 4)
    }
}

pub struct Client {
    pub pid: u32,
    pub etat: Etat,
    pub titre: String,
    pub image: String,
    pub surface: Surface,
    pub taille_demandee: Option<(u32, u32)>,
    pub taille_accordee: Option<(u32, u32)>,
    pub plein_ecran_demande: Option<bool>,
    pub avis: Vec<String>,
    pub ilots: Option<Vec<u8>>,
    pub degat_gpu: Rect,
    pub fermeture_demandee: bool,
    pub trames: u64,
    pub evenements_perdus: u64,
    pub jauge: Jauge,
    degat: Rect,
    sorti: bool,
    face: usize,
    drapeaux: (bool, bool, bool),
    composable: (usize, usize),
    /// Le banc de dechirure mesure-t-il, et ce qu'a lu la composition en cours.
    mesure: bool,
    dechirure: core::cell::Cell<(bool, u32, bool)>,
    // Ce que le noyau sait deja : inutile de le lui redire a chaque tour.
    accorde: Option<(usize, usize, bool)>,
    foyer: Option<bool>,
    ide: Option<[u32; 3]>,
}

impl Client {
    pub fn lance(chemin: &str, titre: &str, cwd: usize, zone: (usize, usize), place: (usize, usize)) -> Result<Client, String> {
        Client::lance_avec(chemin, titre, cwd, zone, place, &[])
    }

    pub fn lance_avec(chemin: &str, titre: &str, _cwd: usize, zone: (usize, usize), place: (usize, usize), env: &[String]) -> Result<Client, String> {
        Client::de(appel::client_lance(chemin.into(), titre.into(), zone, place, env.to_vec())?, chemin, titre)
    }

    /// Une application lancee par un bureau precedent est toujours la : la reprendre.
    pub fn de(f: Fiche, image: &str, titre: &str) -> Result<Client, String> {
        let pid = f.pid;
        let Some(surface) = Surface::de(&f) else {
            appel::client_termine(pid);
            appel::client_oublie(pid);
            return Err("surface illisible".into());
        };
        let mut c = Client { pid, etat: Etat::Demarrage, titre: titre.into(), image: image.into(), surface, taille_demandee: None,
            taille_accordee: None, plein_ecran_demande: None, avis: Vec::new(), ilots: None, degat_gpu: Rect::default(),
            fermeture_demandee: false, trames: 0, evenements_perdus: 0, jauge: Jauge::neuve(crate::kernel::timer::monotonic_ms()),
            degat: Rect::default(), sorti: false, face: 0, drapeaux: (false, false, false), composable: (0, 0), mesure: f.mesure, dechirure: Default::default(), accorde: None, foyer: None, ide: None };
        if let Some(e) = appel::client_etat(pid) { c.recoit(e); }
        c.abime_tout();
        Ok(c)
    }

    fn recoit(&mut self, e: EtatClient) {
        self.etat = match e.etat { 0 => Etat::Demarrage, 1 => Etat::Actif, _ => Etat::Termine };
        self.sorti = e.sorti;
        if let Some(t) = e.titre { self.titre = t; }
        if e.taille_demandee.is_some() { self.taille_demandee = e.taille_demandee; }
        if e.plein_ecran_demande.is_some() { self.plein_ecran_demande = e.plein_ecran_demande; }
        self.avis.extend(e.avis);
        if e.ilots.is_some() { self.ilots = e.ilots; }
        self.degat = self.degat.union(&e.degat);
        self.degat_gpu = self.degat_gpu.union(&e.degat_gpu);
        self.fermeture_demandee |= e.fermeture_demandee;
        self.trames = e.trames;
        self.evenements_perdus = e.evenements_perdus;
        self.face = e.face;
        self.drapeaux = e.drapeaux;
        self.composable = e.composable;
        self.jauge = Jauge::de_releve(e.jauge);
    }

    pub fn pompe(&mut self) -> bool {
        // Le bilan est tenu par le noyau : deux points suffisent a lui dire si la face lue etait mixte.
        let (vu, reference, mixte) = self.dechirure.take();
        if vu { appel::client_lu(self.pid, alloc::vec![reference, if mixte { !reference } else { reference }]); }
        let Some((change, e)) = appel::client_pompe(self.pid) else {
            self.sorti = true;
            self.etat = Etat::Termine;
            return false;
        };
        self.recoit(e);
        change
    }

    pub fn recoit_partages(&mut self) { appel::client_attentes(self.pid) }
    /// Fait avec `recoit_partages`, en un seul appel.
    pub fn recoit_gestes(&mut self) {}
    pub fn envoie_etat_bureau(&mut self, texte: &str) -> bool { appel::client_bureau(self.pid, texte.into()) }
    pub fn etat_rustrover(&mut self, etat: [u32; 3]) {
        if self.ide.replace(etat) != Some(etat) { appel::client_ide(self.pid, etat) }
    }
    pub fn envoie_configuration(&mut self, foyer: bool) { appel::client_configure(self.pid, foyer) }
    pub fn envoie_pointeur(&mut self, x: i32, y: i32, boutons: u32) { appel::client_pointeur(self.pid, x, y, boutons) }
    pub fn envoie_molette(&mut self, delta: i32, x: i32, y: i32) -> bool { appel::client_molette(self.pid, delta, x, y) }
    pub fn envoie_touche(&mut self, code: u32, unicode: u32, modificateurs: u32, appui: bool) {
        appel::client_touche(self.pid, code, unicode, modificateurs, appui)
    }
    pub fn demande_fermeture(&mut self) { appel::client_ferme(self.pid) }
    pub fn tampons_rendus(&self) -> bool { self.drapeaux.0 }
    pub fn protocole_actif(&self) -> bool { self.drapeaux.1 }
    pub fn recompose_a_l_aveugle(&self) -> bool { self.drapeaux.2 }
    pub fn face(&self) -> usize { self.face }
    pub fn couche<'a>(&'a self, sale: crate::drivers::composition_gpu::R, origine: (i32, i32),
        visibles: &'a [crate::drivers::composition_gpu::R]) -> crate::drivers::virtio_gpu::CoucheGpu<'a> {
        crate::drivers::virtio_gpu::CoucheGpu { pid: self.pid, face: self.face as u32, sale, origine, visibles }
    }
    pub fn note_lecture(&self, pixels: &[u32]) {
        if self.mesure { self.dechirure.set(crate::gui::surface_tampons::releve(self.dechirure.get(), pixels)); }
    }

    pub fn tic_jauge(&mut self, maintenant_ms: u64) -> bool {
        let avant = self.jauge.visible();
        self.jauge.tic(maintenant_ms);
        self.jauge.en_cours() || self.jauge.visible() != avant
    }

    pub fn verifie_silence(&mut self) -> bool {
        if self.drapeaux.1 || self.drapeaux.2 || self.etat == Etat::Termine { return false; }
        let muet = appel::client_silence(self.pid);
        if muet {
            if let Some(e) = appel::client_etat(self.pid) { self.recoit(e); }
            self.abime_tout();
        }
        muet
    }

    pub fn etat_journal(&self, _periode_ms: u64) -> String {
        alloc::format!("pid={} {:?} {} trames ({} evenements perdus)", self.pid, self.etat, self.trames, self.evenements_perdus)
    }
    pub fn remet_compteurs(&mut self) {}
    pub fn prend_degat(&mut self) -> Rect { core::mem::take(&mut self.degat) }
    pub fn abime_tout(&mut self) { self.degat = self.surface_entiere(); }
    pub fn surface_entiere(&self) -> Rect {
        let (l, h) = self.accorde.map_or((self.surface.largeur, self.surface.hauteur), |(l, h, _)| (l, h));
        Rect::neuf(0, 0, l as u32, h as u32)
    }
    pub fn composable(&self) -> (usize, usize) { self.composable }

    pub fn redimensionne(&mut self, l: usize, h: usize, foyer: bool) -> bool {
        if self.accorde.is_some_and(|(al, ah, _)| (al, ah) == (l, h)) { return false; }
        self.accorde = Some((l, h, foyer));
        let change = appel::client_retaille(self.pid, l, h, foyer);
        if change { if let Some(e) = appel::client_etat(self.pid) { self.recoit(e); } }
        change
    }

    pub fn synchronise_presse_papiers(&mut self, foyer: bool) {
        // Sans le foyer, rien ne change d'un tour a l'autre.
        if foyer || self.foyer != Some(false) { appel::client_presse_papiers(self.pid, foyer); }
        self.foyer = Some(foyer);
    }

    pub fn ouvre_onglet(&mut self, url: &str) -> bool { appel::client_onglet(self.pid, url.into()) }
    pub fn trames_livrees(&self) -> u64 { self.trames }
    pub fn sorti(&self) -> bool { self.sorti }
    pub fn vivant(&mut self) -> bool { !self.sorti }
    pub fn explique_sa_fin(&mut self, titre: &str) { appel::client_adieu(self.pid, titre.into()) }
    pub fn termine(&mut self) {
        appel::client_termine(self.pid);
        self.etat = Etat::Termine;
        self.sorti = true;
    }
}

impl Drop for Client {
    fn drop(&mut self) { appel::client_oublie(self.pid) }
}
