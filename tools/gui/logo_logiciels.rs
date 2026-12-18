//! Compile le PNG local livré avec l'IDE pour la surface ARGB de Logiciels.
//! Le dépôt ne contient pas l'image de l'éditeur.
extern crate alloc;

#[path = "../../src/net/encoding/inflate.rs"]
pub mod inflate;
pub mod brotli {
    pub fn decode(_: &[u8]) -> Option<Vec<u8>> {
        None
    }
}
pub mod net {
    pub mod encoding {
        pub use crate::inflate;
    }
}
#[path = "../../src/gui/png.rs"]
mod png;

fn main() {
    let fichier = std::env::args_os().nth(1).expect("PNG RustRover");
    let image = png::decode(&std::fs::read(fichier).unwrap()).expect("PNG invalide");
    assert_eq!((image.largeur, image.hauteur), (128, 128));
    println!("static const unsigned int logo_rr[32*32] = {{");
    for y in 0..32 {
        for x in 0..32 {
            let mut couleur = [0u32; 3];
            for dy in 0..4 {
                for dx in 0..4 {
                    let p = image.pixel(4 * x + dx, 4 * y + dy);
                    let a = p >> 24;
                    for (i, c) in couleur.iter_mut().enumerate() {
                        let canal = (p >> (8 * i)) & 255;
                        let fond = (0x1c2a3du32 >> (8 * i)) & 255;
                        *c += a * canal + (255 - a) * fond;
                    }
                }
            }
            let [b, g, r] = couleur.map(|c| (c + 2040) / 4080);
            print!("0x{:08x},", 0xff000000u32 | r << 16 | g << 8 | b);
        }
        println!();
    }
    println!("}};");
}
