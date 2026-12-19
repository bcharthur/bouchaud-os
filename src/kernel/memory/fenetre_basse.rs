//! BOUCHAUD_FENETRE_BASSE_V1 -- les executables a adresse FIXE de Linux.
//!
//! Un `ET_EXEC` ordinaire est lie vers 0x20_0000 ou 0x40_0000 et ne peut pas
//! etre deplace. Le binaire officiel de Claude Code est de ceux-la depuis sa
//! version 2.1.113. Le creneau utilisateur principal commence a
//! 0x4000_0000_0000 ; l'entree PML4 numero zero restait au noyau.
//!
//! Sous UEFI, le chargeur place le noyau, sa pile et la vue physique AILLEURS :
//! l'entree zero ne contient plus que ses propres pages de passage, identitaires
//! et inutiles apres le demarrage. Un processus peut donc la posseder. Sous le
//! chargeur BIOS, le noyau VIT a 0x20_0000 : la fenetre reste fermee, et un tel
//! executable y est refuse comme avant.
//!
//! Regles :
//!   * jamais sous [`DEBUT`] : l'adresse nulle et son voisinage ne sont jamais
//!     projetables, par personne ;
//!   * une plage tient tout entiere dans UNE fenetre ;
//!   * W^X, COW et droits de page sont ceux du creneau principal.
//!
//! Module pur : `tools/memory/test_fenetre_basse.rs` le compile sur l'hote.

/// Premiere adresse projetable (Linux : `mmap_min_addr`, 64 Kio ; ici 1 Mio).
pub const DEBUT: u64 = 0x10_0000;
/// Fin (exclue) : l'entree PML4 zero, entiere.
pub const FIN: u64 = 1 << 39;

const PRESENTE: u64 = 1;
const GRANDE: u64 = 1 << 7;
const UTILISATEUR: u64 = 1 << 2;
const ADRESSE: u64 = 0x000F_FFFF_FFFF_F000;

/// Une plage `[debut, debut + octets)` est-elle entierement utilisateur ?
/// `haut` est le creneau principal `[debut, fin)`.
pub fn plage_utilisateur(debut: u64, octets: u64, basse: bool, haut: (u64, u64)) -> bool {
    let Some(dernier) = octets.checked_sub(1).and_then(|n| debut.checked_add(n)) else {
        return false;
    };
    (debut >= haut.0 && dernier < haut.1) || (basse && debut >= DEBUT && dernier < FIN)
}

/// L'entree zero du noyau ne porte-t-elle que des pages de passage ?
///
/// `table(phys)` rend une table de pages. Vrai seulement si chaque page
/// presente est une petite page superviseur projetee A SA PROPRE ADRESSE
/// physique : c'est ce que laisse le chargeur UEFI. Le noyau du chargeur BIOS,
/// projete a 0x20_0000 depuis une autre adresse physique, ou une grande page
/// quelconque, ferment la fenetre. Ne pas savoir ferme la fenetre.
pub fn seulement_de_passage<'a>(entree4: u64, table: &dyn Fn(u64) -> &'a [u64; 512]) -> bool {
    if entree4 & PRESENTE == 0 {
        return true;
    }
    for (i3, &e3) in table(entree4 & ADRESSE).iter().enumerate() {
        if e3 & PRESENTE == 0 { continue; }
        if e3 & GRANDE != 0 { return false; }
        for (i2, &e2) in table(e3 & ADRESSE).iter().enumerate() {
            if e2 & PRESENTE == 0 { continue; }
            if e2 & GRANDE != 0 { return false; }
            for (i1, &e1) in table(e2 & ADRESSE).iter().enumerate() {
                let virt = ((i3 as u64) << 30) | ((i2 as u64) << 21) | ((i1 as u64) << 12);
                if e1 & PRESENTE != 0 && (e1 & ADRESSE != virt || e1 & UTILISATEUR != 0) {
                    return false;
                }
            }
        }
    }
    true
}
