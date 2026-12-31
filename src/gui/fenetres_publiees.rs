//! La liste des fenetres ouvertes, publiee pour les applications ring 3.
//!
//! Le gestionnaire de fenetres est le seul a connaitre les fenetres. Le
//! Gestionnaire de taches (ring 3) les lit dans `/proc/bouchaud/fenetres` :
//! un instantane texte, refait au plus deux fois par seconde par le fil du
//! bureau, relu tel quel a l'ouverture du fichier. Aucun verrou du bureau
//! n'est tenu par le lecteur.
//!
//! Format, une ligne par fenetre, de bas en haut de la pile :
//! `FENETRE id=<n> pid=<pid|-> etat=<ouverte|reduite> titre=<texte>`
//! `pid=-` : fenetre integree au bureau (ring 0), sans processus propre.

use crate::gui::window::Win;
use crate::kernel::sync::SpinLock;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

const PERIODE_NS: u64 = 500_000_000;

static INSTANTANE: SpinLock<Vec<u8>> = SpinLock::new(Vec::new());
/// Quand, et combien de fenetres.
static DERNIERE: SpinLock<(u64, usize)> = SpinLock::new((0, 0));

/// Une ligne par fenetre. Le titre vient d'un client : retours a la ligne et
/// tabulations deviennent des espaces, pour qu'il ne puisse pas forger une
/// seconde ligne.
fn formate<'a>(fenetres: impl Iterator<Item = (u64, Option<u32>, bool, &'a str)>) -> String {
    let mut sortie = String::new();
    for (id, pid, reduite, titre) in fenetres {
        let _ = write!(sortie, "FENETRE id={id} pid=");
        match pid {
            Some(pid) => { let _ = write!(sortie, "{pid}"); }
            None => sortie.push('-'),
        }
        let _ = write!(sortie, " etat={} titre=", if reduite { "reduite" } else { "ouverte" });
        for c in titre.chars() {
            sortie.push(if c.is_control() { ' ' } else { c });
        }
        sortie.push('\n');
    }
    sortie
}

/// Rafraichit l'instantane s'il a plus d'une demi-seconde, ou si une fenetre vient
/// de s'ouvrir ou de se fermer.
pub(crate) fn publie(wins: &[Win]) {
    let maintenant = crate::kernel::timer::monotonic_ns();
    {
        let mut derniere = DERNIERE.lock();
        if maintenant.saturating_sub(derniere.0) < PERIODE_NS && derniere.1 == wins.len() {
            return;
        }
        *derniere = (maintenant, wins.len());
    }
    let texte = formate(wins.iter().map(|w| {
        (w.window.id.get(), w.app.client().map(|c| c.pid), w.min, w.window.title.as_str())
    }));
    #[cfg(bureau_ring3)]
    crate::appel::bureau_vu(crate::relais::vu());
    #[cfg(bureau_ring3)]
    crate::appel::fenetres(texte, wins.iter().filter_map(|w| Some((w.app.client()?.pid, crate::appel::Place {
        titre: w.window.title.clone(), x: w.window.x, y: w.window.y, l: w.window.w, h: w.window.h, reduite: w.min,
    }))).collect());
    #[cfg(not(bureau_ring3))]
    recoit(texte);
}

/// L'instantane, du bureau quel qu'il soit.
#[cfg(not(bureau_ring3))]
pub(crate) fn recoit(texte: String) { *INSTANTANE.lock() = texte.into_bytes(); }

/// Le titre de la fenetre qui recoit le clavier, a une demi-seconde pres : la
/// plus haute qui ne soit pas reduite. Le banc le verifie avant de taper.
pub(crate) fn titre_actif() -> Option<String> {
    let octets = INSTANTANE.lock().clone();
    let texte = core::str::from_utf8(&octets).ok()?;
    texte.lines().rev().find_map(|l| l.split_once(" etat=ouverte titre=")).map(|(_, titre)| String::from(titre))
}

/// Le contenu de `/proc/bouchaud/fenetres`.
pub(crate) fn instantane() -> Vec<u8> {
    INSTANTANE.lock().clone()
}
