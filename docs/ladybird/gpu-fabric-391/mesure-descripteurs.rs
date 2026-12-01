// Placer ce fichier à côté du module composition_gpu.rs de la révision mesurée.
#[allow(dead_code)]
#[path = "composition_gpu.rs"]
mod gpu;
use std::{hint::black_box, time::Instant};

fn main() {
    let mut destination = [0u8; 32768];
    for espacement in [4096u64, 8192] {
        let pages: Vec<_> = (1..=2048).map(|i| i * espacement).collect();
        for _ in 0..5 {
            let debut = Instant::now();
            for _ in 0..10000 {
                #[cfg(historique)]
                let ecrits = {
                    let mut liste = vec![gpu::Entree::default(); 2048];
                    let n = gpu::entrees_memoire(black_box(&pages), 2048 * 4096 - 7, 4096, &mut liste).unwrap();
                    gpu::encode_entrees(&liste[..n], black_box(&mut destination)).unwrap()
                };
                #[cfg(not(historique))]
                let ecrits = gpu::encode_pages(black_box(&pages), 2048 * 4096 - 7, 4096, black_box(&mut destination)).unwrap();
                black_box(&destination[..ecrits]);
            }
            println!("{espacement}\t{}", debut.elapsed().as_nanos());
        }
    }
}
