//! Les futex dont le mot porte le numero du fil qui les tient : la liste des
//! verrous « robustes » et les verrous PI.
//!
//! Le mot : numero du proprietaire (30 bits), `MORT` si le precedent est mort en
//! le tenant, `ATTENDU` si quelqu'un dort dessus -- alors le rendre passe par
//! le noyau.
//!
//! Aucune priorite n'est heritee : Bouchaud n'a pas de priorites temps reel. Un
//! verrou PI y est un verrou dont le noyau connait le proprietaire.

use super::{avec_processus, errno, fault_in_user_range, user_read_u64, user_write_u64};
use crate::kernel::sync::{wait_word_wait, WaitWordWake};
use crate::kernel::task;

const PROPRIETAIRE: u32 = 0x3FFF_FFFF;
const MORT: u32 = 1 << 30;
const ATTENDU: u32 = 1 << 31;

/// Taille de `struct robust_list_head`, seule admise.
const TETE: u64 = 24;
/// Une liste corrompue peut boucler : Linux s'arrete au meme nombre.
const VERROUS_MAX: usize = 2048;

fn modifie(mot: u64, f: impl Fn(u32) -> u32) -> Option<u32> {
    if mot % 4 != 0 || !fault_in_user_range(mot, 4, true) {
        return None;
    }
    avec_processus(|p| p.mm.lock().space.modifie_u32(mot, f))
}

pub fn sys_set_robust_list(tete: u64, taille: u64) -> i64 {
    if taille != TETE {
        return -errno::EINVAL;
    }
    task::current_exclusif().liste_robuste = tete;
    0
}

/// `get_robust_list(tid, tete, taille)`, pour soi-meme.
pub fn sys_get_robust_list(tid: i32, tete: u64, taille: u64) -> i64 {
    let fil = task::current();
    if tid != 0 && tid as u32 != fil.tid {
        return -errno::EPERM;
    }
    if user_write_u64(tete, fil.liste_robuste) && user_write_u64(taille, TETE) { 0 } else { -errno::EFAULT }
}

/// Le fil courant va mourir, ou changer de programme : chaque verrou robuste
/// qu'il tient encore est marque `MORT` et son suivant reveille. Sans cela, qui
/// l'attend dort pour toujours, et `EOWNERDEAD` n'est jamais rendu.
///
/// Un fil tue de l'exterieur (`SIGKILL`) meurt sans passer par ici.
pub fn libere_verrous_robustes() {
    let tete = core::mem::take(&mut task::current_exclusif().liste_robuste);
    if tete == 0 {
        return;
    }
    let (Some(premier), Some(decalage), Some(en_cours)) =
        (user_read_u64(tete), user_read_u64(tete.wrapping_add(8)), user_read_u64(tete.wrapping_add(16)))
    else {
        return;
    };
    // Bit 0 : verrou PI. L'adresse est celle du maillon, le mot est a cote.
    let mot = |maillon: u64| (maillon & !1).wrapping_add(decalage);
    let mut maillon = premier;
    for _ in 0..VERROUS_MAX {
        if maillon & !1 == tete {
            break;
        }
        // Lu avant de rendre le verrou : son nouveau proprietaire le remaille.
        let suivant = user_read_u64(maillon & !1);
        if maillon != en_cours && !rend_au_suivant(mot(maillon), false) {
            break;
        }
        let Some(suivant) = suivant else { break };
        maillon = suivant;
    }
    // Le fil est mort entre la prise (ou le rendu) du verrou et sa mise en liste.
    if en_cours & !1 != 0 {
        rend_au_suivant(mot(en_cours), en_cours & 1 == 0);
    }
}

/// Faux : l'adresse est inaccessible, la liste ne vaut plus rien.
fn rend_au_suivant(mot: u64, peut_etre_rendu: bool) -> bool {
    let moi = task::current().tid;
    let Some(avant) = modifie(mot, |v| if v & PROPRIETAIRE == moi { v & ATTENDU | MORT } else { v }) else {
        return false;
    };
    // Rendu, mais mort avant d'avoir reveille le suivant : le faire pour lui.
    if (avant & PROPRIETAIRE == moi && avant & ATTENDU != 0) || (peut_etre_rendu && avant == 0) {
        task::futex_wake(mot, 1);
    }
    true
}

/// `FUTEX_LOCK_PI` et `FUTEX_TRYLOCK_PI`. `echeance_ms` : horloge monotone.
pub fn prend_pi(mot: u64, echeance_ms: Option<u64>, essai: bool) -> i64 {
    let moi = task::current().tid;
    // A dormi : d'autres dorment peut-etre encore, le mot doit le dire.
    let mut a_dormi = false;
    let mut expire = false;
    loop {
        let marque = if a_dormi { ATTENDU } else { 0 };
        let Some(avant) = modifie(mot, |v| match v & PROPRIETAIRE {
            0 => v & (MORT | ATTENDU) | marque | moi,
            p if p == moi || essai || expire => v,
            _ => v | ATTENDU,
        }) else {
            return -errno::EFAULT;
        };
        let proprietaire = avant & PROPRIETAIRE;
        if proprietaire == 0 {
            return 0;
        }
        if proprietaire == moi {
            return -errno::EDEADLK;
        }
        if essai {
            return -errno::EAGAIN;
        }
        if expire {
            return -errno::ETIMEDOUT;
        }
        if !task::fil_vivant(proprietaire) {
            return -errno::ESRCH;
        }
        if task::condamnee_courante() {
            return -errno::EINTR;
        }
        let reste_ms = match echeance_ms {
            None => 0,
            Some(fin) => fin.saturating_sub(crate::kernel::timer::monotonic_ms()).max(1),
        };
        // Un delai ecoule au moment ou le verrou se rend a pu consommer le seul
        // reveil : un dernier essai, sinon les autres dormiraient pour toujours.
        expire = matches!(wait_word_wait(mot, avant | ATTENDU, reste_ms), WaitWordWake::Deadline);
        a_dormi = true;
    }
}

/// `FUTEX_UNLOCK_PI`.
pub fn rend_pi(mot: u64) -> i64 {
    let moi = task::current().tid;
    match modifie(mot, |v| if v & PROPRIETAIRE == moi { 0 } else { v }) {
        None => -errno::EFAULT,
        Some(avant) if avant & PROPRIETAIRE != moi => -errno::EPERM,
        Some(_) => {
            task::futex_wake(mot, 1);
            0
        }
    }
}
