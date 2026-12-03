//! BOUCHAUD_PERF_VMA_FENETRE_V1 -- `trouve` sur `recouvrant(fenetre)` rend,
//! pour chaque page de la fenetre, exactement ce que rend `trouve` sur toutes
//! les regions, chevauchements et ordre d'insertion compris.
//!   rustc --edition 2021 --test -A dead_code -A unexpected_cfgs tools/perf/test_vma_fenetre.rs
extern crate alloc;

pub mod kernel {
    pub mod vmm {
        pub const PAGE_SIZE: u64 = 4096;
        pub const PTE_PRESENT: u64 = 1;
        pub const PTE_WRITE: u64 = 2;
        pub const PTE_USER: u64 = 4;
        pub const PTE_WRITE_THROUGH: u64 = 8;
        pub const PTE_NO_CACHE: u64 = 16;
        pub const PTE_NO_EXEC: u64 = 1 << 63;
    }
    pub use crate::vma_source as vma;
}

#[path = "../../src/kernel/memory/vma.rs"]
pub mod vma_source;

use kernel::vma::{effective_et_recouvrantes, recouvrant, trouve, Backing, Vma};

const P: u64 = 4096;

#[test]
fn le_sous_ensemble_de_la_fenetre_rend_la_meme_region_que_toute_la_liste() {
    let mut graine: u64 = 0x9e3779b97f4a7c15;
    let mut alea = |borne: u64| { graine ^= graine << 13; graine ^= graine >> 7; graine ^= graine << 17; graine % borne };
    let mut regions = Vec::new();
    for id in 1..=3000u64 {
        // Beaucoup de petites regions, des chevauchements (bordures ELF), des trous.
        let debut = alea(40_000) * P;
        let fin = debut + (1 + alea(48)) * P;
        regions.push(Vma { id, debut, fin, drapeaux: alea(8), backing: Backing::Zero });
    }
    let mut pages = 0;
    for _ in 0..4000 {
        let courante = alea(40_100) * P;
        let fenetre = 1 + alea(32);
        let debut = courante + P;
        let fin = courante + (fenetre + 1) * P;
        let proches = recouvrant(&regions, debut, fin);
        for n in 1..=fenetre {
            let page = courante + n * P;
            assert_eq!(trouve(&proches, page), trouve(&regions, page), "page {page:#x}");
            pages += 1;
        }
    }
    assert!(pages > 10_000);
}

#[test]
fn un_seul_parcours_rend_trouve_et_le_filtre_de_recouvrement() {
    let mut graine: u64 = 0x2545f4914f6cdd1d;
    let mut alea = |borne: u64| { graine ^= graine << 13; graine ^= graine >> 7; graine ^= graine << 17; graine % borne };
    let mut regions = Vec::new();
    for id in 1..=2000u64 {
        // Bornes non alignees aussi : overlays ELF partageant une page.
        let debut = alea(20_000) * P + if alea(4) == 0 { alea(P) } else { 0 };
        let fin = debut + 1 + alea(40 * P);
        regions.push(Vma { id, debut, fin, drapeaux: alea(8), backing: Backing::Zero });
    }
    for _ in 0..20_000 {
        let page = alea(20_100) * P;
        let fin = page + P;
        let attendu = trouve(&regions, page).map(|effective| {
            (effective, regions.iter().filter(|r| r.chevauche(page, fin)).copied().collect::<Vec<_>>())
        });
        assert_eq!(effective_et_recouvrantes(&regions, page, fin), attendu, "page {page:#x}");
    }
}

#[test]
fn la_plus_recente_fait_toujours_foi() {
    let z = Backing::Zero;
    let regions = [
        Vma { id: 1, debut: 0, fin: 10 * P, drapeaux: 1, backing: z },
        Vma { id: 2, debut: 4 * P, fin: 5 * P, drapeaux: 2, backing: z },
        Vma { id: 3, debut: 50 * P, fin: 60 * P, drapeaux: 3, backing: z },
    ];
    let proches = recouvrant(&regions, 3 * P, 6 * P);
    assert_eq!(proches.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(trouve(&proches, 4 * P).unwrap().id, 2);
    assert_eq!(trouve(&proches, 5 * P).unwrap().id, 1);
    let (effective, parts) = effective_et_recouvrantes(&regions, 4 * P, 5 * P).unwrap();
    assert_eq!((effective.id, parts.len()), (2, 2));
    assert!(effective_et_recouvrantes(&regions, 20 * P, 21 * P).is_none());
}
