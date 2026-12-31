// NOTE : commentaires `//` et non `//!` -- ce fichier est inclus tel quel par
// le test hote `tools/fs/test_atelier_format.rs` (`#[path]`).
//
// BOUCHAUD_ATELIER_DURABLE_V1 -- le format des donnees de developpement sur STATE.
//
// La partition STATE d'un systeme installe va jusqu'a la fin du disque, et
// `/persist` n'en occupe que les 128 derniers Mio (2048 entrees). Un depot Git
// en compte des dizaines de milliers. Deux regions fixes du MEME volume, loin
// de la zone `/persist` que l'autre slot sait lire :
//
//   CACHE  blocs des volumes RustRover / Rust, adresses par leur SHA-256.
//          Jamais de confiance : l'index signe dans le noyau reste seul juge.
//   ZONE   `/home/atelier`, en copie sur ecriture : contenus et table vont
//          dans l'espace LIBRE, puis un seul secteur (superbloc) bascule.
//          Une coupure laisse l'ancien etat entier ou le nouveau entier.

use alloc::string::String;
use alloc::vec::Vec;

pub const SECTEUR: usize = 512;

pub const CACHE_DEBUT: u64 = 2048;
pub const CACHE_BANDES: usize = 1024;
/// En-tete (4 Kio) + 8 Mio + 64 Kio : un bloc gzip peut depasser le clair.
pub const CACHE_BANDE: u64 = 8 + 16384 + 128;
pub const CACHE_OCTETS_MAX: usize = (16384 + 128) * SECTEUR;

pub const ZONE_DEBUT: u64 = 20_971_520;
pub const ZONE_SECTEURS: u64 = 134_217_728;
/// Superblocs aux secteurs 0 et 8 de la zone, contenus ensuite.
pub const EMPLACEMENTS: [u64; 2] = [0, 8];
pub const CONTENU_DEBUT: u64 = 16;
/// Un etalement aligne sur 4 Kio evite les lectures-modifications du disque.
pub const ALIGNEMENT: u64 = 8;

pub const ENTREES_MAX: usize = 60_000;
pub const TABLE_MAX: usize = 64 << 20;

const _: () = assert!(CACHE_DEBUT + CACHE_BANDES as u64 * CACHE_BANDE <= ZONE_DEBUT);

/// Le volume peut-il porter les deux regions sans toucher aux `reserve`
/// derniers secteurs (la zone `/persist`) ?
pub fn tient(blocs: u64, reserve: u64) -> bool {
    blocs >= ZONE_DEBUT + ZONE_SECTEURS + reserve
}

const fn table_crc() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}
static CRC: [u32; 256] = table_crc();

pub fn somme(octets: &[u8]) -> u32 {
    let mut s = Somme::default();
    s.ajoute(octets);
    s.fin()
}

/// La meme somme, par tranches.
pub struct Somme(u32);
impl Default for Somme {
    fn default() -> Self { Self(!0) }
}
impl Somme {
    pub fn ajoute(&mut self, octets: &[u8]) {
        for &b in octets {
            self.0 = (self.0 >> 8) ^ CRC[((self.0 ^ b as u32) & 0xff) as usize];
        }
    }
    pub fn fin(self) -> u32 { !self.0 }
}

pub fn secteurs(octets: usize) -> u64 {
    (octets.div_ceil(SECTEUR) as u64).next_multiple_of(ALIGNEMENT)
}

const MAGIE: &[u8; 8] = b"BOATELR1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Superbloc {
    pub generation: u64,
    pub table_lba: u64,
    pub table_octets: u32,
    pub entrees: u32,
    pub somme_table: u32,
    /// Heure du commit, secondes Unix.
    pub date: u64,
    /// Les etats d'avant qui gardent leur place, du plus ancien au plus recent ;
    /// une case vide a une table de zero octet (BOUCHAUD_AVANT_V1).
    pub avant: [Avant; AVANT_MAX],
    /// Contenus et tables sont chiffres, ou en train de l'etre
    /// (BOUCHAUD_CHIFFREMENT_V1).
    pub chiffree: bool,
}

/// Ajoute a la somme d'un superbloc chiffre. Un noyau d'avant le chiffrement y lit
/// donc une zone ABIMEE, ou il n'ecrit rien, et jamais une zone neuve.
const CHIFFREE: u32 = 0x4348_4946;

// BOUCHAUD_AVANT_V1 -- les etats d'avant.
//
// La copie sur ecriture les donne pour rien : l'etat remplace est encore entier
// sur le disque, il suffit de ne pas rendre sa place. Le superbloc en nomme
// jusqu'a douze, dans des octets que les noyaux d'avant ecrivent a zero : ils
// relisent la zone comme toujours et oublient seulement l'historique.
pub const AVANT_MAX: usize = 12;
const AVANT_DEBUT: usize = 48;
const AVANT_TAILLE: usize = 32;
const _: () = assert!(AVANT_DEBUT + AVANT_MAX * AVANT_TAILLE <= SECTEUR - 4);
/// Un etat d'avant au plus par quart d'heure...
pub const AVANT_ECART_S: u64 = 15 * 60;
/// ... et aucun au-dela de deux mois : ce qu'on efface finit par l'etre.
pub const AVANT_AGE_MAX_S: u64 = 60 * 86_400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Avant {
    pub date: u64,
    pub table_lba: u64,
    pub table_octets: u32,
    pub entrees: u32,
    pub somme_table: u32,
}

impl Avant {
    fn encode(&self, s: &mut [u8]) {
        s[..8].copy_from_slice(&self.date.to_le_bytes());
        s[8..16].copy_from_slice(&self.table_lba.to_le_bytes());
        s[16..20].copy_from_slice(&self.table_octets.to_le_bytes());
        s[20..24].copy_from_slice(&self.entrees.to_le_bytes());
        s[24..28].copy_from_slice(&self.somme_table.to_le_bytes());
    }

    /// Une case qui sort des bornes vaut une case vide.
    fn decode(s: &[u8]) -> Avant {
        let a = Avant {
            date: u64_le(s), table_lba: u64_le(&s[8..]), table_octets: u32_le(&s[16..]),
            entrees: u32_le(&s[20..]), somme_table: u32_le(&s[24..]),
        };
        let bon = a.table_octets != 0 && a.table_octets as usize <= TABLE_MAX && a.entrees as usize <= ENTREES_MAX
            && dans_la_zone(a.table_lba, secteurs(a.table_octets as usize));
        if bon { a } else { Avant::default() }
    }
}

/// Faut-il garder l'etat qu'un commit va remplacer ? `dernier` : la date du plus
/// recent deja garde. Une horloge qui recule n'arrete pas l'historique.
pub fn avant_du(dernier: Option<u64>, maintenant: u64) -> bool {
    dernier.is_none_or(|d| maintenant < d || maintenant - d >= AVANT_ECART_S)
}

/// Les rangs a oublier. Au-dela de [`AVANT_MAX`], part celui dont l'absence se
/// voit le moins : l'intervalle qu'il laisse, compare a son age. Il en reste donc
/// beaucoup des dernieres heures et quelques-uns des dernieres semaines.
pub fn avant_a_oublier(dates: &[u64], maintenant: u64) -> Vec<usize> {
    let mut restent: Vec<usize> = (0..dates.len()).filter(|&i| maintenant.saturating_sub(dates[i]) <= AVANT_AGE_MAX_S).collect();
    while restent.len() > AVANT_MAX {
        let trou = |k: usize| dates[restent[k + 1]].saturating_sub(dates[restent[k - 1]]) as u128;
        let age = |k: usize| maintenant.saturating_sub(dates[restent[k]]).max(1) as u128;
        // a/b < c/d, sans division. Le premier et le dernier restent.
        let k = (1..restent.len() - 1).min_by(|&a, &b| (trou(a) * age(b)).cmp(&(trou(b) * age(a)))).unwrap_or(0);
        restent.remove(k);
    }
    (0..dates.len()).filter(|i| !restent.contains(i)).collect()
}

impl Superbloc {
    /// L'etat commis ici, tel qu'on le gardera une fois remplace.
    pub fn comme_avant(&self) -> Avant {
        Avant { date: self.date, table_lba: self.table_lba, table_octets: self.table_octets, entrees: self.entrees, somme_table: self.somme_table }
    }

    pub fn encode(&self) -> [u8; SECTEUR] {
        let mut s = [0u8; SECTEUR];
        s[..8].copy_from_slice(MAGIE);
        s[8..16].copy_from_slice(&self.generation.to_le_bytes());
        s[16..24].copy_from_slice(&self.table_lba.to_le_bytes());
        s[24..28].copy_from_slice(&self.table_octets.to_le_bytes());
        s[28..32].copy_from_slice(&self.entrees.to_le_bytes());
        s[32..36].copy_from_slice(&self.somme_table.to_le_bytes());
        s[36..44].copy_from_slice(&self.date.to_le_bytes());
        for (i, a) in self.avant.iter().enumerate() {
            a.encode(&mut s[AVANT_DEBUT + i * AVANT_TAILLE..]);
        }
        let c = somme(&s[..SECTEUR - 4]) ^ if self.chiffree { CHIFFREE } else { 0 };
        s[SECTEUR - 4..].copy_from_slice(&c.to_le_bytes());
        s
    }

    pub fn decode(s: &[u8]) -> Option<Superbloc> {
        if s.len() != SECTEUR || &s[..8] != MAGIE { return None; }
        let chiffree = match u32_le(&s[SECTEUR - 4..]) ^ somme(&s[..SECTEUR - 4]) { 0 => false, CHIFFREE => true, _ => return None };
        let b = Superbloc {
            generation: u64_le(&s[8..]),
            table_lba: u64_le(&s[16..]),
            table_octets: u32_le(&s[24..]),
            entrees: u32_le(&s[28..]),
            somme_table: u32_le(&s[32..]),
            date: u64_le(&s[36..]),
            avant: core::array::from_fn(|i| Avant::decode(&s[AVANT_DEBUT + i * AVANT_TAILLE..])),
            chiffree,
        };
        (b.table_octets as usize <= TABLE_MAX
            && b.entrees as usize <= ENTREES_MAX
            && dans_la_zone(b.table_lba, secteurs(b.table_octets as usize)))
        .then_some(b)
    }
}

/// Ce que les deux emplacements de superbloc disent de la zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etat {
    /// Aucune trace de ce format : la zone n'a jamais servi.
    Neuf,
    Valide(usize, Superbloc),
    /// La magie est la, aucun superbloc n'est valide : ne rien ecrire.
    Abime,
}

pub fn etat(a: &[u8], b: &[u8]) -> Etat {
    match (Superbloc::decode(a), Superbloc::decode(b)) {
        (Some(x), Some(y)) if y.generation > x.generation => Etat::Valide(1, y),
        (Some(x), _) => Etat::Valide(0, x),
        (None, Some(y)) => Etat::Valide(1, y),
        (None, None) if a.starts_with(MAGIE) || b.starts_with(MAGIE) => Etat::Abime,
        (None, None) => Etat::Neuf,
    }
}

fn dans_la_zone(lba: u64, n: u64) -> bool {
    lba >= CONTENU_DEBUT && lba % ALIGNEMENT == 0 && n <= ZONE_SECTEURS && lba <= ZONE_SECTEURS - n
}

fn u16_le(o: &[u8]) -> u16 { u16::from_le_bytes([o[0], o[1]]) }
fn u32_le(o: &[u8]) -> u32 { u32::from_le_bytes([o[0], o[1], o[2], o[3]]) }
fn u64_le(o: &[u8]) -> u64 { u32_le(o) as u64 | (u32_le(&o[4..]) as u64) << 32 }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Etendue {
    pub lba: u64,
    pub octets: u64,
    pub somme: u32,
}

// BOUCHAUD_IDENTIFIANTS_ATELIER_V1 -- jetons de connexion gardes sur STATE.
//
// Claude Code, `gh` et Codex rangent leur jeton en clair sous la racine de
// l'atelier. Le disque n'est pas chiffre : on ne peut pas les y rendre
// illisibles, mais on peut (1) ne jamais les ecrire avec un mode plus large que
// 0600 / 0700 pour leurs dossiers, quel que soit celui que l'outil a laisse, et
// (2) ne pas persister les copies que personne n'a demandees (`.git-credentials`,
// `.netrc` : `gh auth git-credential` suffit). Fonctions pures, testees sur hote.
pub const FICHIERS_SECRETS: &[&str] = &[".claude/.credentials.json", ".claude.json", ".config/gh/hosts.yml", ".codex/auth.json"];
pub const DOSSIERS_SECRETS: &[&str] = &[".claude", ".config/gh", ".codex"];
pub const COPIES_REFUSEES: &[&str] = &[".git-credentials", ".netrc"];

/// Mode a ecrire pour `chemin` (relatif a la racine) : jamais plus large que
/// 0600 pour un fichier secret ni 0700 pour son dossier.
pub fn mode_identifiant(chemin: &str, dossier: bool, mode: u16) -> u16 {
    let liste = if dossier { DOSSIERS_SECRETS } else { FICHIERS_SECRETS };
    if liste.contains(&chemin) {
        mode & if dossier { 0o700 } else { 0o600 }
    } else {
        mode
    }
}

/// Copie en clair d'un identifiant que la persistance n'ecrit pas.
pub fn copie_refusee(chemin: &str) -> bool {
    COPIES_REFUSEES.contains(&chemin)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entree {
    /// Relatif a la racine, jamais vide, sans `.` ni `..`.
    pub chemin: String,
    pub dossier: bool,
    pub mode: u16,
    pub uid: u16,
    pub gid: u16,
    pub mtime: u64,
    pub mtime_ns: u32,
    pub contenu: Etendue,
}

const FIXE: usize = 2 + 1 + 2 + 2 + 2 + 8 + 4 + 8 + 8 + 4;

pub fn encode_table(entrees: &[Entree]) -> Option<Vec<u8>> {
    let mut t = Vec::with_capacity(entrees.len() * 96);
    for e in entrees {
        t.extend_from_slice(&u16::try_from(e.chemin.len()).ok()?.to_le_bytes());
        t.push(e.dossier as u8);
        for v in [e.mode, e.uid, e.gid] {
            t.extend_from_slice(&v.to_le_bytes());
        }
        t.extend_from_slice(&e.mtime.to_le_bytes());
        t.extend_from_slice(&e.mtime_ns.to_le_bytes());
        t.extend_from_slice(&e.contenu.lba.to_le_bytes());
        t.extend_from_slice(&e.contenu.octets.to_le_bytes());
        t.extend_from_slice(&e.contenu.somme.to_le_bytes());
        t.extend_from_slice(e.chemin.as_bytes());
    }
    (entrees.len() <= ENTREES_MAX && t.len() <= TABLE_MAX).then_some(t)
}

pub fn chemin_valide(c: &str) -> bool {
    !c.is_empty() && !c.contains('\0') && c.split('/').all(|m| !m.is_empty() && m != "." && m != "..")
}

pub fn decode_table(mut t: &[u8], nombre: usize) -> Option<Vec<Entree>> {
    let mut sortie = Vec::with_capacity(nombre.min(ENTREES_MAX));
    for _ in 0..nombre {
        let n = u16_le(t.get(..FIXE)?) as usize;
        let chemin = core::str::from_utf8(t.get(FIXE..FIXE + n)?).ok()?;
        let e = Entree {
            chemin: String::from(chemin),
            dossier: t[2] != 0,
            mode: u16_le(&t[3..]),
            uid: u16_le(&t[5..]),
            gid: u16_le(&t[7..]),
            mtime: u64_le(&t[9..]),
            mtime_ns: u32_le(&t[17..]),
            contenu: Etendue { lba: u64_le(&t[21..]), octets: u64_le(&t[29..]), somme: u32_le(&t[37..]) },
        };
        let o = e.contenu.octets;
        if !chemin_valide(chemin)
            || e.dossier && o != 0
            || o > ZONE_SECTEURS * SECTEUR as u64
            || o != 0 && !dans_la_zone(e.contenu.lba, secteurs(o as usize))
        {
            return None;
        }
        sortie.push(e);
        t = &t[FIXE + n..];
    }
    t.is_empty().then_some(sortie)
}

/// Les etendues de plusieurs etats, chacune une fois : deux etats partagent
/// tout ce qui n'a pas change entre eux.
pub fn etendues_uniques<'a>(etats: impl Iterator<Item = &'a [(u64, u64)]>) -> Vec<(u64, u64)> {
    let mut v = Vec::new();
    for e in etats { v.extend_from_slice(e); }
    v.sort_unstable();
    v.dedup();
    v
}

/// L'espace libre d'une transaction : tout ce que l'etat COMMIS n'occupe pas.
pub struct Allocateur {
    /// Trous `(debut, longueur)`, tries.
    trous: Vec<(u64, u64)>,
}

impl Allocateur {
    /// `None` si deux etendues commises se recouvrent : la table ment.
    pub fn depuis(mut occupees: Vec<(u64, u64)>) -> Option<Self> {
        occupees.retain(|&(_, n)| n != 0);
        occupees.sort_unstable();
        let mut trous = Vec::new();
        let mut libre = CONTENU_DEBUT;
        for (lba, n) in occupees {
            if lba < libre || !dans_la_zone(lba, n) {
                return None;
            }
            if lba > libre {
                trous.push((libre, lba - libre));
            }
            libre = lba + n;
        }
        if libre < ZONE_SECTEURS {
            trous.push((libre, ZONE_SECTEURS - libre));
        }
        Some(Self { trous })
    }

    pub fn alloue(&mut self, n: u64) -> Option<u64> {
        let n = n.next_multiple_of(ALIGNEMENT);
        if n == 0 {
            return Some(0);
        }
        let i = self.trous.iter().position(|t| t.1 >= n)?;
        let lba = self.trous[i].0;
        if self.trous[i].1 == n {
            self.trous.remove(i);
        } else {
            self.trous[i] = (lba + n, self.trous[i].1 - n);
        }
        Some(lba)
    }
}

// --- Cache de blocs ----------------------------------------------------------

const MAGIE_CACHE: &[u8; 8] = b"BOCACHE1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bande {
    pub empreinte: [u8; 32],
    pub octets: u32,
    /// Ordre d'ecriture : la plus ancienne bande est remplacee la premiere.
    pub rang: u64,
}

impl Bande {
    pub fn encode(&self) -> [u8; SECTEUR] {
        let mut s = [0u8; SECTEUR];
        s[..8].copy_from_slice(MAGIE_CACHE);
        s[8..40].copy_from_slice(&self.empreinte);
        s[40..44].copy_from_slice(&self.octets.to_le_bytes());
        s[44..52].copy_from_slice(&self.rang.to_le_bytes());
        let c = somme(&s[..52]);
        s[52..56].copy_from_slice(&c.to_le_bytes());
        s
    }

    pub fn decode(s: &[u8]) -> Option<Bande> {
        if s.len() < 56 || &s[..8] != MAGIE_CACHE || u32_le(&s[52..]) != somme(&s[..52]) {
            return None;
        }
        let mut empreinte = [0u8; 32];
        empreinte.copy_from_slice(&s[8..40]);
        let octets = u32_le(&s[40..]);
        (octets != 0 && octets as usize <= CACHE_OCTETS_MAX)
            .then_some(Bande { empreinte, octets, rang: u64_le(&s[44..]) })
    }
}

pub fn bande_lba(i: usize) -> u64 {
    CACHE_DEBUT + i as u64 * CACHE_BANDE
}

/// Bande a ecrire : une vide, sinon la plus ancienne dont rien ne se sert,
/// sinon la plus ancienne. Sans `sert`, des mises a jour repetees du volume
/// « outils » finissaient par chasser les blocs de l'IDE.
pub fn bande_a_remplacer(bandes: &[Option<Bande>], sert: &dyn Fn(&[u8; 32]) -> bool) -> usize {
    bandes
        .iter()
        .enumerate()
        .min_by_key(|(_, b)| b.map_or((false, 0), |b| (sert(&b.empreinte), b.rang + 1)))
        .map_or(0, |(i, _)| i)
}
