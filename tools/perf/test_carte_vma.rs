//! BOUCHAUD_CARTE_VMA_TRIEE_V1 : la carte triee contre la recherche lineaire
//! de reference, sur des milliers d'operations aleatoires (mmap MAP_FIXED,
//! munmap, mprotect, overlays ELF croissants).
//!   rustc --edition 2021 --test tools/perf/test_carte_vma.rs && ./test_carte_vma
extern crate alloc;
#[path = "../../src/kernel/memory/carte_vma.rs"]
mod carte_vma;
use carte_vma::{Carte, Intervalle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct R { id: u64, d: u64, f: u64, x: u64 }
impl Intervalle for R { fn debut(&self) -> u64 { self.d } fn fin(&self) -> u64 { self.f } }

// Reference : l'ancien modele, ordre d'insertion, « la derniere fait foi ».
fn ref_trouve(v: &[R], a: u64) -> Option<R> { v.iter().rev().find(|r| r.d <= a && a < r.f).copied() }
fn ref_recouvre(v: &[R], d: u64, f: u64) -> Vec<R> { v.iter().filter(|r| r.d < f && d < r.f).copied().collect() }
fn coupe(r: R, d: u64, f: u64, out: &mut Vec<R>, milieu: Option<(u64, u64)>) {
    if !(r.d < f && d < r.f) { out.push(r); return; }
    if r.d < d { out.push(R { f: d, ..r }); }
    if let Some((id, x)) = milieu { out.push(R { d: r.d.max(d), f: r.f.min(f), id: if x != r.x { id } else { r.id }, x }); }
    if r.f > f { out.push(R { d: f, ..r }); }
}
fn ref_retire(v: &mut Vec<R>, d: u64, f: u64) { let mut n = vec![]; for r in v.iter().copied() { coupe(r, d, f, &mut n, None) } *v = n; }
fn ref_protege(v: &mut Vec<R>, d: u64, f: u64, id: u64, x: u64) { let mut n = vec![]; for r in v.iter().copied() { coupe(r, d, f, &mut n, Some((id, x))) } *v = n; }

struct Alea(u64);
impl Alea { fn n(&mut self, m: u64) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 % m } }

fn verifie(c: &Carte<R>, v: &[R], a: &mut Alea) {
    assert_eq!(c.len(), v.len());
    for _ in 0..64 {
        let x = a.n(0x200) * 0x100;
        assert_eq!(c.effective(x), ref_trouve(v, x), "effective {x:#x}");
        let (d, f) = (x, x + 0x100 * (1 + a.n(40)));
        let mut cr: Vec<R> = c.recouvrantes(d, f).collect();
        let mut rr = ref_recouvre(v, d, f);
        cr.sort_by_key(|r| (r.d, r.id, r.f)); rr.sort_by_key(|r| (r.d, r.id, r.f));
        assert_eq!(cr, rr, "recouvrantes {d:#x}..{f:#x}");
        assert_eq!(c.chevauche(d, f), !rr.is_empty());
        let (av, ap) = c.voisines(x);
        assert_eq!(av.map(|r| r.f), v.iter().filter(|r| r.f <= x).map(|r| r.f).max());
        assert_eq!(ap.map(|r| r.d), v.iter().filter(|r| r.d > x).map(|r| r.d).min());
    }
}

#[test]
fn differentiel_contre_la_reference() {
    for graine in 1..=40u64 {
        let mut a = Alea(0x9E37_79B9_7F4A_7C15 ^ graine);
        let mut c: Carte<R> = Carte::new();
        let mut v: Vec<R> = Vec::new();
        let mut id = 1u64;
        // Un « executable » : PT_LOAD croissants qui partagent une page de bordure.
        let mut base = 0x1000u64;
        for _ in 0..4 {
            let f = base + 0x100 * (1 + a.n(30));
            let r = R { id, d: base, f, x: a.n(3) }; id += 1;
            c.insere(r); v.push(r);
            base = f - 0x80; // chevauche la fin du precedent (overlay)
        }
        for _ in 0..1500 {
            let d = a.n(0x1F0) * 0x100;
            let f = d + 0x100 * (1 + a.n(24));
            match a.n(4) {
                0 | 1 => { // mmap MAP_FIXED : retire puis insere
                    let r = R { id, d, f, x: a.n(3) }; id += 1;
                    ref_retire(&mut v, d, f); v.push(r);
                    c.reecrit(d, f, |r, out| coupe(r, d, f, out, None)); c.insere(r);
                }
                2 => { ref_retire(&mut v, d, f); c.reecrit(d, f, |r, out| coupe(r, d, f, out, None)); }
                _ => {
                    let x = a.n(3); let nid = id; id += 1;
                    // L'identite neuve est donnee dans l'ordre de parcours de
                    // chaque modele : on compare donc les intervalles et droits.
                    ref_protege(&mut v, d, f, nid, x);
                    c.reecrit(d, f, |r, out| coupe(r, d, f, out, Some((nid, x))));
                }
            }
            verifie(&c, &v, &mut a);
        }
    }
}

#[test]
fn overlay_elf_la_page_partagee_suit_le_segment_suivant() {
    let mut c: Carte<R> = Carte::new();
    let text = R { id: 1, d: 0x1000, f: 0x3800, x: 5 };
    let data = R { id: 2, d: 0x3000, f: 0x6000, x: 3 };
    c.insere(text); c.insere(data);
    assert_eq!(c.effective(0x3400), Some(data));
    assert_eq!(c.effective(0x2fff), Some(text));
    assert_eq!(c.recouvrantes(0x3000, 0x4000).collect::<Vec<_>>(), vec![text, data]);
    // Un long segment avant une petite region incluse : la recherche remonte.
    let mut c: Carte<R> = Carte::new();
    let long = R { id: 1, d: 0x1000, f: 0x9000, x: 0 };
    let petit = R { id: 2, d: 0x2000, f: 0x3000, x: 1 };
    c.insere(long); c.insere(petit);
    assert_eq!(c.effective(0x5000), Some(long));
    assert_eq!(c.effective(0x2800), Some(petit));
}

#[test]
fn recherche_logarithmique_sur_4000_regions() {
    let mut c: Carte<R> = Carte::new();
    for i in 0..4000u64 { c.insere(R { id: i, d: i * 0x2000, f: i * 0x2000 + 0x1000, x: 0 }); }
    let t = std::time::Instant::now();
    let mut n = 0;
    for i in 0..400_000u64 { if c.effective((i % 4000) * 0x2000 + 0x800).is_some() { n += 1; } }
    assert_eq!(n, 400_000);
    let par = t.elapsed().as_nanos() / 400_000;
    eprintln!("effective : {par} ns par recherche sur 4000 regions");
}
