//! Politique de recuperation en arriere-plan (BOUCHAUD_MEM_KRECLAIMD_V1) : PURE.
//!
//! Inspiree de `kswapd` et des filigranes de zone de Linux : trois seuils de pages
//! libres (`min` < `bas` < `haut`) ; on commence a recuperer sous `bas`, on continue
//! jusqu'a `haut` (hysteresis : pas de va-et-vient autour d'un seuil unique), par lots
//! bornes pour ne jamais tenir un verrou longtemps. `min` suit Linux : racine carree
//! de seize fois la memoire en Kio (`min_free_kbytes`), et non un pourcentage fixe qui
//! videraient le cache de pages d'une machine qui n'a aucun besoin de memoire.

/// Seuils, en pages de 4 Kio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filigranes {
    pub min: u64,
    pub bas: u64,
    pub haut: u64,
}

/// Racine carree entiere (Newton, sans flottant : la cible n'a pas de SSE).
pub fn racine_entiere(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// Filigranes d'une machine de `pages_total` pages : `min = sqrt(Kio * 16) / 4` pages (Linux),
/// `bas = min + 1 %` et `haut = min + 2 %` de la memoire (le `watermark_scale_factor` de Linux,
/// pris large : sans swap, une rafale d'allocations -- le navigateur -- ne peut etre absorbee
/// que par une reserve deja prete). Plancher de 128 pages pour `min`.
pub fn filigranes(pages_total: u64) -> Filigranes {
    let kio = pages_total.saturating_mul(4);
    let min = (racine_entiere(kio.saturating_mul(16)) / 4).max(128);
    Filigranes { min, bas: min + pages_total / 100, haut: min + pages_total / 50 }
}

/// Periode de reveil du fil en tics (1 ms) : d'autant plus courte que la reserve est proche du
/// seuil, pour suivre une rafale ; longue quand la memoire est abondante.
pub fn periode_tics(libres: u64, f: Filigranes) -> u64 {
    if libres >= f.haut.saturating_mul(8) { 250 }
    else if libres >= f.haut.saturating_mul(3) { 50 }
    else if libres >= f.haut { 10 }
    else { 2 }
}

/// Lot maximal recupere en un tour : borne le temps passe sous les verrous du cache.
pub const LOT_MAX: u64 = 512;

/// Ce que le fil fait a ce tour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Rien a faire : on dort.
    Dormir,
    /// Recuperer au plus ce nombre de pages.
    Recuperer(u64),
}

/// `libres` : pages libres ; `actif` : une campagne est en cours (hysteresis).
/// Rend la decision et le nouvel etat `actif`.
pub fn decide(libres: u64, f: Filigranes, actif: bool) -> (Decision, bool) {
    let seuil = if actif { f.haut } else { f.bas };
    if libres >= seuil {
        return (Decision::Dormir, false);
    }
    let manque = f.haut - libres.min(f.haut);
    (Decision::Recuperer(manque.min(LOT_MAX)), true)
}
