//! BOUCHAUD_DALLES_RENDUES_V1 : la reserve rangee par dalle contre un modele.
//!
//! Des dalles de taille et de lot varies sont decoupees dans une arene ; des
//! sequences pseudo-aleatoires de liberations (depots) et de rechargements
//! (retraits par lot) sont jouees, et apres chaque pas :
//!   * aucun bloc n'est servi deux fois, aucun bloc libre n'est perdu ;
//!   * le compte de la chaine egale la somme des listes ;
//!   * une dalle rendue avait TOUS ses blocs libres et aucun vivant ;
//!   * jamais plus de `garder` dalles entierement libres ne sont conservees.
//!   rustc --edition 2021 --test tools/perf/test_reserve_dalles.rs && ./test_reserve_dalles
#[path = "../../src/kernel/memory/reserve_dalles.rs"]
mod reserve_dalles;
use reserve_dalles::{Chaine, Depot, Fiche, Forme, Liens};
use std::collections::BTreeSet;

struct Arene { mots: Vec<usize>, base: usize }
impl Arene {
    fn neuve(octets: usize) -> Self {
        let mots = vec![0usize; octets / 8];
        let base = mots.as_ptr() as usize;
        Self { mots, base }
    }
}
struct L<'a>(&'a Arene);
impl Liens for L<'_> {
    unsafe fn lit(&self, bloc: usize) -> usize { self.0.mots[(bloc - self.0.base) / 8] }
    unsafe fn ecrit(&self, bloc: usize, v: usize) {
        let p = self.0.mots.as_ptr() as *mut usize;
        *p.add((bloc - self.0.base) / 8) = v;
    }
}

struct Alea(u64);
impl Alea { fn n(&mut self, m: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 % m as u64) as usize } }

fn joue(graine: u64, taille: usize, octets: usize, dalles: usize, garder: usize, lot: usize, pas: usize) {
    let arene = Arene::neuve(octets * dalles);
    let liens = L(&arene);
    let fiches: Vec<Fiche> = (0..dalles).map(|_| Fiche::neuve()).collect();
    let formes: Vec<Forme> = (0..dalles).map(|i| Forme { base: arene.base + i * octets, octets, taille }).collect();
    let chaine = Chaine::neuve();
    let total = octets / taille;
    // Toutes les dalles commencent entierement VIVANTES (servies).
    let mut vivants: Vec<BTreeSet<usize>> = formes.iter().map(|f| (0..total).map(|k| f.base + k * taille).collect()).collect();
    let mut libres: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); dalles];
    let mut rendues: Vec<bool> = vec![false; dalles];
    let indice = |b: usize| (b - arene.base) / octets;
    let mut a = Alea(graine);
    for _ in 0..pas {
        if a.n(3) != 0 {
            let candidates: Vec<usize> = (0..dalles).filter(|&d| !vivants[d].is_empty()).collect();
            if candidates.is_empty() { continue; }
            let d = candidates[a.n(candidates.len())];
            let b = *vivants[d].iter().nth(a.n(vivants[d].len())).unwrap();
            vivants[d].remove(&b);
            let r = unsafe { chaine.depose(&fiches, d, formes[d], b, vivants[d].len(), garder, &liens) };
            match r {
                Depot::Range => { libres[d].insert(b); }
                Depot::DalleARendre(base) => {
                    assert_eq!(base, formes[d].base);
                    libres[d].insert(b);
                    assert_eq!(libres[d].len(), total, "dalle rendue avec des blocs manquants");
                    assert!(vivants[d].is_empty());
                    libres[d].clear();
                    rendues[d] = true;
                }
                Depot::RefusVivants => panic!("refus sans vivants"),
            }
        } else if let Some((tete, compte, refuses)) = unsafe { chaine.retire(&fiches, lot, |i| formes[i], &liens) } {
            assert_eq!(refuses, 0);
            assert!(compte >= 1 && compte <= lot);
            let mut b = tete;
            let mut vus = 0;
            while b != 0 {
                let d = indice(b);
                assert!(!rendues[d], "bloc servi d'une dalle rendue");
                assert!(libres[d].remove(&b), "bloc servi deux fois ou inconnu");
                vivants[d].insert(b);
                vus += 1;
                b = unsafe { liens.lit(b) };
            }
            assert_eq!(vus, compte);
        }
        let somme: usize = libres.iter().map(|s| s.len()).sum();
        assert_eq!(chaine.blocs(), somme, "compte de la chaine");
        for d in 0..dalles { assert_eq!(fiches[d].libres(), libres[d].len()); }
        let pleines = (0..dalles).filter(|&d| libres[d].len() == total).count();
        assert!(pleines <= garder, "plus de dalles libres gardees que permis");
        assert_eq!(chaine.libres_gardees(), pleines);
        assert_eq!(chaine.dalles(), (0..dalles).filter(|&d| !libres[d].is_empty()).count());
    }
    // Tout liberer : il ne reste que `garder` dalles, le reste est rendu.
    for d in 0..dalles {
        let bs: Vec<usize> = vivants[d].iter().copied().collect();
        for b in bs {
            vivants[d].remove(&b);
            if let Depot::DalleARendre(_) = unsafe { chaine.depose(&fiches, d, formes[d], b, vivants[d].len(), garder, &liens) } {
                rendues[d] = true; libres[d].clear();
            } else { libres[d].insert(b); }
        }
    }
    let gardees = (0..dalles).filter(|&d| libres[d].len() == total).count();
    assert_eq!(gardees, garder.min(dalles));
    assert_eq!(chaine.blocs(), gardees * total);
}

#[test]
fn modele_classes_et_lots() {
    for (g, &(taille, octets)) in [(32usize, 4096usize), (64, 8192), (256, 32768), (1024, 131072)].iter().enumerate() {
        for garder in [0, 1, 2] {
            for lot in [1, 7, 128] {
                joue(0x9E37_79B9 + g as u64 * 31 + garder as u64 * 7 + lot as u64, taille, octets, 9, garder, lot, 20_000);
            }
        }
    }
}

#[test]
fn double_liberation_jamais_rendue() {
    let arene = Arene::neuve(4096);
    let liens = L(&arene);
    let fiches = [Fiche::neuve()];
    let forme = Forme { base: arene.base, octets: 4096, taille: 1024 };
    let chaine = Chaine::neuve();
    unsafe {
        // Trois blocs liberes, le premier deux fois : le compte atteint le
        // total alors qu'un bloc (le quatrieme) vit encore.
        for (k, b) in [0usize, 1, 2, 0].iter().enumerate() {
            let r = chaine.depose(&fiches, 0, forme, arene.base + b * 1024, if k < 3 { 3 - k } else { 1 }, 0, &liens);
            if k == 3 { assert_eq!(r, Depot::RefusVivants); } else { assert_eq!(r, Depot::Range); }
        }
    }
}

#[test]
fn lien_corrompu_abandonne_la_dalle_sans_la_rendre() {
    let arene = Arene::neuve(8192);
    let liens = L(&arene);
    let fiches = [Fiche::neuve(), Fiche::neuve()];
    let formes = [Forme { base: arene.base, octets: 4096, taille: 512 }, Forme { base: arene.base + 4096, octets: 4096, taille: 512 }];
    let chaine = Chaine::neuve();
    unsafe {
        for k in 0..3 { chaine.depose(&fiches, 0, formes[0], arene.base + k * 512, 8, 0, &liens); }
        chaine.depose(&fiches, 1, formes[1], arene.base + 4096, 7, 0, &liens);
        // Usage apres liberation : le lien du bloc de tete de la dalle 1 pointe dans la dalle 0.
        liens.ecrit(arene.base + 4096, arene.base + 512);
        // La dalle 1 n'a qu'un bloc : le lien n'est pas suivi (compte == libres).
        let (t, c, r) = chaine.retire(&fiches, 8, |i| formes[i], &liens).unwrap();
        assert_eq!((t, c, r), (arene.base + 4096, 1, 0));
        let (_, c, r) = chaine.retire(&fiches, 2, |i| formes[i], &liens).unwrap();
        assert_eq!((c, r), (2, 0));
        liens.ecrit(arene.base, 0xdead_0000);
        let reste = chaine.retire(&fiches, 8, |i| formes[i], &liens).unwrap();
        assert_eq!(reste.1, 1);
        assert_eq!(chaine.blocs(), 0);
    }
}
