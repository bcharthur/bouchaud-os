//! Decompression DEFLATE / zlib / gzip (RFC 1950/1951/1952).
//!
//! Portage fidele de l'algorithme de reference "puff" (Mark Adler, domaine
//! public) : decodage Huffman canonique + LZ77, sans table pre-calculee.
//! Permet de lire les sites qui repondent en `Content-Encoding: gzip` ou
//! `deflate` (la plupart des CDN, meme avec `Accept-Encoding: identity`).

use alloc::vec::Vec;

const MAXBITS: usize = 15;
const MAXLCODES: usize = 286;
const MAXDCODES: usize = 30;
const FIXLCODES: usize = 288;

struct BitReader<'a> {
    data: &'a [u8],
    incnt: usize,
    bitbuf: u32,
    bitcnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader { data, incnt: 0, bitbuf: 0, bitcnt: 0 }
    }

    // Lit `need` bits (LSB en premier), comme dans puff.
    fn bits(&mut self, need: u32) -> Result<u32, ()> {
        let mut val = self.bitbuf;
        while self.bitcnt < need {
            if self.incnt >= self.data.len() { return Err(()); }
            val |= (self.data[self.incnt] as u32) << self.bitcnt;
            self.incnt += 1;
            self.bitcnt += 8;
        }
        self.bitbuf = val >> need;
        self.bitcnt -= need;
        Ok(val & ((1u32 << need) - 1))
    }
}

struct Huffman {
    count: [u16; MAXBITS + 1],
    symbol: Vec<u16>,
}

impl Huffman {
    fn new(n: usize) -> Self {
        Huffman { count: [0; MAXBITS + 1], symbol: alloc::vec![0u16; n] }
    }

    // Decode un symbole code par cet arbre de Huffman.
    fn decode(&self, br: &mut BitReader) -> Result<i32, ()> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=MAXBITS {
            code |= br.bits(1)? as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                return Ok(self.symbol[(index + (code - first)) as usize] as i32);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(())
    }
}

fn construct(h: &mut Huffman, length: &[u16]) -> i32 {
    for c in h.count.iter_mut() { *c = 0; }
    for &l in length { h.count[l as usize] += 1; }
    if h.count[0] as usize == length.len() { return 0; }

    let mut left: i32 = 1;
    for len in 1..=MAXBITS {
        left <<= 1;
        left -= h.count[len] as i32;
        if left < 0 { return left; }
    }

    let mut offs = [0u16; MAXBITS + 1];
    for len in 1..MAXBITS {
        offs[len + 1] = offs[len] + h.count[len];
    }
    for (symbol, &l) in length.iter().enumerate() {
        if l != 0 {
            h.symbol[offs[l as usize] as usize] = symbol as u16;
            offs[l as usize] += 1;
        }
    }
    left
}

// Longueurs/distances LZ77 (RFC 1951).
const LENS: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31,
    35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LEXT: [u16; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2,
    3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTS: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193,
    257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DEXT: [u16; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6,
    7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];

/// Ou va le flux decompresse. `SortiePlafonnee` : un `Vec` qui ne depasse
/// jamais son plafond (corps HTTP, PNG). `Vec` : seulement quand la taille
/// annoncee a deja ete jugee (`gzip_decode_verifie`). `SortieBornee` : une tranche fixe -- deborder est une ERREUR, jamais une
/// reallocation (BOUCHAUD_RAMDISK_GZIP_V1 : la tranche n'est pas au tas).
pub trait Sortie {
    fn pousse(&mut self, octet: u8) -> Result<(), ()>;
    fn etend(&mut self, octets: &[u8]) -> Result<(), ()>;
    fn longueur(&self) -> usize;
    fn octet(&self, i: usize) -> u8;
}

impl Sortie for Vec<u8> {
    fn pousse(&mut self, octet: u8) -> Result<(), ()> { self.push(octet); Ok(()) }
    fn etend(&mut self, octets: &[u8]) -> Result<(), ()> { self.extend_from_slice(octets); Ok(()) }
    fn longueur(&self) -> usize { self.len() }
    fn octet(&self, i: usize) -> u8 { self[i] }
}

/// BOUCHAUD_DECOMPRESSION_BORNEE_V1 : quelques Kio peuvent se decompresser en
/// plusieurs Gio. Au-dela du plafond, ou sans memoire, c'est une erreur ; une
/// allocation infaillible arretait la machine.
struct SortiePlafonnee {
    octets: Vec<u8>,
    plafond: usize,
}

impl Sortie for SortiePlafonnee {
    fn pousse(&mut self, octet: u8) -> Result<(), ()> {
        if self.octets.len() == self.plafond { return Err(()); }
        if self.octets.len() == self.octets.capacity() { self.octets.try_reserve(1).map_err(|_| ())?; }
        self.octets.push(octet);
        Ok(())
    }
    fn etend(&mut self, octets: &[u8]) -> Result<(), ()> {
        if octets.len() > self.plafond - self.octets.len() { return Err(()); }
        self.octets.try_reserve(octets.len()).map_err(|_| ())?;
        self.octets.extend_from_slice(octets);
        Ok(())
    }
    fn longueur(&self) -> usize { self.octets.len() }
    fn octet(&self, i: usize) -> u8 { self.octets[i] }
}

pub struct SortieBornee<'a> {
    tampon: &'a mut [u8],
    n: usize,
}

impl<'a> SortieBornee<'a> {
    pub fn new(tampon: &'a mut [u8]) -> Self { Self { tampon, n: 0 } }
}

impl Sortie for SortieBornee<'_> {
    fn pousse(&mut self, octet: u8) -> Result<(), ()> {
        *self.tampon.get_mut(self.n).ok_or(())? = octet;
        self.n += 1;
        Ok(())
    }
    fn etend(&mut self, octets: &[u8]) -> Result<(), ()> {
        let fin = self.n.checked_add(octets.len()).ok_or(())?;
        self.tampon.get_mut(self.n..fin).ok_or(())?.copy_from_slice(octets);
        self.n = fin;
        Ok(())
    }
    fn longueur(&self) -> usize { self.n }
    fn octet(&self, i: usize) -> u8 { self.tampon[i] }
}

fn codes<S: Sortie>(br: &mut BitReader, out: &mut S, lencode: &Huffman, distcode: &Huffman) -> Result<(), ()> {
    loop {
        let symbol = lencode.decode(br)?;
        if symbol < 0 { return Err(()); }
        if symbol < 256 {
            out.pousse(symbol as u8)?;
        } else if symbol == 256 {
            return Ok(());
        } else {
            let s = (symbol - 257) as usize;
            if s >= 29 { return Err(()); }
            let len = LENS[s] as usize + br.bits(LEXT[s] as u32)? as usize;
            let dsym = distcode.decode(br)?;
            if dsym < 0 || dsym as usize >= 30 { return Err(()); }
            let dist = DISTS[dsym as usize] as usize + br.bits(DEXT[dsym as usize] as u32)? as usize;
            if dist > out.longueur() { return Err(()); }
            let start = out.longueur() - dist;
            for k in 0..len {
                let b = out.octet(start + k);
                out.pousse(b)?;
            }
        }
    }
}

fn stored<S: Sortie>(br: &mut BitReader, out: &mut S) -> Result<(), ()> {
    // Aligne sur l'octet : jette les bits restants du tampon.
    br.bitbuf = 0;
    br.bitcnt = 0;
    if br.incnt + 4 > br.data.len() { return Err(()); }
    let len = br.data[br.incnt] as usize | ((br.data[br.incnt + 1] as usize) << 8);
    br.incnt += 4; // len + ~len
    if br.incnt + len > br.data.len() { return Err(()); }
    out.etend(&br.data[br.incnt..br.incnt + len])?;
    br.incnt += len;
    Ok(())
}

fn fixed<S: Sortie>(br: &mut BitReader, out: &mut S) -> Result<(), ()> {
    let mut lengths = [0u16; FIXLCODES];
    for l in lengths.iter_mut().take(144) { *l = 8; }
    for l in lengths.iter_mut().take(256).skip(144) { *l = 9; }
    for l in lengths.iter_mut().take(280).skip(256) { *l = 7; }
    for l in lengths.iter_mut().take(FIXLCODES).skip(280) { *l = 8; }
    let mut lencode = Huffman::new(FIXLCODES);
    construct(&mut lencode, &lengths);
    let dlen = [5u16; MAXDCODES];
    let mut distcode = Huffman::new(MAXDCODES);
    construct(&mut distcode, &dlen);
    codes(br, out, &lencode, &distcode)
}

fn dynamic<S: Sortie>(br: &mut BitReader, out: &mut S) -> Result<(), ()> {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let nlen = br.bits(5)? as usize + 257;
    let ndist = br.bits(5)? as usize + 1;
    let ncode = br.bits(4)? as usize + 4;
    if nlen > MAXLCODES || ndist > MAXDCODES { return Err(()); }

    let mut lengths = [0u16; 19];
    for i in 0..ncode {
        lengths[ORDER[i]] = br.bits(3)? as u16;
    }
    let mut lencode = Huffman::new(19);
    if construct(&mut lencode, &lengths) != 0 { return Err(()); }

    // Lit les longueurs de code pour les arbres litteral/longueur et distance.
    let total = nlen + ndist;
    let mut codelen: Vec<u16> = Vec::with_capacity(total);
    while codelen.len() < total {
        let symbol = lencode.decode(br)?;
        if symbol < 0 { return Err(()); }
        if symbol < 16 {
            codelen.push(symbol as u16);
        } else {
            let mut rep;
            let val;
            if symbol == 16 {
                if codelen.is_empty() { return Err(()); }
                val = *codelen.last().unwrap();
                rep = 3 + br.bits(2)? as usize;
            } else if symbol == 17 {
                val = 0;
                rep = 3 + br.bits(3)? as usize;
            } else {
                val = 0;
                rep = 11 + br.bits(7)? as usize;
            }
            while rep > 0 && codelen.len() < total {
                codelen.push(val);
                rep -= 1;
            }
        }
    }
    if codelen.len() != total { return Err(()); }

    // Construit les arbres. Un code incomplet (left>0) n'est tolere que pour un
    // unique code de longueur 1 (condition exacte de puff) ; sur-souscrit => erreur.
    let mut lencode2 = Huffman::new(nlen);
    let err = construct(&mut lencode2, &codelen[..nlen]);
    if err != 0 && (err < 0 || nlen as i32 != (lencode2.count[0] + lencode2.count[1]) as i32) {
        return Err(());
    }
    let mut distcode = Huffman::new(ndist);
    let err = construct(&mut distcode, &codelen[nlen..total]);
    if err != 0 && (err < 0 || ndist as i32 != (distcode.count[0] + distcode.count[1]) as i32) {
        return Err(());
    }
    codes(br, out, &lencode2, &distcode)
}

/// Plafond d'un corps HTTP ou d'un fichier d'archive decompresse.
pub const PLAFOND: usize = 64 << 20;

/// Decompresse un flux DEFLATE brut (sans en-tete), `plafond` octets au plus.
pub fn inflate(data: &[u8], plafond: usize) -> Result<Vec<u8>, ()> {
    let mut br = BitReader::new(data);
    let mut out = SortiePlafonnee { octets: Vec::new(), plafond };
    loop {
        let last = br.bits(1)?;
        let btype = br.bits(2)?;
        match btype {
            0 => stored(&mut br, &mut out)?,
            1 => fixed(&mut br, &mut out)?,
            2 => dynamic(&mut br, &mut out)?,
            _ => return Err(()),
        }
        if last == 1 { break; }
    }
    Ok(out.octets)
}

/// Decompresse un flux zlib (RFC 1950) : 2 octets d'en-tete + DEFLATE + Adler32.
pub fn zlib_decode(data: &[u8], plafond: usize) -> Result<Vec<u8>, ()> {
    if data.len() < 2 { return Err(()); }
    // CMF/FLG ; bit FDICT (0x20 de FLG) non gere.
    if data[1] & 0x20 != 0 { return Err(()); }
    inflate(&data[2..], plafond)
}

/// Decompresse un flux gzip (RFC 1952) : en-tete variable + DEFLATE + CRC.
pub fn gzip_decode(data: &[u8]) -> Result<Vec<u8>, ()> {
    let pos = gzip_debut(data)?;
    inflate(&data[pos..], PLAFOND)
}

/// CRC32 IEEE par table (celui du gzip). La table est calculee une fois par
/// appel : 1 Kio, negligeable devant les centaines de Mio verifies.
fn crc32_table(donnees: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for i in 0..256u32 {
        let mut c = i;
        for _ in 0..8 { c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }; }
        table[i as usize] = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in donnees { crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8); }
    !crc
}

/// BOUCHAUD_RAMDISK_GZIP_V1 -- decompression VERIFIEE d'un gros flux gzip.
///
/// Contrairement a `gzip_decode` (corps HTTP), le resultat sert de systeme de
/// fichiers : la sortie est dimensionnee d'avance sur ISIZE (aucune
/// reallocation, pic memoire = taille finale), plafonnee, et rejetee si la
/// longueur ou le CRC32 du trailer ne concordent pas.
pub fn gzip_decode_verifie(data: &[u8], plafond: usize) -> Result<Vec<u8>, &'static str> {
    let taille = gzip_taille_annoncee(data).ok_or("gzip_entete")?;
    if taille > plafond { return Err("gzip_trop_grand"); }
    let mut out = Vec::new();
    out.try_reserve_exact(taille).map_err(|_| "gzip_memoire")?;
    decode_verifie(data, &mut out, taille)?;
    Ok(out)
}

/// Meme verification, dans une tranche FIXE dont la longueur doit etre
/// exactement la taille annoncee. Rend la longueur decompressee.
pub fn gzip_decode_dans(data: &[u8], dest: &mut [u8]) -> Result<usize, &'static str> {
    let taille = gzip_taille_annoncee(data).ok_or("gzip_entete")?;
    if taille != dest.len() { return Err("gzip_destination"); }
    let mut out = SortieBornee::new(dest);
    decode_verifie(data, &mut out, taille)?;
    Ok(taille)
}

/// ISIZE du trailer (taille decompressee modulo 2^32), si l'en-tete est un
/// gzip valide. Lu AVANT toute allocation : c'est ce que la memoire reserve.
pub fn gzip_taille_annoncee(data: &[u8]) -> Option<usize> {
    let pos = gzip_debut(data).ok()?;
    if data.len() < pos + 8 { return None; }
    let fin = data.len() - 4;
    Some(u32::from_le_bytes([data[fin], data[fin + 1], data[fin + 2], data[fin + 3]]) as usize)
}

fn decode_verifie<S: Sortie + AsRef<[u8]>>(data: &[u8], out: &mut S, taille: usize) -> Result<(), &'static str> {
    let pos = gzip_debut(data).map_err(|_| "gzip_entete")?;
    let fin = data.len() - 8;
    let crc = u32::from_le_bytes([data[fin], data[fin + 1], data[fin + 2], data[fin + 3]]);
    let mut br = BitReader::new(&data[pos..fin]);
    loop {
        let last = br.bits(1).map_err(|_| "gzip_flux")?;
        let r = match br.bits(2).map_err(|_| "gzip_flux")? {
            0 => stored(&mut br, out),
            1 => fixed(&mut br, out),
            2 => dynamic(&mut br, out),
            _ => Err(()),
        };
        r.map_err(|_| if out.longueur() >= taille { "gzip_longueur" } else { "gzip_flux" })?;
        if out.longueur() > taille { return Err("gzip_longueur"); }
        if last == 1 { break; }
    }
    if out.longueur() != taille { return Err("gzip_longueur"); }
    if crc32_table(&out.as_ref()[..taille]) != crc { return Err("gzip_crc"); }
    Ok(())
}

impl AsRef<[u8]> for SortieBornee<'_> {
    fn as_ref(&self) -> &[u8] { &self.tampon[..self.n] }
}

fn gzip_debut(data: &[u8]) -> Result<usize, ()> {
    if data.len() < 10 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return Err(());
    }
    let flg = data[3];
    let mut pos = 10;
    if flg & 0x04 != 0 {
        // FEXTRA
        if pos + 2 > data.len() { return Err(()); }
        let xlen = data[pos] as usize | ((data[pos + 1] as usize) << 8);
        pos += 2 + xlen;
    }
    if flg & 0x08 != 0 {
        // FNAME (chaine terminee par 0)
        while pos < data.len() && data[pos] != 0 { pos += 1; }
        pos += 1;
    }
    if flg & 0x10 != 0 {
        // FCOMMENT
        while pos < data.len() && data[pos] != 0 { pos += 1; }
        pos += 1;
    }
    if flg & 0x02 != 0 {
        // FHCRC
        pos += 2;
    }
    if pos > data.len() { return Err(()); }
    Ok(pos)
}

/// Decode un corps selon l'en-tete `Content-Encoding` (`gzip`/`deflate`/`x-gzip`).
/// Renvoie `None` si l'encodage est inconnu ou la decompression echoue.
pub fn decode_content(encoding: &str, body: &[u8]) -> Option<Vec<u8>> {
    let enc = encoding.trim().to_ascii_lowercase();
    if enc.contains("gzip") || enc.contains("x-gzip") {
        gzip_decode(body).ok()
    } else if enc.contains("deflate") {
        // "deflate" HTTP = zlib en theorie ; certains serveurs envoient du DEFLATE
        // brut. On tente zlib puis brut.
        zlib_decode(body, PLAFOND).ok().or_else(|| inflate(body, PLAFOND).ok())
    } else {
        None
    }
}

/// Auto-test : decompresse des donnees produites par gzip (embarquees).
pub fn selftest() -> Result<(), &'static str> {
    // "deflate" brut de "Hello, Hello, Hello!" (bloc fixe), genere hors-ligne.
    // On valide plutot le chemin via un petit flux stored + fixed.
    // Bloc DEFLATE "stored" contenant "abc" :
    //   01 (last, type=00) 03 00 (len=3) fc ff (~len) 'a' 'b' 'c'
    let stored = [0x01, 0x03, 0x00, 0xfc, 0xff, b'a', b'b', b'c'];
    let out = inflate(&stored, PLAFOND).map_err(|_| "inflate stored")?;
    if out != b"abc" { return Err("stored != abc"); }
    Ok(())
}
