//! Curseur materiel virtio-gpu (BOUCHAUD_VIRTIO_GPU_CURSEUR_V1) : PUR.
//!
//! Le curseur vit sur sa propre file (`cursorq`, file 1) : le deplacer ne passe ni
//! par la composition, ni par un transfert, ni par un flush de la file de controle --
//! l'hote le superpose a l'image. C'est ce que font les compositeurs Linux
//! (plan curseur DRM/KMS) : le pointeur reste fluide meme quand le bureau est
//! occupe a recomposer. Formats : specification virtio 1.2, section 5.7.6.10
//! (`VIRTIO_GPU_CMD_UPDATE_CURSOR` 0x0300, `MOVE_CURSOR` 0x0301).

pub const CMD_UPDATE_CURSOR: u32 = 0x0300;
pub const CMD_MOVE_CURSOR: u32 = 0x0301;
/// Une commande : en-tete 24 + (ecran, x, y, remplissage) 16 + ressource 4 + hot_x 4 + hot_y 4 + 4.
pub const TAILLE_COMMANDE: usize = 56;
/// Le curseur est une image 64x64 (limite de la specification).
pub const COTE: usize = 64;
pub const FORMAT_B8G8R8A8: u32 = 1;

/// Encode `UPDATE_CURSOR` (nouvelle image) ou `MOVE_CURSOR` (position seule).
/// `ressource` 0 avec `UPDATE_CURSOR` cache le curseur.
pub fn commande(mise_a_jour: bool, x: u32, y: u32, ressource: u32, hot_x: u32, hot_y: u32) -> [u8; TAILLE_COMMANDE] {
    let mut c = [0u8; TAILLE_COMMANDE];
    let genre = if mise_a_jour { CMD_UPDATE_CURSOR } else { CMD_MOVE_CURSOR };
    c[0..4].copy_from_slice(&genre.to_le_bytes());
    // 4..24 : drapeaux, fence_id, ctx_id, padding -- tous nuls (pas de barriere sur cursorq).
    // 24..28 scanout_id = 0
    c[28..32].copy_from_slice(&x.to_le_bytes());
    c[32..36].copy_from_slice(&y.to_le_bytes());
    // 36..40 padding
    c[40..44].copy_from_slice(&ressource.to_le_bytes());
    c[44..48].copy_from_slice(&hot_x.to_le_bytes());
    c[48..52].copy_from_slice(&hot_y.to_le_bytes());
    c
}

/// La fleche du bureau (meme dessin que le curseur logiciel : 12 lignes, bord noir,
/// remplissage blanc), en B8G8R8A8 non premultiplie. Point chaud en (0, 0).
pub fn image() -> [u32; COTE * COTE] {
    const FLECHE: [u16; 12] = [
        0b0000000000000001, 0b0000000000000011, 0b0000000000000111, 0b0000000000001111,
        0b0000000000011111, 0b0000000000111111, 0b0000000001111111, 0b0000000000001111,
        0b0000000000011011, 0b0000000000110001, 0b0000000001100000, 0b0000000001000000,
    ];
    let mut px = [0u32; COTE * COTE];
    let plein = |col: i32, lig: i32| -> bool {
        col >= 0 && lig >= 0 && (lig as usize) < FLECHE.len() && (col as usize) < 16 && FLECHE[lig as usize] & (1 << col) != 0
    };
    // Bord : tout pixel voisin (4-connexite) d'un pixel plein et lui-meme vide.
    for lig in -1..=(FLECHE.len() as i32) {
        for col in -1..=16i32 {
            if col < 0 || lig < 0 { continue; }
            let (c, l) = (col as usize, lig as usize);
            if c >= COTE || l >= COTE { continue; }
            if plein(col, lig) {
                px[l * COTE + c] = 0xFFFF_FFFF;
            }
        }
    }
    for lig in 0..(FLECHE.len() as i32 + 1) {
        for col in 0..17i32 {
            if plein(col, lig) { continue; }
            if plein(col - 1, lig) || plein(col + 1, lig) || plein(col, lig - 1) || plein(col, lig + 1) {
                px[lig as usize * COTE + col as usize] = 0xFF00_0000;
            }
        }
    }
    px
}
