// SPDX-License-Identifier: MIT OR Apache-2.0
//! Un appel au noyau : un numero de la table, ses arguments, sa reponse.

use alloc::string::String;
use alloc::vec::Vec;

use crate::paquet::{Lu, Paquet};

/// `NATIVE_BASE + 0xC7` (`kernel::native::abi::numbers::BUREAU`).
const BUREAU: i64 = 0x424f_00c7;

/// (numero, entree, longueur, sortie, place) -> octets de la reponse. Quand la place
/// manque, le noyau garde la reponse et rend `-(longueur)` : on la reprend.
fn syscall(numero: u64, entree: &[u8], sortie: &mut [u8]) -> i64 {
    let r: i64;
    // SAFETY : les deux tampons vivent pendant l'appel ; le noyau en relit les bornes.
    unsafe {
        std::arch::asm!("syscall", inlateout("rax") BUREAU => r, in("rdi") numero, in("rsi") entree.as_ptr(), in("rdx") entree.len(),
            in("r10") sortie.as_mut_ptr(), in("r8") sortie.len(), in("r9") 0u64, lateout("rcx") _, lateout("r11") _, options(nostack));
    }
    r
}

const REPRENDS: u64 = u16::MAX as u64;

thread_local!(static TAMPONS: core::cell::RefCell<(Vec<u8>, Vec<u8>)> = const { core::cell::RefCell::new((Vec::new(), Vec::new())) });

pub fn appelle<R: Paquet>(numero: u16, met: impl FnOnce(&mut Vec<u8>)) -> R {
    TAMPONS.with(|t| {
        let (entree, sortie) = &mut *t.borrow_mut();
        entree.clear();
        met(entree);
        if sortie.len() < 4096 { sortie.resize(4096, 0); }
        let mut n = syscall(numero as u64, entree, sortie);
        if n < -4096 {
            sortie.resize(-n as usize, 0);
            n = syscall(REPRENDS, &[], sortie);
        }
        // Une image envoyee au noyau ne reste pas ici.
        if entree.capacity() > 1 << 20 { *entree = Vec::new(); }
        let lu = usize::try_from(n).ok().and_then(|n| sortie.get(..n)).and_then(|o| R::lit(&mut Lu::neuf(o)));
        match lu {
            Some(r) => r,
            // Un noyau d'une autre version, ou le droit retire : il n'y a rien a en tirer.
            None => { eprintln!("bureau: appel {numero} refuse ({n})"); std::process::exit(4) }
        }
    })
}

pub fn journal(a: core::fmt::Arguments) {
    let mut t = String::new();
    let _ = core::fmt::write(&mut t, a);
    ecrit_journal(t);
}

include!("../../commun/bureau_types.rs");

macro_rules! appels {
    ($($nom:ident($($a:ident: $t:ty),* $(,)?) -> $r:ty = $e:expr;)*) => {
        #[repr(u16)]
        enum Numero { $($nom),* }
        $(pub fn $nom($($a: $t),*) -> $r { appelle(Numero::$nom as u16, |_s| { $(Paquet::met(&$a, _s);)* }) })*
    };
}
include!("../../commun/bureau_table.rs");
