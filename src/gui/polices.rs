//! Manifeste des polices : la seule source de verite.
//!
//! # Pourquoi il existe
//!
//! Trois endroits decrivaient les polices, et ils se contredisaient :
//!
//!   * `src/assets/fonts/` contenait QUATRE fichiers ;
//!   * `kernel::sysroot` en installait TROIS -- `DejaVuSansMono-Bold.ttf`
//!     etait embarque dans le binaire et n'arrivait jamais dans le systeme de
//!     fichiers ;
//!   * la configuration fontconfig du portage Ladybird designait une famille
//!     « DejaVu Serif » dont aucun fichier n'existe.
//!
//! Aucune de ces contradictions ne produit d'erreur. Elles produisent du texte
//! qui tombe silencieusement sur une autre police -- c'est-a-dire exactement le
//! genre de defaut qu'on met des mois a remarquer et cinq minutes a corriger
//! quand on sait ou regarder.
//!
//! Le manifeste ci-dessous est lu par l'installation ET par
//! `tools/gui/verifie-polices.py`, qui refuse qu'un fichier existe sans etre
//! declare, ou l'inverse.

use alloc::borrow::Cow;
use alloc::vec::Vec;

/// Graisse d'une police. Deux suffisent aujourd'hui ; en ajouter une demande
/// d'ajouter le fichier, pas seulement la valeur.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Graisse {
    Normale,
    Grasse,
}

/// A quoi sert une famille, du point de vue de celui qui dessine.
///
/// Le role est ce que demande un widget ; la famille est ce que le systeme a.
/// Les separer permet de changer de police sans toucher au code de rendu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Famille {
    /// Le texte du bureau : la police de l'interface.
    Interface,
    /// Texte de contenu, et ce que l'interface n'a pas (fleches, symboles).
    Sans,
    /// Chasse fixe : terminal, code, colonnes alignees.
    Mono,
}

/// Une police reellement police_brute ET installee.
pub struct Police {
    pub famille: Famille,
    pub graisse: Graisse,
    /// Nom du fichier dans `/usr/share/fonts/truetype/dejavu`.
    pub fichier: &'static str,
    pub octets: Octets,
}

/// Ce que le noyau porte d'une police. `Compresses` : DEFLATE, fait par
/// `build.rs` (BOUCHAUD_POLICES_COMPRESSEES_V1).
#[derive(Clone, Copy)]
pub enum Octets {
    Bruts(&'static [u8]),
    Compresses(&'static [u8]),
    /// `/bin/bureau` lit celles que le noyau a deposees.
    #[cfg(bureau_ring3)]
    Deposees,
}

#[cfg(not(bureau_ring3))]
macro_rules! police_brute { ($f:literal) => { Octets::Bruts(include_bytes!($f)) }; }
#[cfg(not(bureau_ring3))]
macro_rules! police_comprimee { ($f:literal) => { Octets::Compresses(include_bytes!(concat!(env!("OUT_DIR"), $f))) }; }
#[cfg(not(bureau_ring3))]
macro_rules! base { () => { Octets::Bruts(crate::gui::font::FONT_DATA) }; }
#[cfg(bureau_ring3)]
macro_rules! police_brute { ($f:literal) => { Octets::Deposees }; }
#[cfg(bureau_ring3)]
macro_rules! police_comprimee { ($f:literal) => { Octets::Deposees }; }
#[cfg(bureau_ring3)]
macro_rules! base { () => { Octets::Deposees }; }

impl Police {
    /// Le fichier de police. Vide, et dit au journal, s'il ne se decode pas.
    pub fn fichier_complet(&self) -> Cow<'static, [u8]> {
        match self.octets {
            Octets::Bruts(o) => Cow::Borrowed(o),
            #[cfg(bureau_ring3)]
            Octets::Deposees => Cow::Owned(deposee(self.fichier)),
            Octets::Compresses(o) => Cow::Owned(crate::net::encoding::inflate::inflate(o, 4 << 20).unwrap_or_else(|_| {
                crate::serial_println!("BOUCHAUD_POLICE_ILLISIBLE fichier={}", self.fichier);
                Vec::new()
            })),
        }
    }
}

#[cfg(bureau_ring3)]
pub fn deposee(fichier: &str) -> Vec<u8> {
    crate::appel::contenu(alloc::format!("{REPERTOIRE}/{fichier}"), 0, usize::MAX).unwrap_or_else(|| {
        crate::serial_println!("BOUCHAUD_POLICE_ILLISIBLE fichier={}", fichier);
        Vec::new()
    })
}

/// Les polices du systeme. Ajouter une ligne suppose d'ajouter le fichier :
/// `include_bytes!` refuse de compiler sinon, et la barriere refuse un fichier
/// qui ne serait pas declare ici.
pub fn manifeste() -> [Police; 6] {
    [
        Police {
            famille: Famille::Interface,
            graisse: Graisse::Normale,
            fichier: "Selawik.ttf",
            octets: police_brute!("../assets/fonts/Selawik.ttf"),
        },
        Police {
            famille: Famille::Interface,
            graisse: Graisse::Grasse,
            fichier: "Selawik-Semibold.ttf",
            octets: police_brute!("../assets/fonts/Selawik-Semibold.ttf"),
        },
        Police {
            famille: Famille::Sans,
            graisse: Graisse::Normale,
            fichier: "DejaVuSans.ttf",
            octets: base!(),
        },
        Police {
            famille: Famille::Sans,
            graisse: Graisse::Grasse,
            fichier: "DejaVuSans-Bold.ttf",
            octets: police_comprimee!("/DejaVuSans-Bold.ttf.deflate"),
        },
        Police {
            famille: Famille::Mono,
            graisse: Graisse::Normale,
            fichier: "DejaVuSansMono.ttf",
            octets: police_comprimee!("/DejaVuSansMono.ttf.deflate"),
        },
        Police {
            famille: Famille::Mono,
            graisse: Graisse::Grasse,
            fichier: "DejaVuSansMono-Bold.ttf",
            octets: police_comprimee!("/DejaVuSansMono-Bold.ttf.deflate"),
        },
    ]
}

/// Repertoire d'installation, tel que fontconfig et Ladybird le cherchent.
pub const REPERTOIRE: &str = "/usr/share/fonts/truetype/dejavu";

/// Familles fontconfig reellement servies par ce manifeste.
///
/// Sert a la barriere : une configuration qui prefere une famille absente
/// n'echoue pas, elle tombe en silence sur la suivante. Autant le dire.
pub const FAMILLES_FOURNIES: [&str; 4] = ["DejaVu Sans", "DejaVu Sans Mono", "Selawik", "Selawik Semibold"];
