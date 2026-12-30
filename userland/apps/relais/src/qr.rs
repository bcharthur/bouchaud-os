//! Un code QR de version 3 (29 x 29), correction L : jusqu'a 53 octets, assez
//! pour l'adresse de Relais. Norme ISO/IEC 18004.

pub const COTE: usize = 29;
const DONNEES: usize = 55;
const CORRECTION: usize = 15;
pub type Qr = [[bool; COTE]; COTE];

/// `x * y` dans GF(256), polynome 0x11D.
fn fois(mut x: u8, mut y: u8) -> u8 {
    let mut r = 0;
    while y != 0 {
        if y & 1 != 0 { r ^= x; }
        x = (x << 1) ^ if x & 0x80 != 0 { 0x1D } else { 0 };
        y >>= 1;
    }
    r
}

fn correction(donnees: &[u8]) -> [u8; CORRECTION] {
    let mut g = [0u8; CORRECTION];
    g[CORRECTION - 1] = 1;
    let mut racine = 1;
    for _ in 0..CORRECTION {
        for i in 0..CORRECTION { g[i] = fois(g[i], racine) ^ if i + 1 < CORRECTION { g[i + 1] } else { 0 }; }
        racine = fois(racine, 2);
    }
    let mut r = [0u8; CORRECTION];
    for d in donnees {
        let f = d ^ r[0];
        r.rotate_left(1);
        r[CORRECTION - 1] = 0;
        for i in 0..CORRECTION { r[i] ^= fois(g[i], f); }
    }
    r
}

/// `None` : trop long.
pub fn code(texte: &str) -> Option<Qr> {
    let o = texte.as_bytes();
    if o.len() > DONNEES - 2 { return None; }
    // Mode octets (0100), longueur, octets, fin (0000) : tout est decale d'un demi-octet.
    let mut demis = vec![4, (o.len() >> 4) as u8, o.len() as u8 & 15];
    for c in o { demis.extend([c >> 4, c & 15]); }
    demis.push(0);
    let mut mots: Vec<u8> = demis.chunks(2).map(|d| d[0] << 4 | d[1]).collect();
    for bourre in [0xEC, 0x11].into_iter().cycle().take(DONNEES - mots.len()) { mots.push(bourre); }
    mots.extend(correction(&mots));

    let (mut q, mut pris) = ([[false; COTE]; COTE], [[false; COTE]; COTE]);
    let mut pose = |x: usize, y: usize, noir: bool| { q[y][x] = noir; pris[y][x] = true; };
    for i in 0..COTE { pose(6, i, i % 2 == 0); pose(i, 6, i % 2 == 0); }
    for (cx, cy) in [(3i32, 3i32), (COTE as i32 - 4, 3), (3, COTE as i32 - 4)] {
        for (dx, dy) in (-4..=4).flat_map(|a| (-4..=4).map(move |b| (a, b))) {
            let (x, y, d) = (cx + dx, cy + dy, i32::max(dx.abs(), dy.abs()));
            if (0..COTE as i32).contains(&x) && (0..COTE as i32).contains(&y) { pose(x as usize, y as usize, d != 2 && d != 4); }
        }
    }
    for (dx, dy) in (0..5).flat_map(|a| (0..5).map(move |b| (a, b))) {
        pose(20 + dx, 20 + dy, dx == 0 || dx == 4 || dy == 0 || dy == 4 || (dx, dy) == (2, 2));
    }
    // Format : correction L (01), masque 0, puis son code BCH.
    let mut reste = 0b01000u32;
    for _ in 0..10 { reste = (reste << 1) ^ ((reste >> 9) * 0x537); }
    let format = (0b01000 << 10 | reste) ^ 0x5412;
    let bit = |i: usize| format >> i & 1 != 0;
    for i in 0..6 { pose(8, i, bit(i)); }
    pose(8, 7, bit(6));
    pose(8, 8, bit(7));
    pose(7, 8, bit(8));
    for i in 9..15 { pose(14 - i, 8, bit(i)); }
    for i in 0..8 { pose(COTE - 1 - i, 8, bit(i)); }
    for i in 8..15 { pose(8, COTE - 15 + i, bit(i)); }
    pose(8, COTE - 8, true);

    // Les donnees, en colonnes de deux, depuis le coin bas droit.
    let mut n = 0;
    let (mut droite, mut monte) = (COTE as i32 - 1, true);
    while droite > 0 {
        if droite == 6 { droite = 5; }
        for i in 0..COTE {
            let y = if monte { COTE - 1 - i } else { i };
            for x in [droite as usize, droite as usize - 1] {
                if pris[y][x] { continue; }
                let noir = mots.get(n / 8).is_some_and(|m| m >> (7 - n % 8) & 1 != 0);
                q[y][x] = noir ^ ((x + y) % 2 == 0);
                n += 1;
            }
        }
        monte = !monte;
        droite -= 2;
    }
    Some(q)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La correction de l'exemple de la norme se verifie : un mot de code entier
    /// s'annule en chacune des racines du generateur.
    #[test]
    fn la_correction_annule_les_racines() {
        let d: Vec<u8> = (0..DONNEES as u8).map(|i| i.wrapping_mul(37)).collect();
        let mot: Vec<u8> = d.iter().copied().chain(correction(&d)).collect();
        let mut racine = 1;
        for _ in 0..CORRECTION {
            assert_eq!(mot.iter().fold(0, |s, &c| fois(s, racine) ^ c), 0);
            racine = fois(racine, 2);
        }
    }

    #[test]
    fn la_longueur_est_bornee() {
        assert!(code(&"a".repeat(53)).is_some() && code("").is_some());
        assert!(code(&"a".repeat(54)).is_none());
    }

    /// Relu par un vrai lecteur : `QR_SORTIE=fichier cargo test`, puis un decodeur.
    #[test]
    fn ecrit_des_codes_a_relire() {
        let Ok(sortie) = std::env::var("QR_SORTIE") else { return };
        let mut t = String::new();
        for i in 0..300u32 {
            let texte = format!("http://192.168.{}.{}:8080/{:08x}", i % 256, i * 7 % 256, i.wrapping_mul(2_654_435_761));
            let q = code(&texte).unwrap();
            t += &format!("{texte} {}\n", q.iter().flatten().map(|&n| if n { '1' } else { '0' }).collect::<String>());
        }
        std::fs::write(sortie, t).unwrap();
    }
}
