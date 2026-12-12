//! Politique de session : facteurs d'ouverture, essais, delais, inactivite.
//!
//! Module PUR (ni allocation ni E/S) : le meme fichier est compile par le noyau
//! et par `tools/securite/test_verrou.rs`.
//!
//! # Ce que la politique garantit
//!
//! * Trois facteurs, jamais confondus : mot de passe, code PIN, schema. Chacun a
//!   sa propre empreinte (sel different) ; un PIN n'est pas un mot de passe court.
//! * Un secret trop faible est refuse a la POSE, pas a l'usage : PIN de 4 a 8
//!   chiffres ni uniforme ni suite evidente, schema de 4 a 9 points distincts,
//!   mot de passe de 8 caracteres au moins.
//! * Un echec ne coute rien trois fois, puis les delais doublent (5 s, 10 s,
//!   20 s... plafonnes a 15 min). Le delai est le SEUL rempart d'un PIN, dont
//!   l'espace est petit : il est donc compte sur l'horloge monotone et ne se
//!   remet a zero que par une ouverture reussie.
//! * Le verrou automatique se declenche apres une inactivite choisie ; `0` veut
//!   dire « jamais » et reste un choix explicite.

/// Un moyen d'ouvrir la session.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Facteur {
    MotDePasse,
    Pin,
    Schema,
}

impl Facteur {
    /// Bit du facteur dans un masque de facteurs disponibles.
    pub const fn bit(self) -> u8 {
        match self {
            Facteur::MotDePasse => 1,
            Facteur::Pin => 2,
            Facteur::Schema => 4,
        }
    }

    pub const fn nom(self) -> &'static str {
        match self {
            Facteur::MotDePasse => "mot de passe",
            Facteur::Pin => "code PIN",
            Facteur::Schema => "schema",
        }
    }

    /// Prefixe de separation de domaine : un meme texte donne une empreinte
    /// differente selon le facteur auquel il est presente.
    pub const fn domaine(self) -> &'static str {
        match self {
            Facteur::MotDePasse => "",
            Facteur::Pin => "pin:",
            Facteur::Schema => "schema:",
        }
    }
}

pub const MDP_MIN: usize = 8;
pub const PIN_MIN: usize = 4;
pub const PIN_MAX: usize = 8;
pub const SCHEMA_MIN: usize = 4;
pub const SCHEMA_MAX: usize = 9;
/// Nombre d'echecs sans delai.
pub const ECHECS_GRATUITS: u32 = 3;
/// Premier delai, en millisecondes, apres les echecs gratuits.
pub const DELAI_BASE_MS: u64 = 5_000;
/// Plafond du delai : 15 minutes.
pub const DELAI_MAX_MS: u64 = 15 * 60 * 1000;

pub fn mot_de_passe_valide(mot: &str) -> Result<(), &'static str> {
    if mot.chars().count() < MDP_MIN {
        return Err("mot de passe trop court (8 caracteres au moins)");
    }
    if mot.chars().all(|c| c == mot.chars().next().unwrap_or(' ')) {
        return Err("mot de passe uniforme");
    }
    Ok(())
}

/// PIN : 4 a 8 chiffres, ni tous identiques ni suite montante/descendante.
pub fn pin_valide(pin: &str) -> Result<(), &'static str> {
    let b = pin.as_bytes();
    if b.len() < PIN_MIN || b.len() > PIN_MAX {
        return Err("le PIN doit avoir 4 a 8 chiffres");
    }
    if !b.iter().all(|c| c.is_ascii_digit()) {
        return Err("le PIN ne contient que des chiffres");
    }
    if b.iter().all(|&c| c == b[0]) {
        return Err("PIN trop previsible : chiffres identiques");
    }
    let monte = b.windows(2).all(|p| p[1] == p[0] + 1);
    let descend = b.windows(2).all(|p| p[0] == p[1] + 1);
    if monte || descend {
        return Err("PIN trop previsible : suite de chiffres");
    }
    Ok(())
}

/// Schema : points de 0 a 8 (grille 3x3, ligne par ligne), distincts, 4 a 9.
pub fn schema_valide(points: &[u8]) -> Result<(), &'static str> {
    if points.len() < SCHEMA_MIN {
        return Err("le schema relie 4 points au moins");
    }
    if points.len() > SCHEMA_MAX {
        return Err("le schema relie 9 points au plus");
    }
    let mut vus = 0u16;
    for &p in points {
        if p > 8 {
            return Err("point hors de la grille");
        }
        if vus & (1 << p) != 0 {
            return Err("un point ne se relie qu'une fois");
        }
        vus |= 1 << p;
    }
    Ok(())
}

/// Forme canonique d'un schema : les points numerotes de 1 a 9, en texte
/// (`"14789"`). C'est ce texte, prefixe de son domaine, qui est derive.
pub fn schema_canonique(points: &[u8], sortie: &mut [u8; SCHEMA_MAX]) -> usize {
    let n = points.len().min(SCHEMA_MAX);
    for i in 0..n {
        sortie[i] = b'1' + points[i].min(8);
    }
    n
}

/// Lit un schema saisi au clavier, `1-4-7-8-9` ou `14789` (points 1 a 9).
pub fn schema_depuis_texte(texte: &str, sortie: &mut [u8; SCHEMA_MAX]) -> Option<usize> {
    let mut n = 0;
    for c in texte.bytes() {
        match c {
            b'1'..=b'9' => {
                if n == SCHEMA_MAX {
                    return None;
                }
                sortie[n] = c - b'1';
                n += 1;
            }
            b'-' | b' ' | b',' => {}
            _ => return None,
        }
    }
    Some(n)
}

/// Delai impose apres `echecs` echecs consecutifs, en millisecondes.
pub fn delai_apres(echecs: u32) -> u64 {
    if echecs < ECHECS_GRATUITS {
        return 0;
    }
    let palier = (echecs - ECHECS_GRATUITS).min(20);
    DELAI_BASE_MS.saturating_mul(1u64 << palier).min(DELAI_MAX_MS)
}

/// Compteur d'echecs d'une session, avec le delai qu'ils imposent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Essais {
    echecs: u32,
    /// Instant monotone (ms) avant lequel plus aucun essai n'est admis.
    bloque_jusqu_a: u64,
}

impl Essais {
    pub const fn neuf() -> Self {
        Self { echecs: 0, bloque_jusqu_a: 0 }
    }

    /// `Ok(())` si un essai est admis, sinon `Err(restant_ms)`.
    pub fn peut_essayer(&self, maintenant_ms: u64) -> Result<(), u64> {
        if maintenant_ms < self.bloque_jusqu_a {
            Err(self.bloque_jusqu_a - maintenant_ms)
        } else {
            Ok(())
        }
    }

    /// Note un echec et rend le delai qu'il impose (0 pendant les gratuits).
    pub fn echec(&mut self, maintenant_ms: u64) -> u64 {
        self.echecs = self.echecs.saturating_add(1);
        let delai = delai_apres(self.echecs);
        self.bloque_jusqu_a = maintenant_ms.saturating_add(delai);
        delai
    }

    pub fn succes(&mut self) {
        *self = Self::neuf();
    }

    pub fn echecs(&self) -> u32 {
        self.echecs
    }
}

/// Faut-il verrouiller ? `delai_ms == 0` : jamais.
pub fn doit_verrouiller(inactif_ms: u64, delai_ms: u64) -> bool {
    delai_ms != 0 && inactif_ms >= delai_ms
}

/// Delais d'inactivite proposes, en secondes (0 = jamais).
pub const DELAIS_INACTIVITE_S: [u32; 6] = [0, 60, 300, 900, 1800, 3600];
