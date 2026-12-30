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

pub const fn note<const N: usize>(texte: &str) -> Note<N> {
    let (o, mut contenu, mut i) = (texte.as_bytes(), [0; N], 0);
    while i < N {
        contenu[i] = o[i];
        i += 1;
    }
    Note { nom: 9, taille: N as u32, genre: 0x424F, proprietaire: *b"Bouchaud\0\0\0\0", contenu }
}

/// Declare l'application. Ce qui n'est pas annonce ici ne pourra pas meme etre
/// demande.
///
/// ```ignore
/// bo::application! {
///     nom: "Carnet", version: "1.0",
///     documents: oui, reseau: ["exemple.org:80"]
/// }
/// ```
#[macro_export]
macro_rules! application {
    (nom: $nom:literal, version: $version:literal $(, documents: $d:ident)? $(, cles: $c:ident)? $(, reseau: [$($r:literal),+ $(,)?])? $(,)?) => {
        $crate::application!(@note concat!("api=1.10\nnom=", $nom, "\nversion=", $version, "\n",
            $($crate::application!(@oui $d "acces=documents\n"),)? $($crate::application!(@oui $c "acces=cles\n"),)?
            $($("reseau=", $r, "\n",)+)?));
    };
    (@oui oui $t:literal) => { $t };
    (@note $texte:expr) => {
        const _: () = {
            const TEXTE: &str = $texte;
            #[used]
            #[link_section = ".note.bouchaud"]
            static NOTE: $crate::manifeste::Note<{ TEXTE.len() }> = $crate::manifeste::note(TEXTE);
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
        const TEXTE: &str = "api=1.10\nnom=Carnet\nversion=1.0\nacces=documents\nreseau=exemple.org:80\n";
        let n = super::note::<{ TEXTE.len() }>(TEXTE);
        // SAFETY : `Note` est `repr(C)`, sans bourrage avant la fin.
        let o = unsafe { std::slice::from_raw_parts((&n as *const super::Note<{ TEXTE.len() }>).cast::<u8>(), std::mem::size_of_val(&n)) };
        let m = natif::Manifeste::lit(natif::note(o).expect("note")).expect("manifeste");
        assert_eq!((m.nom.as_str(), m.api, m.documents, m.cles), ("Carnet", (1, 10), true, false));
        assert_eq!(m.reseau, ["exemple.org:80"]);
        use crate::abi::types::{ABI_MAJOR, ABI_MINOR};
        assert!(m.servie_par((ABI_MAJOR, ABI_MINOR)), "la macro demande une API que ce noyau n'a pas");
    }
}
