//! Resolution des liens symboliques.
//!     rustc --edition 2021 --test tools/fs/test_liens.rs -o /tmp/tl && /tmp/tl
extern crate alloc;
#[path = "../../src/fs/liens.rs"]
mod liens;
use liens::{suit, Boucle, Vue};

/// `(parent, nom, cible)` ; le noeud 0 est la racine.
#[derive(Default)]
struct Arbre(Vec<(usize, String, Option<String>)>);
impl Vue for Arbre {
    fn enfant(&self, parent: usize, nom: &str) -> Option<usize> {
        self.0.iter().position(|n| n.0 == parent && n.1 == nom).map(|i| i + 1)
    }
    fn cible(&self, noeud: usize) -> Option<&str> {
        self.0.get(noeud.checked_sub(1)?)?.2.as_deref()
    }
}
fn arbre(entrees: &[&str]) -> Arbre {
    let mut a = Arbre::default();
    for e in entrees {
        let (chemin, cible) = e.split_once(" -> ").map_or((*e, None), |(c, l)| (c, Some(l.to_string())));
        let mut p = 0;
        let morceaux: Vec<_> = chemin.split('/').filter(|m| !m.is_empty()).collect();
        for (i, m) in morceaux.iter().enumerate() {
            p = a.enfant(p, m).unwrap_or_else(|| {
                a.0.push((p, m.to_string(), cible.clone().filter(|_| i + 1 == morceaux.len())));
                a.0.len()
            });
        }
    }
    a
}
fn va(a: &Arbre, c: &str, fin: bool) -> String { suit(a, c, fin).unwrap().unwrap_or_else(|| format!("={c}")) }

#[test]
fn chemins_suivis() {
    let a = arbre(&["/usr/lib/libz.so.1.3", "/usr/lib/libz.so -> libz.so.1.3", "/lib -> usr/lib", "/opt/app/bin/x",
        "/opt/courant -> /opt/app", "/persist/secret", "/tmp/s -> /persist/secret", "/tmp/haut -> ../persist", "/tmp/vide -> /absent/la",
        "/tmp/dev -> /dev/fb0", "/tmp/racine -> /", "/a/b/c", "/tmp/l -> /a/b"]);
    for (c, fin, attendu) in [
        ("/usr/lib/libz.so.1.3", true, "=/usr/lib/libz.so.1.3"), ("/lib/libz.so", true, "/usr/lib/libz.so.1.3"),
        ("/lib/libz.so", false, "/usr/lib/libz.so"), ("/lib", false, "=/lib"), ("/lib/", false, "/usr/lib"),
        ("/opt/courant/bin/../bin/x", true, "/opt/app/bin/x"), ("/tmp/s", true, "/persist/secret"),
        ("/tmp/haut/secret", true, "/persist/secret"), ("/tmp/vide/x", true, "/absent/la/x"), ("/tmp/dev", true, "/dev/fb0"),
        ("/tmp/racine/a", true, "/a"), ("/tmp/racine", true, "/"), ("/proc/self/maps", true, "=/proc/self/maps"),
        // `..` part de la CIBLE du lien, pas de son nom.
        ("/tmp/l/../b/c", true, "/a/b/c"), ("/tmp/l/..", true, "/a"), ("/../a/./b", true, "/a/b"), ("/", true, "=/"),
    ] {
        assert_eq!(va(&a, c, fin), attendu, "{c} fin={fin}");
    }
}

#[test]
fn boucles_refusees() {
    let a = arbre(&["/x -> /y", "/y -> /x", "/moi -> moi", "/d/e -> ../d/e/f"]);
    for c in ["/x", "/moi", "/moi/z", "/d/e"] {
        assert_eq!(suit(&a, c, true), Err(Boucle), "{c}");
    }
    assert_eq!(suit(&a, "/x", false), Ok(None));
    // Une longue chaine finie passe jusqu'a la limite, pas au-dela.
    let chaine: Vec<String> = (0..41).map(|i| format!("/c{i} -> c{}", i + 1)).collect();
    let a = arbre(&chaine.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    assert_eq!(va(&a, "/c1", true), "/c41");
    assert_eq!(suit(&a, "/c0", true), Err(Boucle));
}

/// Le resultat ne traverse plus aucun lien, quel que soit l'arbre.
#[test]
fn resultat_sans_lien() {
    let mut g = 0x9e37_79b9u32;
    let mut alea = |n: u32| { g ^= g << 13; g ^= g >> 17; g ^= g << 5; g % n };
    for _ in 0..20_000 {
        let mut a = Arbre::default();
        let chemin = |alea: &mut dyn FnMut(u32) -> u32| {
            let mut c = String::new();
            for i in 0..1 + alea(4) { if i > 0 || alea(2) == 0 { c.push('/'); } c.push_str(["a", "b", "c", "..", "."][alea(5) as usize]); }
            c
        };
        for _ in 0..6 {
            let (p, n) = (alea(a.0.len() as u32 + 1) as usize, ["a", "b", "c"][alea(3) as usize]);
            if a.enfant(p, n).is_none() && a.cible(p).is_none() {
                let cible = (alea(2) == 0).then(|| chemin(&mut alea));
                a.0.push((p, n.into(), cible));
            }
        }
        let c = format!("/{}", chemin(&mut alea));
        if let Ok(Some(r)) = suit(&a, &c, true) {
            assert!(r.starts_with('/') && !r.contains("//") && r.split('/').all(|m| m != ".." && m != "."), "{c} {r}");
            assert_eq!(suit(&a, &r, true), Ok(None), "{c} {r}");
        }
    }
}
