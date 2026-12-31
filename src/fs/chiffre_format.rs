// NOTE : commentaires `//` et non `//!` -- ce fichier est inclus tel quel par
// le test hote `tools/fs/test_chiffre_format.rs` (`#[path]`).
//
// BOUCHAUD_CHIFFREMENT_V1 -- le chiffrement du grand volume (`/home/atelier`).
//
// AES-256-XTS (IEEE 1619), secteur par secteur, le tweak etant le numero du
// secteur dans la zone : ni place en plus, ni format change, et une lecture a la
// demande reste possible n'importe ou. Comme tout chiffrement de disque de ce
// genre, il protege un disque VOLE ; il ne prouve pas qu'un disque rendu n'a pas
// ete modifie.
//
// La cle (64 octets tires au sort) ne quitte pas la memoire en clair. L'en-tete en
// porte deux copies scellees par ChaCha20-Poly1305 : une par le mot de passe, une
// par la cle de secours, toutes deux passees par scrypt (RFC 7914).

use alloc::string::String;
use alloc::vec::Vec;

pub const SECTEUR: usize = 512;
pub const CLE: usize = 64;

// --- AES-NI --------------------------------------------------------------------
//
// Tout passe par `asm!` : le noyau se compile sans SSE. Ce code tourne aussi dans
// une faute de page ou un appel systeme, ou les registres XMM sont ceux du
// PROGRAMME : chaque routine rend les siens tels qu'elle les a trouves. Les
// formes SSE ne touchent pas la moitie haute des YMM.

#[repr(C, align(16))]
struct Aligne<const N: usize>([u8; N]);

pub fn processeur() -> bool {
    // SAFETY : CPUID existe sur tout x86_64.
    #[allow(unused_unsafe)]
    unsafe { core::arch::x86_64::__cpuid(1).ecx & (1 << 25) != 0 }
}

/// SubBytes de chaque octet d'un mot, sans table : le temps ne dit rien de la cle.
fn sous_mot(w: u32) -> u32 {
    let mut garde = Aligne([0u8; 32]);
    let r: u32;
    // SAFETY : AES-NI verifie par l'appelant ; XMM0 et XMM1 rendus. Le resultat
    // prend le registre de `w`, jamais celui de `g`, encore lu apres lui.
    unsafe {
        core::arch::asm!(
            "movdqa [{g}], xmm0", "movdqa [{g} + 16], xmm1",
            "movd xmm0, {w:e}", "pshufd xmm0, xmm0, 0", "pxor xmm1, xmm1", "aesenclast xmm0, xmm1", "movd {w:e}, xmm0",
            "movdqa xmm0, [{g}]", "movdqa xmm1, [{g} + 16]",
            g = in(reg) garde.0.as_mut_ptr(), w = inout(reg) w => r, options(nostack));
    }
    r
}

type Tours = Aligne<240>;

/// Les quinze cles de tour d'AES-256 (FIPS 197).
fn etend(cle: &[u8]) -> Tours {
    let mut w = [0u32; 60];
    for i in 0..8 { w[i] = u32::from_le_bytes([cle[4 * i], cle[4 * i + 1], cle[4 * i + 2], cle[4 * i + 3]]); }
    for i in 8..60 {
        let mut t = w[i - 1];
        if i % 8 == 0 { t = sous_mot(t.rotate_right(8)) ^ (1 << (i / 8 - 1)); } else if i % 8 == 4 { t = sous_mot(t); }
        w[i] = w[i - 8] ^ t;
    }
    let mut k = Aligne([0u8; 240]);
    for (i, m) in w.iter().enumerate() { k.0[4 * i..4 * i + 4].copy_from_slice(&m.to_le_bytes()); }
    k
}

/// Les cles de dechiffrement : l'ordre renverse, InvMixColumns au milieu.
fn renverse(k: &Tours) -> Tours {
    let mut d = Aligne([0u8; 240]);
    for i in 0..15 { d.0[16 * i..16 * i + 16].copy_from_slice(&k.0[16 * (14 - i)..16 * (15 - i)]); }
    let mut garde = Aligne([0u8; 16]);
    for i in 1..14 {
        // SAFETY : adresses alignees et dans `d` ; XMM0 rendu.
        unsafe {
            core::arch::asm!("movdqa [{g}], xmm0", "aesimc xmm0, [{p}]", "movdqa [{p}], xmm0", "movdqa xmm0, [{g}]",
                g = in(reg) garde.0.as_mut_ptr(), p = in(reg) d.0.as_mut_ptr().add(16 * i), options(nostack));
        }
    }
    d
}

macro_rules! par_huit {
    ($tour:literal, $dernier:literal, $d:expr, $t:expr, $k:expr, $n:expr) => {{
        let mut garde = Aligne([0u8; 128]);
        core::arch::asm!(
            "movdqa [{g}], xmm0", "movdqa [{g} + 16], xmm1", "movdqa [{g} + 32], xmm2", "movdqa [{g} + 48], xmm3",
            "movdqa [{g} + 64], xmm4", "movdqa [{g} + 80], xmm5", "movdqa [{g} + 96], xmm6", "movdqa [{g} + 112], xmm7",
            "2:",
            "movdqu xmm0, [{d}]", "movdqu xmm1, [{d} + 16]", "movdqu xmm2, [{d} + 32]", "movdqu xmm3, [{d} + 48]",
            "movdqu xmm4, [{d} + 64]", "movdqu xmm5, [{d} + 80]", "movdqu xmm6, [{d} + 96]", "movdqu xmm7, [{d} + 112]",
            "pxor xmm0, [{t}]", "pxor xmm1, [{t} + 16]", "pxor xmm2, [{t} + 32]", "pxor xmm3, [{t} + 48]",
            "pxor xmm4, [{t} + 64]", "pxor xmm5, [{t} + 80]", "pxor xmm6, [{t} + 96]", "pxor xmm7, [{t} + 112]",
            "pxor xmm0, [{k}]", "pxor xmm1, [{k}]", "pxor xmm2, [{k}]", "pxor xmm3, [{k}]",
            "pxor xmm4, [{k}]", "pxor xmm5, [{k}]", "pxor xmm6, [{k}]", "pxor xmm7, [{k}]",
            "mov {r:e}, 16",
            "3:",
            concat!($tour, " xmm0, [{k} + {r}]"), concat!($tour, " xmm1, [{k} + {r}]"), concat!($tour, " xmm2, [{k} + {r}]"), concat!($tour, " xmm3, [{k} + {r}]"),
            concat!($tour, " xmm4, [{k} + {r}]"), concat!($tour, " xmm5, [{k} + {r}]"), concat!($tour, " xmm6, [{k} + {r}]"), concat!($tour, " xmm7, [{k} + {r}]"),
            "add {r:e}, 16", "cmp {r:e}, 224", "jne 3b",
            concat!($dernier, " xmm0, [{k} + 224]"), concat!($dernier, " xmm1, [{k} + 224]"), concat!($dernier, " xmm2, [{k} + 224]"), concat!($dernier, " xmm3, [{k} + 224]"),
            concat!($dernier, " xmm4, [{k} + 224]"), concat!($dernier, " xmm5, [{k} + 224]"), concat!($dernier, " xmm6, [{k} + 224]"), concat!($dernier, " xmm7, [{k} + 224]"),
            "pxor xmm0, [{t}]", "pxor xmm1, [{t} + 16]", "pxor xmm2, [{t} + 32]", "pxor xmm3, [{t} + 48]",
            "pxor xmm4, [{t} + 64]", "pxor xmm5, [{t} + 80]", "pxor xmm6, [{t} + 96]", "pxor xmm7, [{t} + 112]",
            "movdqu [{d}], xmm0", "movdqu [{d} + 16], xmm1", "movdqu [{d} + 32], xmm2", "movdqu [{d} + 48], xmm3",
            "movdqu [{d} + 64], xmm4", "movdqu [{d} + 80], xmm5", "movdqu [{d} + 96], xmm6", "movdqu [{d} + 112], xmm7",
            "add {d}, 128", "add {t}, 128", "sub {n}, 1", "jnz 2b",
            "movdqa xmm0, [{g}]", "movdqa xmm1, [{g} + 16]", "movdqa xmm2, [{g} + 32]", "movdqa xmm3, [{g} + 48]",
            "movdqa xmm4, [{g} + 64]", "movdqa xmm5, [{g} + 80]", "movdqa xmm6, [{g} + 96]", "movdqa xmm7, [{g} + 112]",
            g = in(reg) garde.0.as_mut_ptr(), d = inout(reg) $d => _, t = inout(reg) $t => _, k = in(reg) $k, n = inout(reg) $n => _, r = out(reg) _,
            options(nostack));
    }};
}

/// Les cles d'un volume ouvert.
pub struct Xts { chiffre: Tours, dechiffre: Tours, tweak: Tours, maitresse: [u8; CLE] }

impl Xts {
    /// `None` : le processeur n'a pas AES-NI.
    pub fn neuf(cle: &[u8; CLE]) -> Option<Xts> {
        if !processeur() { return None; }
        let chiffre = etend(&cle[..32]);
        Some(Xts { dechiffre: renverse(&chiffre), chiffre, tweak: etend(&cle[32..]), maitresse: *cle })
    }

    /// La cle elle-meme : pour la sceller de nouveau, sous un autre mot de passe.
    pub fn maitresse(&self) -> &[u8; CLE] { &self.maitresse }

    /// Le premier masque de huit secteurs consecutifs, ensemble.
    fn masques(&self, secteur: u64) -> Aligne<128> {
        let mut t = Aligne([0u8; 128]);
        for i in 0..8 { t.0[16 * i..16 * i + 8].copy_from_slice(&(secteur + i as u64).to_le_bytes()); }
        let zero = Aligne([0u8; 128]);
        // SAFETY : un groupe de 128 octets, masque nul : AES simple.
        unsafe { par_huit!("aesenc", "aesenclast", t.0.as_mut_ptr(), zero.0.as_ptr(), self.tweak.0.as_ptr(), 1usize); }
        t
    }

    fn passe(&self, premier: u64, octets: &mut [u8], sens: bool) {
        debug_assert!(octets.len() % SECTEUR == 0);
        for (g, huit) in octets.chunks_mut(8 * SECTEUR).enumerate() {
            let depart = self.masques(premier + 8 * g as u64);
            for (i, s) in huit.chunks_exact_mut(SECTEUR).enumerate() {
                let mut t = Aligne([0u8; SECTEUR]);
                let mut m = u128::from_le_bytes(depart.0[16 * i..16 * i + 16].try_into().unwrap_or([0; 16]));
                for c in t.0.chunks_exact_mut(16) {
                    c.copy_from_slice(&m.to_le_bytes());
                    m = (m << 1) ^ ((m >> 127) * 0x87);
                }
                // SAFETY : `s` et `t` font un secteur, soit quatre groupes de huit blocs.
                unsafe {
                    if sens { par_huit!("aesenc", "aesenclast", s.as_mut_ptr(), t.0.as_ptr(), self.chiffre.0.as_ptr(), 4usize) }
                    else { par_huit!("aesdec", "aesdeclast", s.as_mut_ptr(), t.0.as_ptr(), self.dechiffre.0.as_ptr(), 4usize) }
                }
            }
        }
    }

    /// Des secteurs entiers, a partir du secteur `premier` de la zone.
    pub fn chiffre(&self, premier: u64, octets: &mut [u8]) { self.passe(premier, octets, true) }
    pub fn dechiffre(&self, premier: u64, octets: &mut [u8]) { self.passe(premier, octets, false) }
}

// --- scrypt (RFC 7914) -----------------------------------------------------------

pub type Hmac = fn(&[u8], &[u8]) -> [u8; 32];

/// PBKDF2-HMAC-SHA256 a une iteration : tout le cout est dans `melange`.
fn pbkdf2(hmac: Hmac, mot: &[u8], sel: &[u8], sortie: &mut [u8]) {
    let mut message = sel.to_vec();
    for (i, s) in sortie.chunks_mut(32).enumerate() {
        message.truncate(sel.len());
        message.extend_from_slice(&(i as u32 + 1).to_be_bytes());
        s.copy_from_slice(&hmac(mot, &message)[..s.len()]);
    }
}

fn salsa8(b: &mut [u32; 16]) {
    let mut x = *b;
    for _ in 0..4 {
        for [a, b, c, d] in [[0, 4, 8, 12], [5, 9, 13, 1], [10, 14, 2, 6], [15, 3, 7, 11], [0, 1, 2, 3], [5, 6, 7, 4], [10, 11, 8, 9], [15, 12, 13, 14]] {
            x[b] ^= x[a].wrapping_add(x[d]).rotate_left(7);
            x[c] ^= x[b].wrapping_add(x[a]).rotate_left(9);
            x[d] ^= x[c].wrapping_add(x[b]).rotate_left(13);
            x[a] ^= x[d].wrapping_add(x[c]).rotate_left(18);
        }
    }
    for i in 0..16 { b[i] = b[i].wrapping_add(x[i]); }
}

fn blocs(b: &mut [u32], y: &mut [u32]) {
    let n = b.len() / 16;
    let mut x: [u32; 16] = b[16 * (n - 1)..].try_into().unwrap_or([0; 16]);
    for i in 0..n {
        for j in 0..16 { x[j] ^= b[16 * i + j]; }
        salsa8(&mut x);
        let k = if i % 2 == 0 { i / 2 } else { n / 2 + i / 2 };
        y[16 * k..16 * k + 16].copy_from_slice(&x);
    }
    b.copy_from_slice(y);
}

/// `None` : la memoire manque, ou des parametres insenses.
pub fn scrypt(hmac: Hmac, mot: &[u8], sel: &[u8], ln: u8, r: u8, p: u8, sortie: &mut [u8]) -> Option<()> {
    if !(1..=20).contains(&ln) || !(1..=16).contains(&r) || !(1..=16).contains(&p) { return None; }
    let (n, mots) = (1usize << ln, 32 * r as usize);
    let mut b = alloc::vec![0u8; 4 * mots * p as usize];
    pbkdf2(hmac, mot, sel, &mut b);
    let mut v: Vec<u32> = Vec::new();
    v.try_reserve_exact(n * mots).ok()?;
    v.resize(n * mots, 0);
    let mut y = alloc::vec![0u32; mots];
    for part in b.chunks_exact_mut(4 * mots) {
        let mut x: Vec<u32> = part.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        for i in 0..n {
            v[i * mots..(i + 1) * mots].copy_from_slice(&x);
            blocs(&mut x, &mut y);
        }
        for _ in 0..n {
            let j = x[mots - 16] as usize & (n - 1);
            for (a, b) in x.iter_mut().zip(&v[j * mots..(j + 1) * mots]) { *a ^= b; }
            blocs(&mut x, &mut y);
        }
        for (c, m) in part.chunks_exact_mut(4).zip(&x) { c.copy_from_slice(&m.to_le_bytes()); }
    }
    pbkdf2(hmac, mot, &b, sortie);
    efface(&mut b);
    // SAFETY : relire `v` en octets, pour l'effacer ; il en est le seul maitre.
    efface(unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, v.len() * 4) });
    Some(())
}

/// Efface un secret ; le compilateur ne peut pas s'en dispenser.
pub fn efface(o: &mut [u8]) {
    for b in o.iter_mut() {
        // SAFETY : `b` est une reference valide.
        unsafe { core::ptr::write_volatile(b, 0) };
    }
}

// --- en-tete -----------------------------------------------------------------------

/// Deux exemplaires, entre les superblocs et les contenus de la zone.
pub const ENTETES: [u64; 2] = [1, 9];
const MAGIE: &[u8; 8] = b"BOCHIFR1";
/// 32 Mio par essai, trois fois.
pub const LN: u8 = 15;
pub const R: u8 = 8;
pub const P: u8 = 3;
const PLACE: usize = 128;
const PLACES: usize = 64;
/// Pour qui n'a pas la cle, la conversion n'a jamais fini.
pub const FINI: u64 = u64::MAX;

/// La cle du volume, scellee par un secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place { pub ln: u8, pub r: u8, pub p: u8, pub sel: [u8; 16], pub nonce: [u8; 12], pub scelle: [u8; CLE + 16] }
impl Place { pub const VIDE: Place = Place { ln: 0, r: 0, p: 0, sel: [0; 16], nonce: [0; 12], scelle: [0; CLE + 16] }; }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entete {
    pub rang: u64,
    /// Les secteurs de la zone avant celui-ci sont chiffres ; [`FINI`] : tous.
    pub frontiere: u64,
    /// Secteurs chiffres dans le journal et peut-etre pas encore a leur place, a
    /// partir de la frontiere.
    pub attente: u32,
    /// Le mot de passe, puis la cle de secours.
    pub places: [Place; 2],
}

impl Entete {
    pub fn encode(&self, somme: fn(&[u8]) -> u32) -> [u8; SECTEUR] {
        let mut s = [0u8; SECTEUR];
        s[..8].copy_from_slice(MAGIE);
        s[8..16].copy_from_slice(&self.rang.to_le_bytes());
        s[16..24].copy_from_slice(&self.frontiere.to_le_bytes());
        s[24..28].copy_from_slice(&self.attente.to_le_bytes());
        for (i, p) in self.places.iter().enumerate() {
            let o = &mut s[PLACES + i * PLACE..];
            (o[0], o[1], o[2]) = (p.ln, p.r, p.p);
            o[4..20].copy_from_slice(&p.sel);
            o[20..32].copy_from_slice(&p.nonce);
            o[32..32 + CLE + 16].copy_from_slice(&p.scelle);
        }
        let c = somme(&s[..SECTEUR - 4]);
        s[SECTEUR - 4..].copy_from_slice(&c.to_le_bytes());
        s
    }

    pub fn decode(s: &[u8], somme: fn(&[u8]) -> u32) -> Option<Entete> {
        if s.len() != SECTEUR || &s[..8] != MAGIE || s[SECTEUR - 4..] != somme(&s[..SECTEUR - 4]).to_le_bytes() { return None; }
        let u64_a = |i: usize| u64::from_le_bytes(s[i..i + 8].try_into().unwrap_or([0; 8]));
        let place = |i: usize| {
            let o = &s[PLACES + i * PLACE..];
            Place { ln: o[0], r: o[1], p: o[2], sel: o[4..20].try_into().unwrap_or([0; 16]),
                nonce: o[20..32].try_into().unwrap_or([0; 12]), scelle: o[32..32 + CLE + 16].try_into().unwrap_or([0; CLE + 16]) }
        };
        Some(Entete { rang: u64_a(8), frontiere: u64_a(16), attente: u32::from_le_bytes([s[24], s[25], s[26], s[27]]), places: [place(0), place(1)] })
    }

    /// Le plus recent des deux exemplaires entiers.
    pub fn choisit(a: &[u8], b: &[u8], somme: fn(&[u8]) -> u32) -> Option<Entete> {
        match (Self::decode(a, somme), Self::decode(b, somme)) {
            (Some(a), Some(b)) => Some(if b.rang > a.rang { b } else { a }),
            (a, b) => a.or(b),
        }
    }
}

/// Sceller et ouvrir, par ChaCha20-Poly1305 : (cle, nonce, donnees liees, texte).
pub type Scelle = fn(&[u8], &[u8; 12], &[u8], &mut Vec<u8>) -> [u8; 16];
pub type Ouvre = fn(&[u8], &[u8; 12], &[u8], &mut Vec<u8>, &[u8; 16]) -> Result<(), ()>;

fn lie(rang: usize, p: &Place) -> [u8; 12] {
    let mut a = [0u8; 12];
    a[..8].copy_from_slice(MAGIE);
    [a[8], a[9], a[10], a[11]] = [rang as u8, p.ln, p.r, p.p];
    a
}

pub fn scelle(rang: usize, secret: &[u8], cle: &[u8; CLE], sel: [u8; 16], nonce: [u8; 12], hmac: Hmac, scelle: Scelle) -> Option<Place> {
    let mut place = Place { ln: LN, r: R, p: P, sel, nonce, ..Place::VIDE };
    let mut k = [0u8; 32];
    scrypt(hmac, secret, &sel, LN, R, P, &mut k)?;
    let mut texte = cle.to_vec();
    let sceau = scelle(&k, &nonce, &lie(rang, &place), &mut texte);
    place.scelle[..CLE].copy_from_slice(&texte);
    place.scelle[CLE..].copy_from_slice(&sceau);
    efface(&mut k);
    Some(place)
}

/// `None` : ce n'est pas le bon secret, ou l'en-tete a ete touche.
pub fn ouvre(rang: usize, place: &Place, secret: &[u8], hmac: Hmac, ouvre: Ouvre) -> Option<[u8; CLE]> {
    if place.ln == 0 { return None; }
    let mut k = [0u8; 32];
    scrypt(hmac, secret, &place.sel, place.ln, place.r, place.p, &mut k)?;
    let mut texte = place.scelle[..CLE].to_vec();
    let sceau: [u8; 16] = place.scelle[CLE..].try_into().ok()?;
    let bon = ouvre(&k, &place.nonce, &lie(rang, place), &mut texte, &sceau).is_ok();
    efface(&mut k);
    let cle = bon.then(|| <[u8; CLE]>::try_from(texte.as_slice()).ok()).flatten();
    efface(&mut texte);
    cle
}

// --- cle de secours ------------------------------------------------------------------

/// Sans I, L, O ni U : rien ne se confond a la recopie.
const LETTRES: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const SECOURS: usize = 25;

/// 125 bits, en cinq groupes de cinq.
pub fn secours(alea: &[u8; SECOURS]) -> String {
    let mut s = String::new();
    for (i, a) in alea.iter().enumerate() {
        if i != 0 && i % 5 == 0 { s.push('-'); }
        s.push(LETTRES[(a & 31) as usize] as char);
    }
    s
}

/// Une saisie comme on recopie : minuscules, espaces, O pour 0, I ou L pour 1.
pub fn lit_secours(saisie: &str) -> Option<[u8; SECOURS]> {
    let mut v = [0u8; SECOURS];
    let mut n = 0;
    for c in saisie.bytes().filter(|c| !matches!(c, b'-' | b' ')) {
        let c = match c.to_ascii_uppercase() { b'O' => b'0', b'I' | b'L' => b'1', c => c };
        *v.get_mut(n)? = LETTRES.iter().position(|&l| l == c)? as u8;
        n += 1;
    }
    (n == SECOURS).then_some(v)
}
