//! Banc hote du curseur materiel virtio-gpu (BOUCHAUD_VIRTIO_GPU_CURSEUR_V1).
#[path = "../../src/drivers/display/virtio_gpu_curseur.rs"]
mod curseur;
use curseur::*;

fn u32_a(b: &[u8], o: usize) -> u32 { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) }

#[test]
fn la_commande_suit_la_disposition_de_la_specification_virtio() {
    let c = commande(true, 100, 200, 0xC0C0, 3, 4);
    assert_eq!(c.len(), 56);
    assert_eq!(u32_a(&c, 0), 0x0300);
    assert_eq!((u32_a(&c, 24), u32_a(&c, 28), u32_a(&c, 32)), (0, 100, 200)); // scanout, x, y
    assert_eq!((u32_a(&c, 40), u32_a(&c, 44), u32_a(&c, 48)), (0xC0C0, 3, 4)); // ressource, hot_x, hot_y
    assert!(c[4..24].iter().all(|&o| o == 0), "pas de barriere sur la file curseur");
    assert_eq!(u32_a(&commande(false, 1, 2, 5, 0, 0), 0), 0x0301);
}

#[test]
fn ressource_zero_cache_le_curseur() {
    let c = commande(true, 0, 0, 0, 0, 0);
    assert_eq!(u32_a(&c, 40), 0);
}

#[test]
fn l_image_est_une_fleche_a_bord_noir_et_fond_blanc_sur_fond_transparent() {
    let img = image();
    assert_eq!(img.len(), 64 * 64);
    assert_eq!(img[0], 0xFFFF_FFFF, "pointe de la fleche (point chaud 0,0) : blanc opaque");
    let blancs = img.iter().filter(|&&p| p == 0xFFFF_FFFF).count();
    let noirs = img.iter().filter(|&&p| p == 0xFF00_0000).count();
    let transparents = img.iter().filter(|&&p| p == 0).count();
    assert!(blancs > 30 && noirs > 20, "blancs={blancs} noirs={noirs}");
    assert_eq!(blancs + noirs + transparents, 64 * 64, "aucun autre pixel");
    // Tout le reste de l'image 64x64 est transparent (rien ne deborde la zone 17x13).
    for l in 14..64 { for c in 0..64 { assert_eq!(img[l * 64 + c], 0, "({c},{l})"); } }
    for l in 0..64 { for c in 18..64 { assert_eq!(img[l * 64 + c], 0, "({c},{l})"); } }
}
