//! Choix du donneur pour le vol de travail -- la POLITIQUE, separee du noyau.
//!
//! # Pourquoi ce module existe separement
//!
//! La regle qui decide s'il faut voler tenait en une ligne au milieu de
//! `try_steal`, entouree d'acces per-CPU, d'identites generationnelles et de
//! revendications atomiques. Elle etait donc inverifiable autrement qu'en
//! demarrant le systeme -- et c'est exactement ce qui a permis au defaut
//! ci-dessous de vivre sans etre vu.
//!
//! Ici elle est une fonction pure : la pression est fournie par l'appelant.
//! Un test hote peut donc la contredire en une milliseconde.
//!
//! # Le defaut que ce module encode, et sa mesure
//!
//! `pression_volable()` rend `bandes[1].longueur()` : le nombre de taches
//! NORMALES EN ATTENTE. La tache que le coeur execute n'y figure pas -- elle a
//! quitte la file au moment d'etre elue.
//!
//! Le filtre s'ecrivait `pression > 1`, justifie par « garder une tache au
//! donneur ». Ce raisonnement serait juste si la longueur comptait la tache
//! courante. Elle ne la compte pas. `> 1` exigeait donc DEUX taches en attente
//! EN PLUS de celle qui tourne : un coeur avec une tache en cours et une en
//! attente n'etait jamais deleste, meme avec trois coeurs au repos.
//!
//! La campagne SMP4 le montre sans ambiguite -- `steal=0/0`, donc pas une
//! seule TENTATIVE, et `rej_bal` cumule a 2852 sur les quatre coeurs : chaque
//! occasion rejetee au filtre, avant meme d'essayer.
//!
//! Le seuil correct est UNE tache en attente. Le donneur garde alors ce qu'il
//! execute -- rien ne lui est retire --, et la tache qui patientait derriere
//! part sur un coeur libre. C'est precisement la ou nait le parallelisme.

/// Nombre minimal de taches EN ATTENTE pour qu'un vol cree du parallelisme.
///
/// Un donneur a `PRESSION_MINIMALE` en attente execute deja autre chose : lui
/// prendre celle qui patiente ne le ralentit pas, cela occupe un coeur de plus.
pub const PRESSION_MINIMALE: usize = 1;

/// Choisit le coeur a delester, ou aucun.
///
/// `pression(c)` doit rendre le travail VOLABLE de `c` -- le fond de file, pas
/// l'interactif : une tache interactive volee paie une migration au moment
/// precis ou elle doit repondre.
///
/// Le donneur retenu est le plus charge, pour que le vol suivant ait encore un
/// candidat plutot que d'egaliser deux coeurs et de relancer un scan.
pub fn choisit_donneur(
    voleur: usize,
    en_ligne: usize,
    pression: impl Fn(usize) -> usize,
) -> Option<usize> {
    (0..en_ligne)
        .filter(|&candidat| candidat != voleur)
        .map(|candidat| (candidat, pression(candidat)))
        .filter(|&(_, charge)| charge >= PRESSION_MINIMALE)
        .max_by_key(|&(_, charge)| charge)
        .map(|(candidat, _)| candidat)
}

// BOUCHAUD_COEUR_PHYSIQUE_LIBRE_V1 -- deux calculs sur un seul coeur physique.
//
// Le placement ne se decide qu'au REVEIL, et un calcul ne dort pas : pose a cote
// d'un fil charge, il y restait, a cote de coeurs entiers au repos. Trigkey,
// 25/12/2026 : le meme calcul de Nautile rend 16 000 ou 24 000 tours par seconde
// selon le voisin que le hasard lui a donne.

/// Battements de quantum ou le jumeau travaille, avant de partir ([`compte_serre`]).
pub const BATTEMENTS_SERRES: u32 = 5;
/// Le compte apres un battement. Il FUIT quand le jumeau dort, sans s'effacer : sur
/// une machine vivante, un voisin qui dort une milliseconde ne prouve rien. Un
/// jumeau occupe moins de la moitie du temps ne fait jamais partir personne.
pub fn compte_serre(avant: u32, jumeau_occupe: bool) -> u32 {
    if jumeau_occupe { avant.saturating_add(1).min(4 * BATTEMENTS_SERRES) } else { avant / 2 }
}

/// Un seul des deux doit partir : le balayage du quantum frappe les jumeaux au
/// meme battement, et deux departs ensemble peuvent finir sur un meme coeur. Le
/// second n'essaie que si le premier n'a pas pu (fil noyau, affinite).
pub fn battements_avant_depart(moi: usize, voisin: usize) -> u32 {
    if moi > voisin { BATTEMENTS_SERRES } else { 2 * BATTEMENTS_SERRES }
}

/// Repit entre deux migrations d'une meme tache : jamais de va-et-vient.
pub const REPIT_MIGRATION_NS: u64 = 200_000_000;

/// Le coeur physique ENTIEREMENT libre ou envoyer le calcul de `moi`, ou aucun.
///
/// `inactif(c)` : le coeur dort dans l'ordonnanceur ; `permis(c)` : l'affinite de
/// la tache l'y autorise. La recherche part du voisin suivant : deux coeurs qui
/// decident au meme instant ne visent pas la meme place.
pub fn coeur_physique_libre(
    moi: usize,
    en_ligne: usize,
    jumeau: impl Fn(usize) -> Option<usize>,
    inactif: impl Fn(usize) -> bool,
    permis: impl Fn(usize) -> bool,
) -> Option<usize> {
    let voisin = jumeau(moi)?;
    if inactif(voisin) {
        return None;
    }
    (1..en_ligne)
        .map(|pas| (moi + pas) % en_ligne)
        .find(|&c| c != voisin && permis(c) && inactif(c) && jumeau(c).map_or(true, &inactif))
}
