//! BOUCHAUD_PROTECTION_V1 : choisir, changer ou retirer le mot de passe de cet
//! ordinateur, et chiffrer ses fichiers.
//!
//! Les Reglages ouvrent cet ecran et n'en apprennent rien : le bureau du NOYAU le
//! tient, comme l'ecran de session. Aucune application ne voit passer le mot de
//! passe ni la cle de secours.

use super::*;
use crate::fs::atelier;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Demande { MotDePasse, Chiffrer, Retirer, Deplacer }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Etape { Actuel, Nouveau, Encore, Secours, Fin }

/// Le compte de la personne : c'est lui que le volume chiffre suit.
const COMPTE: &str = "root";

struct Vue { demande: Demande, etape: Etape, saisie: String, mot: String, secours: String, message: Option<String>, occupe: bool, depuis: u64 }

impl Drop for Vue {
    fn drop(&mut self) { for s in [&mut self.saisie, &mut self.mot, &mut self.secours] { efface(s); } }
}

pub fn a_un_mot_de_passe() -> bool { users::facteurs_disponibles(COMPTE) & Facteur::MotDePasse.bit() != 0 }

impl Vue {
    fn textes(&self) -> (&'static str, &'static str, &'static str) {
        match (self.etape, self.demande) {
            (Etape::Actuel, _) => ("Votre mot de passe", "Celui que vous utilisez aujourd'hui", "Continuer"),
            (Etape::Nouveau, _) => ("Choisissez un mot de passe", "Huit caractères au moins ; une phrase est plus sûre", "Continuer"),
            (Etape::Encore, _) => ("Encore une fois", "Pour être sûr de sa frappe", "Continuer"),
            (Etape::Secours, _) => ("Votre clé de secours", "Recopiez-la sur papier, maintenant", "Je l'ai recopiée"),
            (Etape::Fin, Demande::MotDePasse) => ("C'est fait", "Il sera demandé à chaque démarrage", "Fermer"),
            (Etape::Fin, Demande::Retirer | Demande::Deplacer) => ("C'est fait", "Cet ordinateur s'ouvre sans mot de passe", "Fermer"),
            (Etape::Fin, Demande::Chiffrer) => ("Le chiffrement avance", "Vous pouvez travailler, et même éteindre", "Fermer"),
        }
    }

    fn saisit(&self) -> bool { matches!(self.etape, Etape::Actuel | Etape::Nouveau | Etape::Encore) }

    fn refuse(&mut self, m: &str) { self.message = Some(m.into()); efface(&mut self.saisie); }

    /// Vrai : on a fini, l'ecran se ferme.
    fn valide(&mut self) -> bool {
        self.message = None;
        match self.etape {
            Etape::Actuel => {
                let maintenant = crate::kernel::timer::monotonic_ms();
                if let Err(reste) = essais_de(0).peut_essayer(maintenant) {
                    self.refuse(&alloc::format!("Réessayez dans {} s", reste.div_ceil(1000)));
                } else if !users::verifie_facteur(COMPTE, Facteur::MotDePasse, &self.saisie) {
                    essais_de(0).echec(maintenant);
                    self.refuse("Ce n'est pas le bon mot de passe");
                } else {
                    essais_de(0).succes();
                    match self.demande {
                        Demande::MotDePasse => { efface(&mut self.saisie); self.etape = Etape::Nouveau; }
                        Demande::Chiffrer => { self.mot = core::mem::take(&mut self.saisie); self.chiffre(); }
                        Demande::Deplacer => return true,
                        Demande::Retirer => match users::retire_tous_facteurs(COMPTE).and_then(|()| users::identifiants::persiste()) {
                            Ok(()) => {
                                crate::kernel::historique::note("L'ordinateur s'ouvre sans mot de passe", "Vous, dans les Réglages", "", "");
                                efface(&mut self.saisie);
                                self.etape = Etape::Fin;
                            }
                            Err(e) => self.refuse(e),
                        },
                    }
                }
            }
            Etape::Nouveau => match verrou::mot_de_passe_valide(&self.saisie) {
                Ok(()) => { self.mot = core::mem::take(&mut self.saisie); self.etape = Etape::Encore; }
                Err(e) => self.refuse(e),
            },
            Etape::Encore if self.saisie != self.mot => {
                efface(&mut self.mot);
                self.refuse("Les deux saisies diffèrent : recommencez");
                self.etape = Etape::Nouveau;
            }
            Etape::Encore => {
                efface(&mut self.saisie);
                match users::pose_facteur(COMPTE, Facteur::MotDePasse, &self.mot).and_then(|()| users::identifiants::persiste()) {
                    Ok(()) => {
                        crate::serial_println!("BOUCHAUD_PROTECTION mot_de_passe=pose");
                        crate::kernel::historique::note("Un mot de passe protège l'ouverture", "Vous, dans les Réglages", "", "");
                        if self.demande == Demande::Chiffrer { self.chiffre() } else { self.etape = Etape::Fin; }
                    }
                    Err(e) => { self.refuse(e); self.etape = Etape::Nouveau; }
                }
            }
            Etape::Secours => { efface(&mut self.secours); self.etape = Etape::Fin; }
            Etape::Fin => return true,
        }
        false
    }

    fn chiffre(&mut self) {
        match atelier::chiffre(&self.mot) {
            Ok(s) => {
                crate::kernel::historique::note("Le chiffrement de vos fichiers a commencé", "Vous, dans les Réglages", "", "");
                self.secours = s;
                self.etape = Etape::Secours;
            }
            Err(e) => {
                crate::serial_println!("BOUCHAUD_PROTECTION chiffrement=refuse raison={}", e);
                self.refuse("Le disque n'a pas pu être chiffré ; rien n'a changé");
                self.etape = Etape::Actuel;
            }
        }
        efface(&mut self.mot);
    }
}

fn boutons() -> [Rect; 2] {
    let (px, py) = plaque();
    let y = (py + PLAQUE_H - 90) as i32;
    [rect(px as i32 + 40, y, 170, 42), rect((px + PLAQUE_L) as i32 - 210, y, 170, 42)]
}

fn dessine(v: &Vue, curseur: (usize, usize)) {
    fb::reset_clip();
    fond::dessine();
    voile(VERRE, 120);
    let (px, py) = plaque();
    let r = rect(px as i32, py as i32, PLAQUE_L as i32, PLAQUE_H as i32);
    matiere::ombre_douce(r, 28, 36, 90);
    matiere::plaque_verre(r, 28, 235);
    let cx = px + PLAQUE_L / 2;
    let (titre, detail, suite) = v.textes();
    centre_texte(cx, py + 84, titre, TEXTE, 24.0, true);
    centre_texte(cx, py + 124, detail, DISCRET, 14.0, false);
    if v.saisit() {
        let champ = rect(cx as i32 - 160, py as i32 + 190, 320, 46);
        matiere::pave(champ, 14, 0xffffff, 40);
        matiere::filet(champ, 14, 0xffffff, 90);
        let n = v.saisie.chars().count().min(17);
        for i in 0..n { disque(cx as i32 - (n as i32 * 18) / 2 + 9 + i as i32 * 18, py as i32 + 213, 5, TEXTE, 255); }
        if v.demande == Demande::Chiffrer && !v.occupe && v.message.is_none() {
            for (i, l) in ["Sans ce mot de passe, ou la clé de secours", "qui va s'afficher, personne ne pourra plus", "lire vos fichiers. Pas même vous."].iter().enumerate() {
                centre_texte(cx, py + 330 + i * 22, l, DISCRET, 13.5, false);
            }
        }
    }
    if v.etape == Etape::Secours {
        for (i, g) in v.secours.split('-').enumerate() { centre_texte(cx, py + 180 + i * 38, g, TEXTE, 27.0, true); }
        for (i, l) in ["Elle seule ouvrira vos fichiers si vous oubliez", "le mot de passe. Elle ne sera plus montrée,", "et l'ordinateur ne la garde nulle part."].iter().enumerate() {
            centre_texte(cx, py + 400 + i * 22, l, DISCRET, 13.5, false);
        }
    }
    if let Some(m) = &v.message { centre_texte(cx, py + 256, m, ALERTE, 14.0, true); }
    else if v.occupe { centre_texte(cx, py + 256, "Un instant…", DISCRET, 14.0, false); }
    let [annule, continue_] = boutons();
    let mut bouton = |r: Rect, t: &str, couleur: u32, opacite: u8| {
        matiere::pave(r, 21, couleur, opacite);
        centre_texte((r.x + r.width as i32 / 2) as usize, (r.y + 12) as usize, t, TEXTE, 15.0, true);
    };
    if v.saisit() { bouton(annule, "Annuler", 0xffffff, 40); }
    bouton(continue_, suite, ACCENT, 235);
    crate::gui::widgets::draw_cursor(curseur.0, curseur.1);
    fb::present();
}

/// Modal, comme l'ecran de session. Echap ou « Annuler » ne change rien.
pub fn montre(demande: Demande) {
    // Celle-ci n'a rien a demander : le travail se fait a cote (BOUCHAUD_DEMENAGEMENT_V1).
    if demande == Demande::Deplacer { crate::fs::demenagement::lance(); return; }
    let pose = a_un_mot_de_passe();
    if fb::width() == 0 || demande == Demande::Retirer && !pose || demande == Demande::Chiffrer && !atelier::chiffrable() { return; }
    let maintenant = crate::kernel::timer::monotonic_ms();
    let mut v = Vue { demande, etape: if pose { Etape::Actuel } else { Etape::Nouveau }, saisie: String::new(), mot: String::new(),
        secours: String::new(), message: None, occupe: false, depuis: maintenant };
    crate::serial_println!("BOUCHAUD_PROTECTION ecran={:?}", demande);
    // Jamais deplacee pendant la frappe : la place de `saisie` ne se recopie pas.
    v.saisie.reserve_exact(256);
    let (mut avant, mut vue, mut sale) = (true, (usize::MAX, usize::MAX), true);
    loop {
        let mut valide = false;
        while let Some(ev) = keyboard::try_key_event() {
            if !ev.appui { continue; }
            sale = true;
            match ev.logique {
                Key::Other if ev.scancode == 0x01 && !ev.etendue && v.saisit() => return,
                Key::Enter => valide = true,
                Key::Backspace if v.saisit() => { v.saisie.pop(); }
                Key::Char(c) if v.saisit() && c >= 32 && c != 127 && v.saisie.chars().count() < 64 => { v.message = None; v.saisie.push(c as char); }
                _ => {}
            }
        }
        let (x, y) = mouse::pos();
        let gauche = mouse::left_down();
        if gauche && !avant {
            let [annule, suite] = boutons();
            let sur = |r: Rect| dans(x as i32, y as i32, (r.x, r.y, r.width as i32, r.height as i32));
            if v.saisit() && sur(annule) { return; }
            valide |= sur(suite);
        }
        avant = gauche;
        // La cle de secours ne part pas sur une touche Entree tapee d'avance.
        if valide && !(v.etape == Etape::Secours && crate::kernel::timer::monotonic_ms() < v.depuis + 1_500) {
            let etape = v.etape;
            v.occupe = true;
            dessine(&v, (x, y));
            if v.valide() { return; }
            v.occupe = false;
            if v.etape != etape { v.depuis = crate::kernel::timer::monotonic_ms(); }
            sale = true;
        }
        if sale || vue != (x, y) {
            vue = (x, y);
            sale = false;
            dessine(&v, vue);
        }
        crate::kernel::task::sleep_ticks(16);
    }
}
