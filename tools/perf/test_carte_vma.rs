//! BOUCHAUD_CARTE_VMA_TRIEE_V1 / BOUCHAUD_CARTE_VMA_RANG_V1 : la carte triee
//! contre l'ANCIEN modele, transcrit tel quel (un `Vec` dans l'ordre
//! d'insertion, « la derniere region qui contient l'adresse fait foi »,
//! fragments remis a la place de leur region, ajouts a la fin).
//!
//! Toutes les operations legitimes de l'ancien modele sont jouees, dans un
//! ordre et avec des recouvrements ARBITRAIRES : overlays d'ordre non
//! croissant, regions incluses, chevauchements multiples, droits differents,
//! decoupages successifs, mprotect, munmap, MAP_FIXED, chargements ELF, et
//! fork (copie de la carte, puis evolution separee des deux copies).
//!   rustc --edition 2021 --test tools/perf/test_carte_vma.rs && ./test_carte_vma
extern crate alloc;
#[path = "../../src/kernel/memory/carte_vma.rs"]
mod carte_vma;
use carte_vma::{Carte, Intervalle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct R { id: u64, d: u64, f: u64, x: u64 }
impl Intervalle for R { fn debut(&self) -> u64 { self.d } fn fin(&self) -> u64 { self.f } }

// ---- l'ancien modele (src/kernel/memory/vma.rs avant la carte triee) ----
fn ref_trouve(v: &[R], a: u64) -> Option<R> { v.iter().rev().find(|r| r.d <= a && a < r.f).copied() }
/// Les regions recouvrantes, dans l'ordre d'insertion (ordre de composition).
fn ref_recouvre(v: &[R], d: u64, f: u64) -> Vec<R> { v.iter().filter(|r| r.d < f && d < r.f).copied().collect() }
fn coupe(r: R, d: u64, f: u64, out: &mut Vec<R>, milieu: Option<u64>, ids: &mut u64) {
    if !(r.d < f && d < r.f) { out.push(r); return; }
    if r.d < d { out.push(R { f: d, ..r }); }
    if let Some(x) = milieu {
        // vma::protege : identite neuve si les droits changent.
        let id = if x != r.x { *ids += 1; *ids } else { r.id };
        out.push(R { d: r.d.max(d), f: r.f.min(f), id, x });
    }
    if r.f > f { out.push(R { d: f, ..r }); }
}
fn ref_retire(v: &mut Vec<R>, d: u64, f: u64) { let mut n = vec![]; let mut i = 0; for r in v.iter().copied() { coupe(r, d, f, &mut n, None, &mut i) } *v = n; }
fn ref_couvre(v: &[R], d: u64, f: u64) -> bool {
    let mut s: Vec<(u64, u64)> = ref_recouvre(v, d, f).iter().map(|r| (r.d.max(d), r.f.min(f))).collect();
    s.sort(); let mut c = d;
    for (a, b) in s { if a > c { return false; } c = c.max(b); if c >= f { return true; } }
    false
}
fn ref_union(v: &[R]) -> u64 {
    let mut s: Vec<(u64, u64)> = v.iter().map(|r| (r.d, r.f)).collect(); s.sort();
    let (mut t, mut cur): (u64, Option<(u64, u64)>) = (0, None);
    for (a, b) in s { match cur { Some((x, y)) if a <= y => cur = Some((x, y.max(b))), Some((x, y)) => { t += y - x; cur = Some((a, b)) } None => cur = Some((a, b)) } }
    t + cur.map_or(0, |(x, y)| y - x)
}

// ---- les memes operations sur la carte (comme vma.rs les ecrit) ----
fn carte_retire(c: &mut Carte<R>, d: u64, f: u64) { let mut i = 0; c.reecrit(d, f, |r, out| coupe(r, d, f, out, None, &mut i)); }
fn carte_couvre(c: &Carte<R>, d: u64, f: u64) -> bool {
    let mut s: Vec<(u64, u64)> = c.recouvrantes(d, f).map(|r| (r.d.max(d), r.f.min(f))).collect();
    s.sort(); let mut cur = d;
    for (a, b) in s { if a > cur { return false; } cur = cur.max(b); if cur >= f { return true; } }
    false
}
fn carte_union(c: &Carte<R>) -> u64 {
    let mut it = c.iter(); let Some(p) = it.next() else { return 0 };
    let (mut t, mut a, mut b) = (0, p.d, p.f);
    for r in it { if r.d <= b { b = b.max(r.f) } else { t += b - a; a = r.d; b = r.f } }
    t + (b - a)
}

struct Alea(u64);
impl Alea { fn n(&mut self, m: u64) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 % m } }

/// Intervalles et droits : les identites neuves de mprotect sont donnees dans
/// l'ordre de parcours de chaque modele, on compare donc sans elles.
fn sans_id(r: R) -> (u64, u64, u64) { (r.d, r.f, r.x) }

fn verifie(c: &Carte<R>, v: &[R], a: &mut Alea) {
    assert!(c.coherente(), "representation incoherente");
    assert_eq!(c.len(), v.len());
    let mut cs: Vec<_> = c.iter().map(|&r| sans_id(r)).collect();
    let mut vs: Vec<_> = v.iter().map(|&r| sans_id(r)).collect();
    cs.sort(); vs.sort();
    assert_eq!(cs, vs, "ensemble des regions");
    assert_eq!(carte_union(c), ref_union(v), "octets virtuels");
    for _ in 0..48 {
        let x = a.n(0x240) * 0x80;
        assert_eq!(c.effective(x).map(sans_id), ref_trouve(v, x).map(sans_id), "effective {x:#x}");
        let (d, f) = (x, x + 0x80 * (1 + a.n(48)));
        // Ordre de composition des octets : exactement l'ordre d'insertion.
        let cr: Vec<_> = c.recouvrantes_par_rang(d, f).into_iter().map(sans_id).collect();
        let rr: Vec<_> = ref_recouvre(v, d, f).into_iter().map(sans_id).collect();
        assert_eq!(cr, rr, "recouvrantes par rang {d:#x}..{f:#x}");
        assert_eq!(c.chevauche(d, f), !rr.is_empty());
        assert_eq!(carte_couvre(c, d, f), ref_couvre(v, d, f), "couvre {d:#x}..{f:#x}");
        assert_eq!(c.fin_des_recouvrantes(d, f), ref_recouvre(v, d, f).iter().map(|r| r.f).max());
        // Une sous-carte (la fenetre copiee par la faute sur fichier) repond
        // comme la carte entiere sur sa fenetre.
        let e = c.extrait(d, f);
        assert!(e.coherente());
        for y in (d..f).step_by(0x80) {
            assert_eq!(e.effective(y), c.effective(y), "extrait effective {y:#x}");
            assert_eq!(e.recouvrantes_par_rang(y, y + 0x80), c.recouvrantes_par_rang(y, y + 0x80));
        }
        let (av, ap) = c.voisines(x);
        assert_eq!(av.map(|r| r.f), v.iter().filter(|r| r.f <= x).map(|r| r.f).max());
        assert_eq!(ap.map(|r| r.d), v.iter().filter(|r| r.d > x).map(|r| r.d).min());
    }
}

/// Un processus : la carte et le modele de reference, evoluant ensemble.
struct Esp { c: Carte<R>, v: Vec<R> }
impl Esp {
    fn new() -> Self { Esp { c: Carte::new(), v: Vec::new() } }
    fn overlay(&mut self, r: R) { self.v.push(r); self.c.insere(r); }
    fn map_fixed(&mut self, r: R) { ref_retire(&mut self.v, r.d, r.f); self.v.push(r); carte_retire(&mut self.c, r.d, r.f); self.c.insere(r); }
    fn munmap(&mut self, d: u64, f: u64) { ref_retire(&mut self.v, d, f); carte_retire(&mut self.c, d, f); }
    fn mprotect(&mut self, d: u64, f: u64, x: u64, ids: &mut u64) -> bool {
        // vma::protege refuse une plage non entierement couverte.
        let ok = ref_couvre(&self.v, d, f);
        assert_eq!(ok, carte_couvre(&self.c, d, f));
        if !ok { return false; }
        let mut i1 = *ids; let mut n = vec![];
        for r in self.v.iter().copied() { coupe(r, d, f, &mut n, Some(x), &mut i1) }
        self.v = n;
        let mut i2 = *ids;
        self.c.reecrit(d, f, |r, out| coupe(r, d, f, out, Some(x), &mut i2));
        *ids = i1.max(i2);
        true
    }
    /// Chargement ELF : PT_LOAD (ordre quelconque ici), chacun en overlay.
    fn elf(&mut self, a: &mut Alea, ids: &mut u64) {
        let mut base = a.n(0x100) * 0x100;
        for _ in 0..1 + a.n(5) {
            let f = base + 0x80 * (1 + a.n(30));
            *ids += 1;
            self.overlay(R { id: *ids, d: base, f, x: a.n(4) });
            // Suivant : souvent sur la page de bordure, parfois AVANT (ordre
            // non croissant), parfois inclus dans le precedent.
            base = match a.n(4) { 0 => f.saturating_sub(0x80 * a.n(3)), 1 => base.saturating_sub(0x80 * a.n(20)), 2 => base + 0x80 * a.n(4), _ => f + 0x80 * a.n(8) };
        }
    }
}

#[test]
fn differentiel_toutes_operations_ordre_arbitraire() {
    for graine in 1..=60u64 {
        let mut a = Alea(0x9E37_79B9_7F4A_7C15 ^ graine.wrapping_mul(0x1000_0001));
        let mut p = Esp::new();
        let mut ids = 0u64;
        p.elf(&mut a, &mut ids);
        let mut enfant: Option<Esp> = None;
        for pas in 0..1200 {
            let d = a.n(0x230) * 0x80;
            let f = d + 0x80 * (1 + a.n(40));
            let cible = if enfant.is_some() && a.n(2) == 0 { enfant.as_mut().unwrap() } else { &mut p };
            match a.n(10) {
                0 | 1 => { ids += 1; cible.map_fixed(R { id: ids, d, f, x: a.n(4) }); }
                2 | 3 => cible.munmap(d, f),
                4 | 5 | 6 => { cible.mprotect(d, f, a.n(4), &mut ids); }
                // Overlay arbitraire : avant, apres, inclus, englobant.
                7 => { ids += 1; cible.overlay(R { id: ids, d, f, x: a.n(4) }); }
                8 => cible.elf(&mut a, &mut ids),
                _ => {
                    // fork : la carte est copiee (rangs compris) ; ensuite
                    // parent et enfant evoluent separement (COW de la carte).
                    if enfant.is_none() && pas % 3 == 0 {
                        enfant = Some(Esp { c: p.c.clone(), v: p.v.clone() });
                    } else {
                        enfant = None; // exit de l'enfant
                    }
                }
            }
            verifie(&p.c, &p.v, &mut a);
            if let Some(e) = enfant.as_ref() { verifie(&e.c, &e.v, &mut a); }
        }
    }
}

#[test]
fn cas_diriges() {
    let r = |id, d, f, x| R { id, d, f, x };
    // Overlay insere dans l'ordre DECROISSANT : la plus recente fait foi,
    // meme si son debut est plus petit (la regle « plus grand debut » se
    // tromperait ici).
    let mut c = Carte::new();
    c.insere(r(1, 0x3000, 0x6000, 3));
    c.insere(r(2, 0x1000, 0x3800, 5));
    assert_eq!(c.effective(0x3400).unwrap().id, 2);
    assert_eq!(c.effective(0x4000).unwrap().id, 1);
    assert_eq!(c.recouvrantes_par_rang(0x3000, 0x4000).iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 2]);
    // Region incluse inseree AVANT l'englobante : l'englobante fait foi.
    let mut c = Carte::new();
    c.insere(r(1, 0x2000, 0x3000, 1));
    c.insere(r(2, 0x1000, 0x9000, 0));
    assert_eq!(c.effective(0x2800).unwrap().id, 2);
    // ... et APRES : l'incluse fait foi, l'englobante autour.
    let mut c = Carte::new();
    c.insere(r(1, 0x1000, 0x9000, 0));
    c.insere(r(2, 0x2000, 0x3000, 1));
    assert_eq!(c.effective(0x2800).unwrap().id, 2);
    assert_eq!(c.effective(0x5000).unwrap().id, 1);
    // Decoupages successifs de l'ancienne region : ses fragments gardent son
    // rang, la plus recente reste devant.
    let mut i = 0;
    c.reecrit(0x4000, 0x5000, |x, o| coupe(x, 0x4000, 0x5000, o, None, &mut i));
    c.reecrit(0x6000, 0x7000, |x, o| coupe(x, 0x6000, 0x7000, o, Some(7), &mut i));
    c.reecrit(0x2400, 0x2600, |x, o| coupe(x, 0x2400, 0x2600, o, Some(9), &mut i));
    assert!(c.coherente());
    assert_eq!(c.effective(0x2800).unwrap().id, 2);
    assert_eq!(c.effective(0x2500).unwrap().x, 9);
    assert_eq!(c.effective(0x4800), None);
    assert_eq!(c.effective(0x6800).unwrap().x, 7);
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
