//! Ce que la personne choisit pour son bureau (BOUCHAUD_PERSONNALISATION_V1) :
//! valeurs, bornes et forme ecrite. Pur ; `reglages` l'applique et le garde.
//!
//! Une ligne « cle=valeur » par choix. Une cle ou une valeur inconnue est
//! ignoree : un fichier abime ne prive que de ce qu'il a perdu.

extern crate alloc;

use alloc::format;
use alloc::string::String;

/// Les applications de la barre, dans l'ordre : leurs `kind` de `window::MENU`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Barre { n: u8, kinds: [u8; Barre::MAX] }

impl Barre {
    pub const MAX: usize = 12;

    const fn de(kinds: &[u8]) -> Barre {
        let mut b = Barre { n: kinds.len() as u8, kinds: [0; Barre::MAX] };
        let mut i = 0;
        while i < kinds.len() { b.kinds[i] = kinds[i]; i += 1; }
        b
    }

    pub fn kinds(&self) -> &[u8] { &self.kinds[..self.n as usize] }

    /// « 6,0,1 ». Vide : aucune. `None` : trop, deux fois la meme, ou illisible.
    fn lit(texte: &str) -> Option<Barre> {
        let mut b = Barre::de(&[]);
        for mot in texte.split(',').filter(|_| !texte.is_empty()) {
            let k = mot.parse::<u8>().ok().filter(|k| *k < 64 && !b.kinds().contains(k))?;
            *b.kinds.get_mut(b.n as usize)? = k;
            b.n += 1;
        }
        Some(b)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choix {
    /// `None` : la couleur suit le fond d'ecran.
    pub accent: Option<u32>,
    /// Corps du verre, 30 (clair) a 95 (presque plein).
    pub verre: u8,
    /// 0 leger, 1 normal, 2 fort.
    pub flou: u8,
    /// Force des ombres, en pour cent ; 0 : aucune.
    pub ombres: u8,
    /// Lisere du verre : 0 aucun, 1 normal, 2 marque.
    pub contour: u8,
    /// Rondeur des ilots et des panneaux, en pour cent.
    pub coins: u8,
    /// Les panneaux depassent un peu leur place avant de s'y poser.
    pub souple: bool,
    /// 0 posee, 1 normale, 2 vive.
    pub vitesse: u8,
    /// Agrandissement des icones sous le pointeur, en pour cent.
    pub loupe: u8,
    /// L'icone d'une application saute quand on l'ouvre.
    pub bond: bool,
    pub processeur: bool,
    pub memoire: bool,
    pub date: bool,
    /// Les cartes du bureau, chacune a part : reglages rapides, calendrier,
    /// etat de la machine.
    pub widgets: [bool; 3],
    /// BOUCHAUD_MAJ_APPLICATIONS_V1 : le systeme tient les applications a jour.
    pub maj_applications: bool,
    /// BOUCHAUD_LOUPE_V1 : rang dans `loupe::NIVEAUX`.
    pub zoom: u8,
    /// Textes, traits et panneaux au contraste le plus fort.
    pub contraste: bool,
    /// Rang du delai dans `VEILLE_MIN` ; 0 : jamais seul.
    pub veille: u8,
    pub barre: Barre,
}

/// Delais de mise en veille proposes, en minutes. 0 : jamais.
pub const VEILLE_MIN: [u16; 5] = [0, 5, 15, 30, 60];

pub const ORIGINE: Choix = Choix {
    accent: None, verre: 62, flou: 1, ombres: 100, contour: 1, coins: 100, souple: true, vitesse: 1,
    loupe: 100, bond: true, processeur: true, memoire: true, date: true, widgets: [true; 3], maj_applications: true, zoom: 0, contraste: false, veille: 0,
    // Nautile, Commande, Fichiers, Notes, Calculatrice, Moniteur, Journal,
    // Fonds d'ecran, Reglages.
    barre: Barre::de(&[6, 0, 1, 9, 4, 3, 7, 16, 8]),
};

fn nombre(v: &str, min: u8, max: u8, ou: &mut u8) -> bool {
    match v.parse::<u8>() {
        Ok(n) if n >= min && n <= max => { *ou = n; true }
        _ => false,
    }
}

fn oui(v: &str, ou: &mut bool) -> bool {
    match v { "0" => *ou = false, "1" => *ou = true, _ => return false }
    true
}

impl Choix {
    /// Change un choix. `false` : cle ou valeur inconnue, rien n'a change.
    pub fn regle(&mut self, cle: &str, valeur: &str) -> bool {
        match cle {
            "accent" if valeur == "fond" => { self.accent = None; true }
            "accent" if valeur.len() == 6 && valeur.bytes().all(|b| b.is_ascii_hexdigit()) => {
                self.accent = u32::from_str_radix(valeur, 16).ok();
                true
            }
            "verre" => nombre(valeur, 30, 95, &mut self.verre),
            "flou" => nombre(valeur, 0, 2, &mut self.flou),
            "ombres" => nombre(valeur, 0, 100, &mut self.ombres),
            "contour" => nombre(valeur, 0, 2, &mut self.contour),
            "coins" => nombre(valeur, 0, 100, &mut self.coins),
            "souple" => oui(valeur, &mut self.souple),
            "vitesse" => nombre(valeur, 0, 2, &mut self.vitesse),
            "loupe" => nombre(valeur, 0, 100, &mut self.loupe),
            "bond" => oui(valeur, &mut self.bond),
            "processeur" => oui(valeur, &mut self.processeur),
            "memoire" => oui(valeur, &mut self.memoire),
            "date" => oui(valeur, &mut self.date),
            "controle" => oui(valeur, &mut self.widgets[0]),
            "calendrier" => oui(valeur, &mut self.widgets[1]),
            "machine" => oui(valeur, &mut self.widgets[2]),
            "maj" => oui(valeur, &mut self.maj_applications),
            "zoom" => nombre(valeur, 0, 5, &mut self.zoom),
            "contraste" => oui(valeur, &mut self.contraste),
            "veille" => nombre(valeur, 0, 4, &mut self.veille),
            // Un choix ecrit quand les trois n'en faisaient qu'un.
            "widgets" => {
                let mut tous = false;
                oui(valeur, &mut tous) && { self.widgets = [tous; 3]; true }
            }
            "barre" => Barre::lit(valeur).map(|b| self.barre = b).is_some(),
            _ => false,
        }
    }

    /// L'ordinateur s'endort-il seul ? Jamais pendant un son ou un plein ecran :
    /// on ecoute ou on regarde sans toucher a rien.
    pub fn doit_dormir(&self, inactif_ms: u64, occupe: bool) -> bool {
        let delai = VEILLE_MIN[self.veille as usize % VEILLE_MIN.len()] as u64 * 60_000;
        delai != 0 && !occupe && inactif_ms >= delai
    }

    pub fn texte(&self) -> String {
        let accent = self.accent.map_or(String::from("fond"), |c| format!("{:06x}", c));
        let barre: alloc::vec::Vec<String> = self.barre.kinds().iter().map(|k| format!("{}", k)).collect();
        format!("accent={}\nverre={}\nflou={}\nombres={}\ncontour={}\ncoins={}\nsouple={}\nvitesse={}\nloupe={}\n\
            bond={}\nprocesseur={}\nmemoire={}\ndate={}\ncontrole={}\ncalendrier={}\nmachine={}\nmaj={}\nzoom={}\ncontraste={}\nveille={}\nbarre={}\n",
            accent, self.verre, self.flou, self.ombres, self.contour, self.coins, self.souple as u8, self.vitesse,
            self.loupe, self.bond as u8, self.processeur as u8, self.memoire as u8, self.date as u8,
            self.widgets[0] as u8, self.widgets[1] as u8, self.widgets[2] as u8, self.maj_applications as u8, self.zoom, self.contraste as u8, self.veille,
            barre.join(","))
    }

    /// Allure des mouvements, en pour cent de la normale.
    pub const fn allure(&self) -> u32 {
        match self.vitesse { 0 => 72, 2 => 140, _ => 100 }
    }

    /// Rayon d'un ilot ou d'un panneau dessine pour `rayon`.
    pub const fn rayon(&self, rayon: u32) -> u32 { rayon * self.coins as u32 / 100 }
}
