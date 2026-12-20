//! BOUCHAUD_HDA_CHOIX_V1 : quelle broche d'un codec HDA doit recevoir le son.
//! Decision PURE, testee sur l'hote (`tools/audio/test_hda_choix.rs`).
//!
//! Une machine a souvent DEUX controleurs HDA : celui du GPU (HDMI) vient en
//! premier sur le bus, celui de la prise casque apres. Prendre « le premier »
//! revenait a ne jamais essayer la prise.

/// Ce qu'une broche dit d'elle-meme : sa configuration par defaut (verbe
/// F1Ch), ses capacites (parametre 0Ch) et la detection de prise (F09h).
#[derive(Clone, Copy)]
pub struct Broche {
    pub config: u32,
    pub capacites: u32,
    pub detection: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Genre {
    Ligne,
    HautParleur,
    Casque,
    /// HDMI, DisplayPort, S/PDIF : utilisable seulement quand l'affichage a
    /// ouvert sa voie audio, ce que la broche signale par une presence.
    Numerique,
    /// Entree, ou broche non cablee.
    Aucune,
}

pub fn genre(b: Broche) -> Genre {
    // Non cablee (bits 31:30 = 01), ou incapable de sortir (bit 4).
    if b.config >> 30 == 1 || b.capacites & (1 << 4) == 0 {
        return Genre::Aucune;
    }
    // HDMI (bit 7) ou DisplayPort (bit 24).
    if b.capacites & ((1 << 7) | (1 << 24)) != 0 {
        return Genre::Numerique;
    }
    match (b.config >> 20) & 0xF {
        0 => Genre::Ligne,
        1 => Genre::HautParleur,
        2 => Genre::Casque,
        4 | 5 => Genre::Numerique,
        _ => Genre::Aucune,
    }
}

/// La broche ne mesure-t-elle sa prise que sur demande (capacites, bit 1) ?
/// Sans le verbe 709h, elle repond « vide » quoi qu'il y ait de branche : sur
/// le Trigkey (ALC897), les ecouteurs restaient invisibles et le son partait
/// vers une prise vide.
pub fn detection_sur_demande(capacites: u32) -> bool {
    capacites & (1 << 2) != 0 && capacites & (1 << 1) != 0
}

/// Quelque chose est-il branche ? `None` si la broche ne sait pas le dire.
pub fn branchee(b: Broche) -> Option<bool> {
    // Capacite de detection (bit 2) ; un composant soude (connectivite 10) est
    // toujours la.
    if b.config >> 30 == 2 {
        return Some(true);
    }
    (b.capacites & (1 << 2) != 0).then_some(b.detection & (1 << 31) != 0)
}

/// Note d'une sortie utilisable (plus petite = meilleure), `None` sinon.
pub fn note(b: Broche) -> Option<u32> {
    // BOUCHAUD_HDMI_SORTIE_V1 : un casque ou une ligne REELLEMENT branche (0 a
    // 2) passe devant l'ecran ; l'ecran passe devant toute prise vide.
    if genre(b) == Genre::Numerique {
        return (branchee(b) == Some(true)).then_some(5);
    }
    let rang = match genre(b) {
        Genre::Casque => 0,
        Genre::HautParleur => 1,
        Genre::Ligne => 2,
        Genre::Numerique | Genre::Aucune => return None,
    };
    let presence = match branchee(b) {
        Some(true) => 0,
        None => 10,
        Some(false) => 20,
    };
    Some(presence + rang)
}

/// Choix local au codec. Une preference disparue rend la main au mode auto.
pub fn cible(sorties: &[(u8, Broche)], preference: Option<u8>) -> Option<u8> {
    sorties.iter().filter_map(|&(nid,b)| {
        let n = note(b)?;
        let force = preference == Some(nid) && branchee(b) != Some(false);
        Some((!force, n, nid))
    }).min().map(|(_,_,nid)| nid)
}
