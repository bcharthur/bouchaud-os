//! BOUCHAUD_RENDU_VERIF_V1 : le banc de composition, dans le vrai bureau.
//!
//! `export BO_RENDU_VERIFIE=1` dans l'autorun : un pointeur automatique joue
//! un scenario de [`PAS`] trames (balayages du Dock, demi-tours, menus ouverts
//! pendant l'agrandissement, fenetre glissee par-dessus). Apres CHAQUE trame,
//! l'image composee par degats est comparee, pixel a pixel, a un redessin
//! integral de la meme scene. Tout ecart est un residu ou une erreur de
//! composition. L'image incrementale est ensuite remise : le banc observe,
//! il ne repare rien. Inerte sans la variable.

extern crate alloc;

use alloc::vec::Vec;
use crate::gui::framebuffer as fb;
use crate::gui::window::{self, Win};

pub const PAS: u32 = 720;

pub struct Banc {
    pas: u32,
    trames: u32,
    fautives: u32,
    /// Trames ecartees parce que l'heure changeait pendant la comparaison.
    reportees: u32,
    pire: usize,
    total: u64,
    prise: (i32, i32),
    graine: u32,
    fini: bool,
}

impl Banc {
    pub fn depuis_env() -> Option<Banc> {
        crate::shell::exported().iter().any(|e| e == "BO_RENDU_VERIFIE=1").then(|| Banc {
            pas: 0, trames: 0, fautives: 0, reportees: 0, pire: 0, total: 0, prise: (0, 0), graine: 0x2f6e, fini: false,
        })
    }

    /// La position et le bouton gauche du tour courant. `None` une fois fini.
    pub fn etape(&mut self, wins: &[Win]) -> Option<(usize, usize, bool)> {
        if self.fini {
            return None;
        }
        let n = self.pas;
        self.pas += 1;
        if n >= PAS {
            self.fini = true;
            crate::serial_println!(
                "BOUCHAUD_RENDU_VERIF_FIN ecran={}x{} trames={} fautives={} pixels_pire={} pixels_total={} reportees_horloge={}",
                fb::width(), fb::height(), self.trames, self.fautives, self.pire, self.total,
                self.reportees);
            return None;
        }
        let (l, h) = (fb::width() as i32, fb::height() as i32);
        // Un aller-retour entre `a` et `b` en `periode` tours.
        let va = |k: u32, periode: u32, a: i32, b: i32| -> i32 {
            let t = (k % periode) as i32;
            let m = (periode / 2) as i32;
            let t = if t < m { t } else { periode as i32 - t };
            a + (b - a) * t / m.max(1)
        };
        let applications = window::start_btn(0);
        let apps = (applications.x + applications.w / 2, applications.y + applications.h / 2);
        let centre = crate::gui::widgets::bouton_centre();
        let centre = (centre.x + centre.w / 2, centre.y + centre.h / 2);
        let bureau = (l / 3, h / 2);
        let loupe = crate::gui::widgets::bouton_recherche();
        let loupe = (loupe.x + loupe.w / 2, loupe.y + loupe.h / 2);
        let fenetre = crate::gui::widgets::bouton_menu_fenetre(wins)
            .map_or(bureau, |b| (b.x + b.w / 2, b.y + b.h / 2));
        let (x, y, appui) = match n {
            // Balayages rapides le long du Dock.
            0..=99 => (va(n, 34, l / 5, l * 4 / 5), h - 40, false),
            // Entrees et sorties par le haut.
            100..=179 => (va(n, 80, l / 3, l * 2 / 3), va(n, 12, h - 170, h - 8), false),
            // Dans la zone d'influence, mais sur aucune icone.
            180..=239 => (va(n, 24, l / 4, l * 3 / 4), va(n, 10, h - 119, h - 96), false),
            // Menu Applications, ouvert depuis le Dock agrandi.
            240..=259 => (apps.0, apps.1, false),
            260..=261 => (apps.0, apps.1, true),
            262..=299 => (va(n, 20, apps.0 - 60, apps.0 + 420), va(n, 14, h - 300, h - 30), false),
            300..=301 => (bureau.0, h / 6, false),
            302..=303 => (bureau.0, h / 6, true),
            // Centre de controle.
            304..=319 => (centre.0, centre.1, false),
            320..=321 => (centre.0, centre.1, true),
            322..=369 => (va(n, 22, l - 360, l - 20), va(n, 30, 40, h - 20), false),
            370..=371 => (bureau.0, h / 3, false),
            372..=373 => (bureau.0, h / 3, true),
            // Lancement depuis le Dock : rebond, puis balayage pendant celui-ci.
            374..=389 => (apps.0 + 3 * crate::gui::atelier::dock::CELLULE, apps.1, false),
            390..=391 => (apps.0 + 3 * crate::gui::atelier::dock::CELLULE, apps.1, true),
            392..=429 => (va(n, 16, l / 4, l * 3 / 4), h - 50, false),
            // La fenetre ouverte, glissee par-dessus le Dock et remontee.
            430..=431 => {
                if let Some(w) = wins.iter().rev().find(|w| !w.min) {
                    self.prise = (w.x + w.w / 2, w.y + 14);
                }
                (self.prise.0, self.prise.1, false)
            }
            432..=433 => (self.prise.0, self.prise.1, true),
            434..=499 => (va(n, 40, self.prise.0, l * 3 / 4), va(n, 66, self.prise.1, h - 60), true),
            500..=503 => (self.prise.0, self.prise.1, false),
            // Sauts au hasard, reproductibles.
            504..=569 => {
                self.graine = self.graine.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let a = (self.graine >> 16) as i32;
                self.graine = self.graine.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let b = (self.graine >> 16) as i32;
                let bas = n % 3 != 0;
                (a % l, if bas { h - 1 - b % 160 } else { b % h }, false)
            }
            570..=599 => (bureau.0, bureau.1 + (n % 2) as i32, false),
            // Spotlight : ouvert, survole, referme par un clic a cote.
            600..=611 => (loupe.0, loupe.1, false),
            612..=613 => (loupe.0, loupe.1, true),
            614..=635 => (va(n, 14, l / 3, l * 2 / 3), va(n, 18, h / 5, h / 2), false),
            636..=637 => (l / 8, h * 3 / 4, true),
            // Menu « Fenetre » : ses lignes survolees, puis referme.
            638..=651 => (fenetre.0, fenetre.1, false),
            652..=653 => (fenetre.0, fenetre.1, true),
            654..=689 => (fenetre.0 + va(n, 10, -20, 120), va(n, 24, 40, 210), false),
            690..=691 => (l / 8, h * 3 / 4, true),
            // Retour au repos.
            _ => (bureau.0, bureau.1 + (n % 2) as i32, false),
        };
        Some((x.clamp(0, l - 1) as usize, y.clamp(0, h - 1) as usize, appui))
    }

    /// Compare la trame composee a `redessine` (la scene entiere, sans decoupe).
    ///
    /// `a_l_heure`, lu APRES le redessin, dit si l'heure est encore celle du
    /// dernier tic d'horloge. Sinon la minute vient de changer : le redessin
    /// montre une heure que le bureau n'a pas encore ete prie de peindre (le
    /// tic la degrade dans les millisecondes qui suivent). La trame n'est pas
    /// comparable ; elle est comptee a part.
    pub fn controle(&mut self, redessine: impl FnOnce(), a_l_heure: impl FnOnce() -> bool) {
        if self.fini {
            return;
        }
        let (l, h) = (fb::width(), fb::height());
        let incremental = capture(l, h);
        fb::reset_clip();
        redessine();
        if !a_l_heure() {
            for y in 0..h {
                fb::ligne_mut(0, y, l).copy_from_slice(&incremental[y * l..(y + 1) * l]);
            }
            self.reportees += 1;
            return;
        }
        let (mut ecarts, mut x0, mut y0, mut x1, mut y1) = (0usize, l, h, 0, 0);
        for y in 0..h {
            let ligne = fb::ligne_mut(0, y, l);
            for (x, (a, b)) in incremental[y * l..(y + 1) * l].iter().zip(ligne.iter()).enumerate() {
                if (a ^ b) & 0x00ff_ffff != 0 {
                    ecarts += 1;
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        for y in 0..h {
            fb::ligne_mut(0, y, l).copy_from_slice(&incremental[y * l..(y + 1) * l]);
        }
        self.trames += 1;
        if ecarts > 0 {
            self.fautives += 1;
            self.total += ecarts as u64;
            self.pire = self.pire.max(ecarts);
            if self.fautives <= 40 {
                crate::serial_println!("BOUCHAUD_RENDU_VERIF pas={} pixels={} boite={},{},{}x{}",
                    self.pas, ecarts, x0, y0, x1 - x0, y1 - y0);
            }
        }
    }
}

fn capture(l: usize, h: usize) -> Vec<u32> {
    let mut v = Vec::with_capacity(l * h);
    for y in 0..h {
        v.extend_from_slice(fb::ligne_mut(0, y, l));
    }
    v
}
