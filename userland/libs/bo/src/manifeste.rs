//! Le manifeste d'une application native, dans son executable : le fichier
//! suffit a l'installer, et ce qu'il annonce ne peut pas s'en separer.

/// La note ELF que lit le noyau (`security/natif.rs`).
#[repr(C, align(4))]
pub struct Note<const N: usize> {
    nom: u32,
    taille: u32,
    genre: u32,
    proprietaire: [u8; 12],
    contenu: [u8; N],
}

pub const MANIFESTE: u32 = 0x424F;
pub const ICONE: u32 = 0x4249;

pub const fn note<const N: usize>(genre: u32, o: &[u8]) -> Note<N> {
    let (mut contenu, mut i) = ([0; N], 0);
    while i < N {
        contenu[i] = o[i];
        i += 1;
    }
    Note { nom: 9, taille: N as u32, genre, proprietaire: *b"Bouchaud\0\0\0\0", contenu }
}

/// Declare l'application. Ce qui n'est pas annonce ici ne pourra pas meme etre
/// demande. L'icone : 64 pixels de cote, RVBA, sans en-tete. `api` : la plus
/// ancienne version du systeme qui suffit ; 1.11 si elle n'est pas dite.
/// `recoit` : ce que d'autres applications peuvent lui envoyer (1.13).
/// `ecoute` : le port ouvert aux appareils du reseau local (1.14).
/// `maj` : l'adresse https de la derniere version ; le systeme l'installe (1.15).
///
/// ```ignore
/// bo::application! {
///     nom: "Carnet", version: "1.0",
///     documents: oui, reseau: ["exemple.org:80"], icone: "../icone.rgba"
/// }
/// ```
#[macro_export]
macro_rules! application {
    (nom: $nom:literal, version: $version:literal $(, api: $api:literal)? $(, documents: $d:ident)? $(, cles: $c:ident)? $(, reseau: [$($r:literal),+ $(,)?])? $(, recoit: [$($g:literal),+ $(,)?])? $(, ecoute: $e:literal)? $(, maj: $m:literal)? $(, icone: $i:literal)? $(,)?) => {
        $crate::application!(@note concat!("api=", $crate::application!(@api $($api)?), "\nnom=", $nom, "\nversion=", $version, "\n",
            $($crate::application!(@oui $d "acces=documents\n"),)? $($crate::application!(@oui $c "acces=cles\n"),)?
            $($("reseau=", $r, "\n",)+)? $($("recoit=", $g, "\n",)+)? $("ecoute=", $e, "\n",)? $("maj=", $m, "\n",)?));
        $($crate::application!(@icone $i);)?
    };
    (@icone $i:literal) => {
        const _: () = {
            #[used]
            #[link_section = ".note.bouchaud"]
            static ICONE: $crate::manifeste::Note<{ 64 * 64 * 4 }> =
                $crate::manifeste::note($crate::manifeste::ICONE, include_bytes!($i) as &[u8; 64 * 64 * 4]);
        };
    };
    (@api) => { "1.11" };
    (@api $a:literal) => { $a };
    (@oui oui $t:literal) => { $t };
    (@note $texte:expr) => {
        const _: () = {
            const TEXTE: &str = $texte;
            #[used]
            #[link_section = ".note.bouchaud"]
            static NOTE: $crate::manifeste::Note<{ TEXTE.len() }> =
                $crate::manifeste::note($crate::manifeste::MANIFESTE, TEXTE.as_bytes());
        };
    };
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../../../src/kernel/security/natif.rs"]
mod natif;

#[cfg(test)]
mod tests {
    use super::natif;

    /// L'exemple de la documentation, lu par le code du noyau.
    #[test]
    fn le_noyau_lit_ce_que_la_macro_ecrit() {
        const TEXTE: &str = "api=1.11\nnom=Carnet\nversion=1.0\nacces=documents\nreseau=exemple.org:80\n";
        let n = super::note::<{ TEXTE.len() }>(super::MANIFESTE, TEXTE.as_bytes());
        // SAFETY : `Note` est `repr(C)`, sans bourrage avant la fin.
        let o = unsafe { std::slice::from_raw_parts((&n as *const super::Note<{ TEXTE.len() }>).cast::<u8>(), std::mem::size_of_val(&n)) };
        let m = natif::Manifeste::lit(natif::note(o, natif::NOTE_GENRE).expect("note")).expect("manifeste");
        assert_eq!((m.nom.as_str(), m.api, m.documents, m.cles), ("Carnet", (1, 11), true, false));
        assert_eq!(m.reseau, ["exemple.org:80"]);
        assert_eq!((super::MANIFESTE, super::ICONE), (natif::NOTE_GENRE, natif::NOTE_ICONE));
        use crate::abi::types::{ABI_MAJOR, ABI_MINOR};
        assert!(m.servie_par((ABI_MAJOR, ABI_MINOR)), "la macro demande une API que ce noyau n'a pas");
    }
}
