//! L'argument code de `FUTEX_WAKE_OP` : `op(4) cmp(4) oparg(12) cmparg(12)`.

#[derive(Clone, Copy)]
pub struct Operation { op: u32, cmp: u32, valeur: u32, borne: i32 }

/// `None` si Linux repondrait `ENOSYS`.
pub fn decode(code: u32) -> Option<Operation> {
    let signe = |v: u32| ((v << 20) as i32) >> 20;
    let (op, cmp) = (code >> 28 & 7, code >> 24 & 15);
    if op > 4 || cmp > 5 {
        return None;
    }
    let brut = signe(code >> 12 & 0xfff) as u32;
    let valeur = if code >> 31 != 0 { 1 << (brut & 31) } else { brut };
    Some(Operation { op, cmp, valeur, borne: signe(code & 0xfff) })
}

impl Operation {
    pub fn applique(self, v: u32) -> u32 {
        match self.op {
            0 => self.valeur,
            1 => v.wrapping_add(self.valeur),
            2 => v | self.valeur,
            3 => v & !self.valeur,
            _ => v ^ self.valeur,
        }
    }

    /// La comparaison porte sur l'ANCIENNE valeur, signee.
    pub fn compare(self, ancien: u32) -> bool {
        let (a, b) = (ancien as i32, self.borne);
        match self.cmp { 0 => a == b, 1 => a != b, 2 => a < b, 3 => a <= b, 4 => a > b, _ => a >= b }
    }
}
