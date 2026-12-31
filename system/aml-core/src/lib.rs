//! L'AML : le petit programme que le fabricant d'un PC met dans sa carte mere, et
//! par lequel seul on sait lire la batterie, le capot ou l'adresse du pave
//! tactile (BOUCHAUD_AML_V1). Reference : ACPI 6.5, chapitres 5, 19 et 20.
//!
//! Ce programme n'est pas digne de confiance : il est ecrit par un inconnu, et
//! souvent mal. Ici, rien n'est `unsafe`, chaque lecture est bornee, et une
//! methode qui boucle ou s'emboite trop est arretee. Elle ne touche la machine
//! que par [`Materiel`], ou l'hote peut dire non.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod batterie;
mod champ;
pub mod embarque;
mod execution;
mod noms;
pub mod ressources;
mod valeur;

pub use noms::{Chemin, Seg};
pub use valeur::Valeur;

use alloc::{collections::BTreeMap, rc::Rc, string::String, vec::Vec};
use champ::Champ;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erreur {
    /// La table s'arrete au milieu, ou dit une chose impossible.
    Abimee,
    /// Une instruction que cet interpreteur ne connait pas.
    Inconnue(u16),
    /// Un nom qui ne designe rien.
    Absent,
    /// Le mauvais genre d'objet.
    Genre,
    /// Trop d'instructions ou trop d'appels emboites.
    Trop,
    /// L'hote refuse cet acces.
    Refuse,
}

pub type Res<T> = Result<T, Erreur>;

/// Ou un champ se lit et s'ecrit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Espace {
    Memoire,
    Ports,
    /// Adresse : `bus << 20 | appareil << 15 | fonction << 12 | registre`.
    Pci,
    /// Le controleur embarque : clavier, batterie, ventilateurs.
    Embarque,
    Cmos,
    Autre(u8),
}

/// Ce que l'hote prete. `octets` vaut 1, 2, 4 ou 8.
pub trait Materiel {
    fn lit(&mut self, espace: Espace, adresse: u64, octets: u8) -> Option<u64>;
    fn ecrit(&mut self, espace: Espace, adresse: u64, octets: u8, valeur: u64) -> bool;
    fn dort(&mut self, _us: u64) {}
    /// Centaines de nanosecondes depuis le demarrage.
    fn horloge(&mut self) -> u64 { 0 }
    /// Le programme signale un changement (`Notify`).
    fn previent(&mut self, _appareil: &Chemin, _quoi: u64) {}
}

/// Ce qu'un nom designe.
#[derive(Clone)]
pub(crate) enum Objet {
    Valeur(Valeur),
    Methode { table: usize, debut: usize, fin: usize, args: u8 },
    Region { espace: Espace, base: u64, octets: u64 },
    Champ(Rc<Champ>),
    Appareil,
    Alias(Chemin),
    /// Mutex, evenement, zone thermique : nommes, sans effet ici.
    Autre,
}

pub struct Machine<M> {
    pub materiel: M,
    tables: Vec<Rc<[u8]>>,
    noms: BTreeMap<Chemin, Objet>,
    /// Une DSDT d'avant la revision 2 compte sur 32 bits.
    masque: u64,
    pas: u32,
    profondeur: u8,
    /// Le dernier nom cherche en vain : ce qu'il faut lire quand une methode rend `Absent`.
    pub manque: String,
}

/// Assez pour la pire methode de batterie connue, pas pour figer un fil.
const PAS_MAX: u32 = 400_000;
/// Expressions, blocs et appels emboites : c'est la pile du fil qui les porte.
/// Mesure : 700 octets par etage au pire, 64 Kio de pile.
const PROFONDEUR_MAX: u8 = 60;
const ENTETE: usize = 36;

impl<M: Materiel> Machine<M> {
    pub fn neuve(materiel: M) -> Self {
        let mut noms = BTreeMap::new();
        for n in ["\\_SB", "\\_SI", "\\_GPE", "\\_PR", "\\_TZ"] { noms.insert(Chemin::lis(n), Objet::Appareil); }
        noms.insert(Chemin::lis("\\_GL"), Objet::Autre);
        noms.insert(Chemin::lis("\\_REV"), Objet::Valeur(Valeur::Entier(2)));
        noms.insert(Chemin::lis("\\_OS"), Objet::Valeur(Valeur::texte("Microsoft Windows NT")));
        Machine { materiel, tables: Vec::new(), noms, masque: u64::MAX, pas: 0, profondeur: 0, manque: String::new() }
    }

    /// Ajoute une DSDT ou une SSDT entiere, en-tete compris. Ce qui a ete compris
    /// avant une erreur reste : une table a moitie lue sert encore.
    pub fn charge(&mut self, table: &[u8]) -> Res<()> {
        let dite = table.get(4..8).map(|o| u32::from_le_bytes([o[0], o[1], o[2], o[3]]) as usize).ok_or(Erreur::Abimee)?;
        let corps = table.get(ENTETE..dite).ok_or(Erreur::Abimee)?;
        if self.tables.is_empty() && table[8] < 2 { self.masque = u32::MAX as u64; }
        self.tables.push(corps.into());
        self.pas = 0;
        self.profondeur = 0;
        self.execute_table(self.tables.len() - 1)
    }

    /// La valeur de `chemin`, ou ce que rend cette methode. Une reference rendue
    /// est suivie.
    pub fn evalue(&mut self, chemin: &Chemin, args: &[Valeur]) -> Res<Valeur> {
        self.pas = 0;
        self.profondeur = 0;
        self.manque.clear();
        let v = self.valeur_de(chemin, args.to_vec())?;
        self.suit(v)
    }

    pub fn existe(&self, chemin: &Chemin) -> bool { self.noms.contains_key(chemin) }

    pub fn appareils(&self) -> Vec<Chemin> {
        self.noms.iter().filter(|(_, o)| matches!(o, Objet::Appareil)).map(|(c, _)| c.clone()).collect()
    }

    /// Un entier, si `chemin` en a un.
    pub fn entier(&mut self, chemin: &Chemin) -> Option<u64> { self.evalue(chemin, &[]).ok()?.entier() }

    /// Cet appareil porte-t-il cet identifiant (`_HID` ou `_CID`) ?
    pub fn porte(&mut self, appareil: &Chemin, identifiant: &str) -> bool {
        ["_HID", "_CID"].iter().any(|n| {
            let Ok(v) = self.evalue(&appareil.plus(n), &[]) else { return false };
            match v {
                Valeur::Paquet(p) => { let p = p.borrow().clone(); p.iter().any(|v| est_identifiant(v, identifiant)) }
                v => est_identifiant(&v, identifiant),
            }
        })
    }

    /// `_STA` : present et en service. Sans `_STA`, un appareil l'est.
    pub fn present(&mut self, appareil: &Chemin) -> bool {
        let c = appareil.plus("_STA");
        !self.existe(&c) || self.entier(&c).is_some_and(|v| v & 1 != 0)
    }

    /// Prepare les appareils comme le fait tout systeme : la region du controleur
    /// embarque est annoncee ouverte, puis chaque `_INI` present est joue.
    pub fn demarre(&mut self) {
        let sb = Chemin::lis("\\_SB");
        let _ = self.evalue(&sb.plus("_INI"), &[]);
        for a in self.appareils() {
            if self.porte(&a, "PNP0C09") { let _ = self.evalue(&a.plus("_REG"), &[Valeur::Entier(3), Valeur::Entier(1)]); }
        }
        for a in self.appareils() {
            if a != sb && self.existe(&a.plus("_INI")) && self.present(&a) { let _ = self.evalue(&a.plus("_INI"), &[]); }
        }
    }
}

fn est_identifiant(v: &Valeur, voulu: &str) -> bool {
    match v {
        Valeur::Entier(n) => identifiant_eisa(*n as u32) == voulu,
        v => v.chaine().is_some_and(|t| t == voulu),
    }
}

/// `EISAID("PNP0C0A")`, relu : trois lettres de cinq bits, quatre chiffres.
pub fn identifiant_eisa(n: u32) -> String {
    let n = n.swap_bytes();
    let mut t = String::new();
    for d in [26, 21, 16] { t.push((b'@' + (n >> d & 31) as u8) as char); }
    for d in [12, 8, 4, 0] { t.push(char::from_digit(n >> d & 15, 16).unwrap_or('0').to_ascii_uppercase()); }
    t
}
