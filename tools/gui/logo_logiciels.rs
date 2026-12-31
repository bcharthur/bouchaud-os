//! Compile les logos officiels des logiciels extérieurs pour la surface ARGB de
//! Logiciels. Celui de RustRover vient de l'IDE installé : il n'est pas au dépôt.
extern crate alloc;

#[path = "../../src/net/encoding/inflate.rs"]
pub mod inflate;
pub mod net {
    pub mod encoding {
        pub use crate::inflate;
    }
}
#[path = "../../userland/libs/image/png.rs"]
mod png;

#[path = "../../src/gui/icone_image.rs"]
mod icone_image;

const COTE: usize = 40;
/// Fond d'une carte de Logiciels : la surface du client n'a pas d'alpha.
const FOND: u32 = 0x1c2a3d;

/// Arguments : NOM PNG [NOM PNG...] ; ecrit un tableau `logo_NOM` par logo.
/// `--rvba PNG SORTIE` : les pixels que le bureau pose (`gui::icones::logo_officiel`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [mode, fichier, sortie] = args.as_slice() {
        assert_eq!(mode, "--rvba");
        let image = png::decode(&std::fs::read(fichier).expect(fichier)).expect("PNG invalide");
        let pixels = icone_image::rend(&image.pixels, image.largeur, image.hauteur, 64, None);
        let octets: Vec<u8> = pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect();
        return std::fs::write(sortie, octets).expect(sortie);
    }
    for paire in args.chunks_exact(2) {
        let (nom, fichier) = (&paire[0], &paire[1]);
        let image = png::decode(&std::fs::read(fichier).expect(fichier)).expect("PNG invalide");
        let logo = icone_image::rend(&image.pixels, image.largeur, image.hauteur, COTE,
            Some(icone_image::Forme::Carree));
        println!("static const unsigned int logo_{nom}[{COTE}*{COTE}] = {{");
        for p in logo {
            let a = p >> 24;
            let c = [16, 8, 0].iter().fold(0, |c, d| {
                c | (a * (p >> d & 255) + (255 - a) * (FOND >> d & 255) + 127) / 255 << d
            });
            print!("0x{:08x},", 0xff000000u32 | c);
        }
        println!("}};");
    }
}
