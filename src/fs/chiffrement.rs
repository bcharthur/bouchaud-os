//! BOUCHAUD_CHIFFREMENT_V1, cote noyau : le grand volume (`/home/atelier`) est
//! illisible sans le mot de passe. Le chiffre et l'en-tete : `chiffre_format.rs`.
//!
//! Ce module se tient entre `atelier.rs` et le disque : lui seul sait quels
//! secteurs sont chiffres. Les superblocs et les en-tetes restent en clair ; ils ne
//! disent que des tailles et des dates.
//!
//! # Chiffrer un volume qui sert deja
//!
//! La conversion avance de 8 Mio en 8 Mio pendant qu'on travaille. Avant le secteur
//! `FRONTIERE`, tout est chiffre ; apres, tout est en clair. Chaque tranche va
//! d'abord, chiffree, dans un journal : une coupure la reprend, a l'octet pres.
//! L'espace libre est mis a zero en passant, ce qu'on y avait efface compris.

use super::atelier_format::{self as format, SECTEUR};
use super::chiffre_format::{self as chiffre, Entete, Place, Xts};
use crate::drivers::bloc::{self, Volume};
use crate::kernel::sync::SleepMutex;
use crate::net::security::tls::{chacha, rng, sha256::hmac};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering::*};

/// Les cles du volume ouvert, jusqu'a l'arret de la machine.
static CLES: AtomicPtr<Xts> = AtomicPtr::new(core::ptr::null_mut());
/// Les secteurs de la zone avant celui-ci sont chiffres.
static FRONTIERE: AtomicU64 = AtomicU64::new(0);
/// Impaire pendant qu'une tranche change sur place : qui la lit recommence.
static EPOQUE: AtomicU64 = AtomicU64::new(0);
static ENTETE: SleepMutex<Option<Entete>> = SleepMutex::new(None);

pub const TRANCHE: u64 = 16_384;
/// Entre les blocs gardes et la zone, que rien d'autre n'occupe.
const JOURNAL: u64 = format::ZONE_DEBUT - TRANCHE;
const _: () = assert!(format::CACHE_DEBUT + format::CACHE_BANDES as u64 * format::CACHE_BANDE <= JOURNAL);
/// Secteurs libres traites d'un coup, au plus : 64 Mio. Un enregistrement attend
/// la fin du lot.
const LIBRE_MAX: u64 = 8 * TRANCHE;

fn cles() -> Option<&'static Xts> {
    // SAFETY : pose une seule fois par `pose_cles`, jamais libere.
    unsafe { CLES.load(Acquire).as_ref() }
}

pub fn actif() -> bool { cles().is_some() }

/// `Some(pour cent)` pendant la conversion.
pub fn progression() -> Option<u32> {
    let f = FRONTIERE.load(Relaxed);
    (actif() && f != chiffre::FINI).then(|| (f * 100 / format::ZONE_SECTEURS) as u32)
}

// --- lire et ecrire ------------------------------------------------------------

/// Des `n` secteurs a partir de `lba`, lesquels sont chiffres : `(premier secteur
/// dans la zone, combien)`.
fn chiffres(lba: u64, n: u64, frontiere: u64) -> Option<(u64, usize)> {
    let s = lba.checked_sub(format::ZONE_DEBUT).filter(|s| *s >= format::CONTENU_DEBUT)?;
    let n = frontiere.saturating_sub(s).min(n);
    (n != 0).then_some((s, n as usize * SECTEUR))
}

/// Lit des secteurs entiers, en clair. Rend ceux qui ont ete lus.
pub fn lit(lba: u64, n: usize, sortie: &mut [u8]) -> usize {
    loop {
        let epoque = EPOQUE.load(Acquire);
        // `FINI` deborderait.
        let f = FRONTIERE.load(Acquire).saturating_add(format::ZONE_DEBUT);
        if epoque & 1 != 0 && lba < f.saturating_add(TRANCHE) && lba + n as u64 > f {
            crate::kernel::task::sleep_ticks(1);
            continue;
        }
        let lus = bloc::lit(Volume::DONNEES, lba, n, sortie).blocs();
        let Some(cles) = cles() else { return lus };
        let frontiere = FRONTIERE.load(Acquire);
        let apres = EPOQUE.load(Acquire);
        if apres != epoque && !(epoque & 1 != 0 && apres == epoque + 1) { continue; }
        if let Some((s, octets)) = chiffres(lba, lus.min(n) as u64, frontiere) { cles.dechiffre(s, &mut sortie[..octets]); }
        return lus;
    }
}

/// Ecrit des secteurs entiers. L'appelant tient `atelier::DISQUE` : la frontiere
/// ne bouge pas.
pub fn ecrit(lba: u64, octets: &[u8]) -> bool {
    let n = octets.len() / SECTEUR;
    let Some((cles, (s, a_chiffrer))) = cles().zip(chiffres(lba, n as u64, FRONTIERE.load(Acquire))) else {
        return brut(lba, octets);
    };
    let mut tampon = Vec::new();
    if tampon.try_reserve_exact(a_chiffrer.min(1 << 20)).is_err() { return false; }
    for (i, c) in octets[..a_chiffrer].chunks(1 << 20).enumerate() {
        let de = ((i << 20) / SECTEUR) as u64;
        tampon.clear();
        tampon.extend_from_slice(c);
        cles.chiffre(s + de, &mut tampon);
        if !brut(lba + de, &tampon) { return false; }
    }
    a_chiffrer == octets.len() || brut(lba + (a_chiffrer / SECTEUR) as u64, &octets[a_chiffrer..])
}

fn brut(lba: u64, octets: &[u8]) -> bool {
    let n = octets.len() / SECTEUR;
    n == 0 || bloc::ecrit(Volume::DONNEES, lba, n, octets).blocs() == n
}
fn lit_brut(lba: u64, octets: &mut [u8]) -> bool {
    let n = octets.len() / SECTEUR;
    bloc::lit(Volume::DONNEES, lba, n, octets).blocs() == n
}
fn vidange() -> bool { bloc::vidange_aboutie(Volume::DONNEES) }

// --- en-tete ---------------------------------------------------------------------

/// Les deux exemplaires, l'un apres l'autre : il en reste toujours un entier, et
/// un ancien mot de passe n'ouvre plus rien.
fn ecrit_entete(e: &mut Entete) -> bool {
    e.rang += 1;
    let s = e.encode(format::somme);
    chiffre::ENTETES.iter().all(|&p| brut(format::ZONE_DEBUT + p, &s) && vidange())
}

/// Lit l'en-tete. `Ok(true)` : le volume attend son mot de passe.
pub fn prepare() -> Result<bool, &'static str> {
    let (mut a, mut b) = ([0u8; SECTEUR], [0u8; SECTEUR]);
    if !lit_brut(format::ZONE_DEBUT + chiffre::ENTETES[0], &mut a) || !lit_brut(format::ZONE_DEBUT + chiffre::ENTETES[1], &mut b) {
        return Err("entete_illisible");
    }
    let e = Entete::choisit(&a, &b, format::somme);
    *ENTETE.lock() = e;
    Ok(e.is_some())
}

fn pose_cles(cle: &[u8; chiffre::CLE], frontiere: u64) -> Result<(), &'static str> {
    let x = Xts::neuf(cle).ok_or("processeur_sans_aes")?;
    FRONTIERE.store(frontiere, Release);
    CLES.store(Box::into_raw(Box::new(x)), Release);
    Ok(())
}

/// Presente un mot de passe, ou la cle de secours. `Ok(false)` : ce n'est pas le bon.
pub fn ouvre(secret: &str) -> Result<bool, &'static str> {
    let mut garde = ENTETE.lock();
    if actif() { return Ok(true); }
    let e = garde.as_mut().ok_or("aucun_chiffrement")?;
    if !chiffre::processeur() { return Err("processeur_sans_aes"); }
    let trouve = chiffre::ouvre(0, &e.places[0], secret.as_bytes(), hmac, chacha::open)
        .or_else(|| chiffre::ouvre(1, &e.places[1], &chiffre::lit_secours(secret)?, hmac, chacha::open));
    let Some(mut cle) = trouve else { return Ok(false) };
    // La tranche qu'une coupure a pu laisser a moitie.
    if e.attente != 0 {
        let mut t = vec![0u8; (e.attente as u64).min(TRANCHE) as usize * SECTEUR];
        if !lit_brut(JOURNAL, &mut t) || !brut(format::ZONE_DEBUT + e.frontiere, &t) || !vidange() { return Err("journal_illisible"); }
        (e.frontiere, e.attente) = (e.frontiere + e.attente as u64, 0);
        if !ecrit_entete(e) { return Err("entete"); }
        crate::serial_println!("BOUCHAUD_CHIFFREMENT reprise secteur={}", e.frontiere);
    }
    let r = pose_cles(&cle, e.frontiere);
    chiffre::efface(&mut cle);
    r.map(|()| true)
}

fn place(rang: usize, secret: &[u8], cle: &[u8; chiffre::CLE]) -> Result<Place, &'static str> {
    let (mut sel, mut nonce) = ([0u8; 16], [0u8; 12]);
    rng::fill(&mut sel);
    rng::fill(&mut nonce);
    chiffre::scelle(rang, secret, cle, sel, nonce, hmac, chacha::seal).ok_or("memoire")
}

/// Le mot de passe du compte change : celui du volume le suit.
pub fn change_secret(neuf: &str) -> Result<(), &'static str> {
    let mut garde = ENTETE.lock();
    let (Some(cles), Some(e)) = (cles(), garde.as_mut()) else { return Err("aucun_chiffrement") };
    e.places[0] = place(0, neuf.as_bytes(), cles.maitresse())?;
    if ecrit_entete(e) { Ok(()) } else { Err("disque") }
}

/// Pose les cles et l'en-tete ; rien n'est encore chiffre. Rend la cle de secours,
/// que rien ne garde. L'appelant tient `atelier::DISQUE`.
pub fn commence(secret: &str) -> Result<String, &'static str> {
    let mut garde = ENTETE.lock();
    if garde.is_some() || actif() { return Err("deja_chiffre"); }
    if !chiffre::processeur() { return Err("processeur_sans_aes"); }
    let (mut cle, mut alea) = ([0u8; chiffre::CLE], [0u8; 25]);
    rng::fill(&mut cle);
    rng::fill(&mut alea);
    let secours = chiffre::secours(&alea);
    let valeurs = chiffre::lit_secours(&secours).ok_or("secours")?;
    let mut e = Entete { rang: 0, frontiere: format::CONTENU_DEBUT, attente: 0,
        places: [place(0, secret.as_bytes(), &cle)?, place(1, &valeurs, &cle)?] };
    if !ecrit_entete(&mut e) { return Err("disque"); }
    pose_cles(&cle, e.frontiere)?;
    chiffre::efface(&mut cle);
    *garde = Some(e);
    Ok(secours)
}

// --- conversion --------------------------------------------------------------------

/// Une tranche de plus. `tenues` : les etendues dont le contenu compte, triees.
/// `Ok(true)` : tout est chiffre. L'appelant tient `atelier::DISQUE`.
pub fn avance(tenues: &[(u64, u64)], tampon: &mut [u8]) -> Result<bool, &'static str> {
    let Some(cles) = cles() else { return Err("aucun_chiffrement") };
    let debut = FRONTIERE.load(Acquire);
    if debut == chiffre::FINI { return Ok(true); }
    let mut garde = ENTETE.lock();
    let e = garde.as_mut().ok_or("entete")?;
    let tenu = |de: u64, n: u64| {
        let i = tenues.partition_point(|t| t.0 + t.1 <= de);
        tenues.get(i).is_some_and(|t| t.0 < de + n)
    };
    let (mut f, mut n) = (debut, 0);
    // L'espace libre : ce qu'il gardait d'efface s'en va, et rien n'est a chiffrer.
    while f < format::ZONE_SECTEURS && f - debut < LIBRE_MAX {
        n = TRANCHE.min(format::ZONE_SECTEURS - f);
        if tenu(f, n) { break; }
        let t = &mut tampon[..n as usize * SECTEUR];
        if !lit_brut(format::ZONE_DEBUT + f, t) { return Err("lecture"); }
        if t.iter().any(|&b| b != 0) {
            t.fill(0);
            if !brut(format::ZONE_DEBUT + f, t) { return Err("ecriture"); }
        }
        f += n;
    }
    if f != debut {
        e.frontiere = f;
        if !vidange() || !ecrit_entete(e) { return Err("entete"); }
        FRONTIERE.store(f, Release);
    } else if f < format::ZONE_SECTEURS {
        let t = &mut tampon[..n as usize * SECTEUR];
        if !lit_brut(format::ZONE_DEBUT + f, t) { return Err("lecture"); }
        cles.chiffre(f, t);
        if !brut(JOURNAL, t) || !vidange() { return Err("journal"); }
        e.attente = n as u32;
        if !ecrit_entete(e) { return Err("entete"); }
        EPOQUE.fetch_add(1, AcqRel);
        let pose = brut(format::ZONE_DEBUT + f, t) && vidange();
        if pose { FRONTIERE.store(f + n, Release); }
        EPOQUE.fetch_add(1, AcqRel);
        if !pose { return Err("ecriture"); }
        (e.frontiere, e.attente) = (f + n, 0);
        if !ecrit_entete(e) { return Err("entete"); }
    }
    if FRONTIERE.load(Acquire) < format::ZONE_SECTEURS { return Ok(false); }
    e.frontiere = chiffre::FINI;
    if !ecrit_entete(e) { return Err("entete"); }
    FRONTIERE.store(chiffre::FINI, Release);
    // Le journal garde la derniere tranche, chiffree elle aussi.
    Ok(true)
}
