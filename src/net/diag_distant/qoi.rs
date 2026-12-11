//! Encodeur QOI (https://qoiformat.org, specification dans le domaine public) :
//! sans perte, sans allocation intermediaire, une passe. Logique pure, testee
//! sur l'hote (`tools/lab/test_lab_qoi.rs`).

use alloc::vec::Vec;

/// Encode `l` x `h` pixels 0x00RRGGBB rendus ligne par ligne par `pixel`.
/// `None` si la memoire manque.
pub fn encode(l: usize, h: usize, mut pixel: impl FnMut(usize, usize) -> u32) -> Option<Vec<u8>> {
    let mut s = Vec::new();
    // Pire cas : quatre octets par pixel, entete et fin.
    s.try_reserve_exact(l.checked_mul(h)?.checked_mul(4)? + 22).ok()?;
    s.extend_from_slice(b"qoif");
    s.extend_from_slice(&(l as u32).to_be_bytes());
    s.extend_from_slice(&(h as u32).to_be_bytes());
    s.extend_from_slice(&[3, 0]);
    let mut vus = [u32::MAX; 64];
    let mut precedent = 0u32;
    let mut serie = 0u8;
    for y in 0..h {
        for x in 0..l {
            let p = pixel(x, y) & 0x00ff_ffff;
            if p == precedent {
                serie += 1;
                if serie == 62 {
                    s.push(0xc0 | (serie - 1));
                    serie = 0;
                }
                continue;
            }
            if serie > 0 {
                s.push(0xc0 | (serie - 1));
                serie = 0;
            }
            let (r, v, b) = ((p >> 16) as u8, (p >> 8) as u8, p as u8);
            let case = (r as usize * 3 + v as usize * 5 + b as usize * 7 + 255 * 11) % 64;
            if vus[case] == p {
                s.push(case as u8);
            } else {
                vus[case] = p;
                let dr = r.wrapping_sub((precedent >> 16) as u8) as i8 as i32;
                let dv = v.wrapping_sub((precedent >> 8) as u8) as i8 as i32;
                let db = b.wrapping_sub(precedent as u8) as i8 as i32;
                let (er, eb) = (dr - dv, db - dv);
                if (-2..=1).contains(&dr) && (-2..=1).contains(&dv) && (-2..=1).contains(&db) {
                    s.push(0x40 | ((dr + 2) << 4 | (dv + 2) << 2 | (db + 2)) as u8);
                } else if (-32..=31).contains(&dv) && (-8..=7).contains(&er) && (-8..=7).contains(&eb) {
                    s.push(0x80 | (dv + 32) as u8);
                    s.push(((er + 8) << 4 | (eb + 8)) as u8);
                } else {
                    s.extend_from_slice(&[0xfe, r, v, b]);
                }
            }
            precedent = p;
        }
    }
    if serie > 0 {
        s.push(0xc0 | (serie - 1));
    }
    s.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
    Some(s)
}
