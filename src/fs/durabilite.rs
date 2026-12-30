// NOTE : commentaires `//` et non `//!` -- ce fichier est compile tel quel par
// `tools/fs/test_durabilite.rs` (`#[path]`).
//
// Ce qu'une synchronisation a fait, pour ceux qui l'ont demandee.
//
// BOUCHAUD_DURABILITE_VERDICT_V1
//
// Un seul entier disait a la fois « n fichiers ecrits » et « echec -1, -2 ou
// -3 ». Trois appelants s'y sont trompes : les permissions et les mots de passe
// lisaient `!= 0` comme une panne (donc chaque succes), et l'extinction lisait
// `>= -2` comme un succes (donc aussi -1, l'ecriture ratee).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Echec {
    /// Le volume existe et l'ecriture a echoue.
    Ecriture,
    /// Ce qu'il y a a garder ne tient pas sur le volume. L'etat d'avant y reste.
    Plein,
    /// Cette machine n'a pas ce volume : rien a ecrire, donc rien de perdu.
    SansZone,
    /// Le montage n'a pas tout relu : ecrire remplacerait un etat sain.
    MontageIncomplet,
}

/// Nombre d'entrees que porte le volume, ou pourquoi il n'a pas ete ecrit.
pub type Verdict = Result<usize, Echec>;

impl Echec {
    pub const fn phrase(self) -> &'static str {
        match self {
            Echec::Ecriture => "ecriture sur le disque en echec",
            Echec::Plein => "plus de place sur le disque",
            Echec::SansZone => "aucun volume persistant sur cette machine",
            Echec::MontageIncomplet => "volume relu incompletement, laisse intact",
        }
    }
}

/// Des donnees que quelqu'un croit gardees ne le sont pas.
pub const fn perte(v: &Verdict) -> bool {
    matches!(v, Err(Echec::Ecriture | Echec::Plein | Echec::MontageIncomplet))
}

/// Le nombre des journaux serie, inchange pour ceux qui les lisent.
pub const fn code(v: &Verdict) -> i64 {
    match v {
        Ok(n) => *n as i64,
        Err(Echec::Ecriture) => -1,
        Err(Echec::SansZone) => -2,
        Err(Echec::MontageIncomplet) => -3,
        Err(Echec::Plein) => -4,
    }
}
