//! BOUCHAUD_USB_VERROU_PAR_CONTROLEUR_V1 -- la cellule du noyau, sur l'hote.
extern crate alloc;
#[path = "../../src/drivers/usb/cellule_controleur.rs"]
mod cellule;
use cellule::{toutes, Cellule};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[test]
fn exclusive_puis_rendue() {
    let c = Cellule::new(5u32);
    let mut g = c.essaie().expect("libre");
    *g += 1;
    assert!(c.essaie().is_none(), "deja tenue");
    assert!(c.occupee());
    drop(g);
    assert_eq!(*c.essaie().unwrap(), 6);
}

#[test]
fn deux_cellules_tenues_ensemble() {
    let a = Cellule::new(1u8);
    let b = Cellule::new(2u8);
    let ga = a.essaie().unwrap();
    let gb = b.essaie().expect("une autre cellule reste libre");
    assert_eq!((*ga, *gb), (1, 2));
}

#[test]
fn toutes_ou_aucune() {
    let v = vec![Cellule::new(0), Cellule::new(1), Cellule::new(2)];
    let tenue = v[1].essaie().unwrap();
    assert!(toutes(&v).is_none());
    assert!(!v[0].occupee() && !v[2].occupee(), "rendu ce qui etait pris");
    drop(tenue);
    let g = toutes(&v).unwrap();
    assert_eq!(g.len(), 3);
}

#[test]
fn concurrence_sans_perte() {
    // 8 fils, 20 000 increments chacun, par essai : aucun increment perdu,
    // jamais deux detenteurs a la fois.
    let c = Arc::new(Cellule::new(0u64));
    let dedans = Arc::new(AtomicUsize::new(0));
    let mut fils = vec![];
    for _ in 0..8 {
        let (c, dedans) = (c.clone(), dedans.clone());
        fils.push(std::thread::spawn(move || {
            let mut faits = 0;
            while faits < 20_000 {
                if let Some(mut g) = c.essaie() {
                    assert_eq!(dedans.fetch_add(1, Ordering::SeqCst), 0);
                    *g += 1;
                    dedans.fetch_sub(1, Ordering::SeqCst);
                    faits += 1;
                }
            }
        }));
    }
    for f in fils { f.join().unwrap(); }
    assert_eq!(*c.essaie().unwrap(), 160_000);
}
