//! Les notifications du bureau (BOUCHAUD_NOTIFICATIONS_V1) : file, duree,
//! geometrie. PUR : ni ecran ni horloge, teste par `tools/gui/test_notification.rs`.
//!
//! Elles s'empilent sous la barre du haut, a droite. Une notification glisse
//! depuis le bord, reste le temps d'etre lue, puis s'en va ; un clic l'ouvre ou
//! la ferme. Une bulle immobile ne demande aucune trame.

use alloc::string::String;
use alloc::vec::Vec;

pub const LARGEUR: i32 = 340;
/// Pour une ligne de detail ; chaque ligne de plus l'agrandit d'`INTERLIGNE`.
pub const HAUTEUR: i32 = 68;
pub const INTERLIGNE: i32 = 18;
/// Au-dela, la derniere finit par « … ».
pub const LIGNES_MAX: usize = 3;
pub const ESPACE: i32 = 8;
pub const MARGE: i32 = 12;
/// Debord de l'ombre autour d'une bulle.
pub const OMBRE: i32 = 8;
/// Bulles visibles ; les suivantes attendent leur tour.
pub const VISIBLES: usize = 3;
pub const ATTENTE_MAX: usize = 16;
const ENTREE_MS: u64 = 220;
const SORTIE_MS: u64 = 180;
const LECTURE_MS: u64 = 6_000;
/// Un echec merite plus de temps qu'une bonne nouvelle.
const LECTURE_ALERTE_MS: u64 = 12_000;
/// Cote du bouton de fermeture.
const CROIX: i32 = 26;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Icone {
    Stockage, Clavier, Souris, Autre, Alerte, Fichier,
    /// Celle de l'application que ce fichier execute.
    Application(String),
}

/// Ce qu'ouvre un clic.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Cible {
    Aucune, Usb, Permissions, Moniteur, Dossier(String),
    /// Relancer ce programme, sous ce titre, avec cette zone utile.
    Application { chemin: String, titre: String, zone: (i32, i32) },
    /// Ramener devant la fenetre qui a prevenu.
    Fenetre(u64),
    /// Une application telechargee : proposer de l'installer.
    Installation(String),
}

/// La phrase d'une application, telle qu'on accepte de la montrer : une ligne,
/// sans caractere qui se cache ou retourne le texte. `None` : rien a dire.
pub fn phrase(brut: &[u8]) -> Option<String> {
    const LONGUEUR: usize = 160;
    let texte = core::str::from_utf8(brut).ok()?;
    let cache = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let propre: String = texte.lines().next()?.chars().filter(|&c| !cache(c)).take(LONGUEUR).collect();
    let propre = propre.trim();
    (!propre.is_empty()).then(|| propre.into())
}

/// Une application previent trois fois en trente secondes, pas davantage.
#[derive(Clone, Copy, Default)]
pub struct Cadence { derniers: [u64; 3] }

impl Cadence {
    pub fn accepte(&mut self, maintenant: u64) -> bool {
        let maintenant = maintenant.max(1);
        if self.derniers[0] != 0 && maintenant < self.derniers[0] + 30_000 { return false; }
        self.derniers = [self.derniers[1], self.derniers[2], maintenant];
        true
    }
}

/// BOUCHAUD_BULLE_ENTIERE_V1 : la fin d'une phrase est souvent ce qu'il faut
/// faire ; elle se lisait « La cle a ete retiree : un autre a… ». Coupe entre
/// deux mots ; la derniere ligne porte tout le reste.
pub fn en_lignes(texte: &str, tient: impl Fn(&str) -> bool) -> Vec<String> {
    let (mut lignes, mut reste) = (Vec::new(), texte.trim());
    while lignes.len() + 1 < LIGNES_MAX && !tient(reste) {
        let coupe = reste.match_indices(' ').map(|(i, _)| i).take_while(|&i| tient(&reste[..i])).last()
            .or_else(|| reste.find(' '));
        let Some(i) = coupe else { break };
        lignes.push(reste[..i].into());
        reste = reste[i..].trim_start();
    }
    lignes.push(reste.into());
    lignes
}

#[derive(Clone, Debug)]
pub struct Bulle {
    pub icone: Icone,
    pub titre: String,
    pub detail: String,
    /// `detail`, en lignes ; vide : pas encore mesure, elle attend.
    pub lignes: Vec<String>,
    pub cible: Cible,
    /// Premiere apparition ; 0 : attend une place.
    debut: u64,
    fin: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Cadre { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }

impl Cadre {
    fn contient(&self, x: i32, y: i32) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h }
}

pub struct Pile { bulles: Vec<Bulle> }

impl Pile {
    pub const fn neuve() -> Self { Self { bulles: Vec::new() } }

    pub fn pose(&mut self, icone: Icone, titre: &str, detail: &str, cible: Cible) {
        // La meme annonce, encore visible, ne se repete pas.
        if self.bulles.iter().any(|b| b.titre == titre && b.detail == detail) { return; }
        if self.bulles.len() >= ATTENTE_MAX { self.bulles.remove(0); }
        self.bulles.push(Bulle { icone, titre: titre.into(), detail: detail.into(), lignes: Vec::new(), cible, debut: 0, fin: 0 });
    }

    /// Un detail a mesurer, puis a rendre a `mesure`.
    pub fn a_mesurer(&self) -> Option<String> { self.bulles.iter().find(|b| b.lignes.is_empty()).map(|b| b.detail.clone()) }

    pub fn mesure(&mut self, detail: &str, lignes: Vec<String>) {
        for b in self.bulles.iter_mut().filter(|b| b.lignes.is_empty() && b.detail == detail) { b.lignes = lignes.clone(); }
    }

    /// Place finale de chaque bulle visible, sur un ecran de `largeur`, sous `haut`.
    pub fn cadres(&self, largeur: i32, haut: i32) -> Vec<Cadre> {
        let mut c = premier(largeur, haut);
        self.visibles().map(|b| {
            c.h = b.hauteur();
            let ici = c;
            c.y += c.h + ESPACE;
            ici
        }).collect()
    }

    /// Fait vivre la pile. Rend (l'ecran change, prochaine date utile).
    pub fn avance(&mut self, maintenant: u64) -> (bool, Option<u64>) {
        let avant = self.bulles.len();
        self.bulles.retain(|b| b.debut == 0 || maintenant < b.fin + SORTIE_MS);
        let mut change = self.bulles.len() != avant;
        for b in self.bulles.iter_mut().take(VISIBLES) {
            if b.debut == 0 && !b.lignes.is_empty() {
                b.debut = maintenant.max(1);
                b.fin = b.debut + if b.icone == Icone::Alerte { LECTURE_ALERTE_MS } else { LECTURE_MS };
                change = true;
            }
        }
        let mut prochaine: Option<u64> = None;
        for b in self.visibles() {
            let bouge = maintenant < b.debut + ENTREE_MS || maintenant >= b.fin;
            change |= bouge || b.arrivee(maintenant);
            let date = if bouge { maintenant + 1 } else { b.fin };
            prochaine = Some(prochaine.map_or(date, |p| p.min(date)));
        }
        (change, prochaine)
    }

    pub fn visibles(&self) -> impl Iterator<Item = &Bulle> {
        self.bulles.iter().take(VISIBLES).filter(|b| b.debut != 0)
    }

    /// Ce qu'un clic en `(x, y)` atteint : la bulle s'en va. `Some(Aucune)` : le
    /// clic est pris, rien n'est a ouvrir.
    pub fn clic(&mut self, largeur: i32, haut: i32, x: i32, y: i32, maintenant: u64) -> Option<Cible> {
        let cadres = self.cadres(largeur, haut);
        let rang = cadres.iter().position(|c| c.contient(x, y))?;
        let croix = croix(cadres[rang]).contient(x, y);
        let b = self.bulles.iter_mut().filter(|b| b.debut != 0).nth(rang)?;
        b.fin = b.fin.min(maintenant);
        Some(if croix { Cible::Aucune } else { b.cible.clone() })
    }
}

impl Bulle {
    fn hauteur(&self) -> i32 { HAUTEUR + INTERLIGNE * (self.lignes.len().clamp(1, LIGNES_MAX) as i32 - 1) }

    /// Decalage vers le bord droit, en pixels.
    pub fn decalage(&self, maintenant: u64) -> i32 {
        let course = (LARGEUR + MARGE + OMBRE) as u64;
        let reste = if maintenant >= self.fin {
            // Depart accelere.
            let p = (maintenant - self.fin).min(SORTIE_MS) * 1000 / SORTIE_MS;
            p * p / 1000
        } else {
            let p = 1000 - maintenant.saturating_sub(self.debut).min(ENTREE_MS) * 1000 / ENTREE_MS;
            p * p * p / 1_000_000
        };
        (course * reste / 1000) as i32
    }
    /// La derniere image de l'entree : la bulle a sa place exacte.
    fn arrivee(&self, maintenant: u64) -> bool { maintenant < self.debut + ENTREE_MS + 40 }
}

fn premier(largeur: i32, haut: i32) -> Cadre {
    let w = LARGEUR.min(largeur - 2 * MARGE).max(0);
    Cadre { x: largeur - MARGE - w, y: haut + MARGE, w, h: HAUTEUR }
}

pub fn croix(c: Cadre) -> Cadre { Cadre { x: c.x + c.w - CROIX - 4, y: c.y + 4, w: CROIX, h: CROIX } }

/// Tout ce que la pile peut peindre, ombres et glissement compris.
pub fn zone(largeur: i32, haut: i32) -> Cadre {
    let c = premier(largeur, haut);
    let x = c.x - OMBRE;
    Cadre { x, y: c.y - OMBRE, w: largeur - x, h: VISIBLES as i32 * (HAUTEUR + (LIGNES_MAX as i32 - 1) * INTERLIGNE + ESPACE) + 2 * OMBRE }
}
