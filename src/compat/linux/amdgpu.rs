//! `/dev/dri/renderD128` pour le GPU AMD : la part de l'interface `amdgpu` que
//! le pilote OpenGL de Mesa (radeonsi) emploie. Rien n'est emule : un appel non
//! servi est refuse, et l'application se rabat sur le processeur.
//!
//! Structures : amdgpu_drm.h et drm.h (MIT). Moteur : `drivers::amd::clients`.

use super::{errno, fault_in_user_range, user_read, user_write};
use crate::drivers::amd::clients::{self, Client, Refus, Travail};
use crate::drivers::amd::espace::{mode_de_cache, ECRIT, EXECUTE, LIT, PAGE};
use crate::kernel::fd::{FdKind, FileDesc};
use crate::kernel::task;
use crate::kernel::timer::monotonic_ns;
use alloc::vec::Vec;

const ECANCELED: i64 = 125;
const ETIME: i64 = 62;
/// Les adresses sont signees sur 48 bits.
const ADRESSE: u64 = (1 << 48) - 1;
/// Un objet se projette a `numero << 32`.
const RANG: u32 = 32;
const OBJET_MAX: u64 = 1 << 30;

fn m32(b: &[u8], o: usize) -> u32 { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) }
fn m64(b: &[u8], o: usize) -> u64 { u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) }
fn pose32(b: &mut [u8], o: usize, v: u32) { b[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
fn pose64(b: &mut [u8], o: usize, v: u64) { b[o..o + 8].copy_from_slice(&v.to_le_bytes()); }

type Issue = Result<i64, i64>;
fn refus(r: Refus) -> i64 {
    -match r {
        Refus::Absent => errno::ENODEV,
        Refus::Plein => errno::ENOMEM,
        Refus::Inconnu => errno::ENOENT,
        Refus::Invalide => errno::EINVAL,
        Refus::Occupe => errno::EBUSY,
        Refus::Perdu => ECANCELED,
    }
}
fn lis(a: u64, n: usize) -> Result<Vec<u8>, i64> { user_read(a, n).ok_or(-errno::EFAULT) }
fn rends(a: u64, b: &[u8]) -> Issue {
    if fault_in_user_range(a, b.len(), true) && user_write(a, b) { Ok(0) } else { Err(-errno::EFAULT) }
}

/// Attend un travail jusqu'a `fin` (horloge monotone, ns). Vrai : fini.
fn attend(t: Travail, fin: u64) -> Result<bool, i64> {
    let debut = monotonic_ns();
    loop {
        if clients::fini(t) { return Ok(true); }
        let ici = monotonic_ns();
        if ici >= fin { return Ok(false); }
        // Les travaux courts finissent avant qu'un sommeil ne soit utile.
        if ici - debut < 100_000 { core::hint::spin_loop(); continue; }
        if task::sleep_ns_signalable((fin - ici).min(500_000)).is_some() { return Err(-errno::EINTR); }
    }
}
/// Repete ce que le GPU, encore occupe par ce client, fait refuser.
fn sans_occupation<R>(t: impl Fn() -> Travail, f: impl Fn() -> Result<R, Refus>) -> Result<R, i64> {
    let mut encore = false;
    loop {
        match f() {
            Err(Refus::Occupe) => {
                attend(t(), u64::MAX)?;
                // Occupe pour une autre raison (anneau en relance) : ceder le
                // coeur, et rester interruptible.
                if encore && task::sleep_ns_signalable(200_000).is_some() { return Err(-errno::EINTR); }
                encore = true;
            }
            r => return r.map_err(refus),
        }
    }
}

pub(super) fn ioctl(c: &Client, requete: u32, a: u64) -> i64 {
    // Sens et taille compris, comme Linux les compare a sa table.
    let r = match (requete >> 8 & 0xff, requete & 0xff, (requete >> 16 & 0x3fff) as usize) {
        (0x64, 0x00, 64) => version(a),
        (0x64, 0x0c, 16) => capacite(a),
        (0x64, 0x09, 8) => lis(a, 8).and_then(|b| sans_occupation(|| c.dernier(), || c.ferme(m32(&b, 0))).map(|_| 0)),
        (0x64, 0xbf, 8) => synchro_neuve(c, a),
        (0x64, 0xc0, 8) => lis(a, 8).and_then(|b| c.retire_synchro(m32(&b, 0)).map(|_| 0).map_err(refus)),
        (0x64, 0xc1, 16) => synchro_en_fd(c, a),
        (0x64, 0xc2, 16) => fd_en_synchro(c, a),
        (0x64, 0xc3, 40) => synchro_attend(c, a),
        (0x64, n @ (0xc4 | 0xc5), 16) => synchro_pose(c, a, n == 0xc5),
        (0x64, 0x40, 32) => cree(c, a),
        (0x64, 0x41, 8) => lis(a, 8).and_then(|b| {
            let n = m32(&b, 0);
            c.objet(n, |_| ()).map_err(refus)?;
            rends(a, &((n as u64) << RANG).to_le_bytes())
        }),
        (0x64, 0x42, 16) => contexte(c, a),
        (0x64, 0x44, 24) => soumet(c, a),
        (0x64, 0x45, 32) => info(a),
        (0x64, 0x46, 288) => notes(c, a),
        (0x64, 0x47, 16) => lis(a, 16).and_then(|b| {
            c.objet(m32(&b, 0), |_| ()).map_err(refus)?;
            let fini = attend(c.dernier(), echeance(m64(&b, 8)))?;
            let mut s = [0u8; 16];
            pose32(&mut s, 0, !fini as u32);
            rends(a, &s)
        }),
        // Linux 6.12 y a ajoute trois champs ; Mesa 25.0 en connait la forme courte.
        (0x64, 0x48, 40 | 64) => adresse(c, a),
        (0x64, 0x49, 32) => lis(a, 32).and_then(|b| {
            if !c.a_contexte(m32(&b, 28)) { return Err(-errno::EINVAL); }
            let fini = attend(c.travail(m64(&b, 0)), echeance(m64(&b, 8)))?;
            rends(a, &(!fini as u64).to_le_bytes())
        }),
        (0x64, 0x50, 16) => operation(c, a),
        (0x64, 0x52, 24) => attend_plusieurs(c, a),
        _ => {
            crate::serial_println!("BOUCHAUD_AMDGPU appel_non_servi={:#x}", requete);
            Err(-errno::EINVAL)
        }
    };
    r.unwrap_or_else(|e| e)
}

/// `amdgpu_gem_timeout` : negatif, sans limite.
fn echeance(t: u64) -> u64 { if (t as i64) < 0 { u64::MAX } else { t } }

fn version(a: u64) -> Issue {
    let mut b = lis(a, 64)?;
    // 3.49, Linux 6.1 : ce que Mesa y suppose est servi ou refuse ici.
    b[..16].fill(0);
    pose32(&mut b, 0, 3);
    pose32(&mut b, 4, 49);
    for (i, t) in [&b"amdgpu"[..], b"20150101", b"AMD GPU"].iter().enumerate() {
        let (n, ou) = (m64(&b, 16 + 16 * i), m64(&b, 24 + 16 * i));
        let n = n.min(t.len() as u64) as usize;
        if ou != 0 && n != 0 { rends(ou, &t[..n])?; }
        pose64(&mut b, 16 + 16 * i, t.len() as u64);
    }
    rends(a, &b)
}
fn capacite(a: u64) -> Issue {
    let mut b = lis(a, 16)?;
    let v = match m64(&b, 0) {
        // Horloge monotone, objets de synchronisation.
        6 | 0x13 => 1,
        // Partage entre processus et chronologies : pas encore.
        5 | 0x14 => 0,
        _ => return Err(-errno::EINVAL),
    };
    pose64(&mut b, 8, v);
    rends(a, &b)
}

fn synchro_neuve(c: &Client, a: u64) -> Issue {
    let mut b = lis(a, 8)?;
    if m32(&b, 4) & !1 != 0 { return Err(-errno::EINVAL); }
    let n = c.synchro(m32(&b, 4) & 1 != 0).map_err(refus)?;
    pose32(&mut b, 0, n);
    rends(a, &b)
}
fn numeros(ou: u64, n: u32) -> Result<Vec<u32>, i64> {
    if n == 0 || n > 1024 { return Err(-errno::EINVAL); }
    Ok(lis(ou, 4 * n as usize)?.chunks_exact(4).map(|m| m32(m, 0)).collect())
}
fn synchro_pose(c: &Client, a: u64, signale: bool) -> Issue {
    let b = lis(a, 16)?;
    for n in numeros(m64(&b, 0), m32(&b, 8))? {
        c.pose_synchro(n, signale.then(Travail::default)).map_err(refus)?;
    }
    Ok(0)
}
/// `sync_file` : le travail qui signalera la synchronisation, dans un
/// descripteur. RADV deplace ainsi un semaphore d'une file a l'autre des que la
/// sienne soumet depuis un fil a part ; refuse, l'application perd la carte
/// (`VK_ERROR_DEVICE_LOST`).
fn synchro_en_fd(c: &Client, a: u64) -> Issue {
    let mut b = lis(a, 16)?;
    // Sans ce drapeau, c'est la synchronisation elle-meme qui se partagerait
    // entre processus : pas servi, et non annonce (`capacite`).
    if m32(&b, 4) != 1 { return Err(-errno::EINVAL); }
    let travail = c.lit_synchro(m32(&b, 0)).map_err(refus)?.ok_or(-errno::EINVAL)?;
    let fd = descripteur(travail)?;
    pose32(&mut b, 8, fd as u32);
    rends(a, &b).inspect_err(|_| referme(fd))
}
fn fd_en_synchro(c: &Client, a: u64) -> Issue {
    let b = lis(a, 16)?;
    if m32(&b, 4) != 1 { return Err(-errno::EINVAL); }
    let travail = travail_du_fd(m32(&b, 8) as i32)?;
    c.pose_synchro(m32(&b, 0), Some(travail)).map(|_| 0).map_err(refus)
}
fn descripteur(travail: Travail) -> Result<i32, i64> {
    let mut d = FileDesc::new(FdKind::GpuTravail(travail));
    d.cloexec = true;
    match super::processus_courant().files.installe(d) {
        fd @ 0.. => Ok(fd),
        refus => Err(refus as i64),
    }
}
fn referme(fd: i32) { super::processus_courant().files.lock().close(fd); }
fn travail_du_fd(fd: i32) -> Result<Travail, i64> {
    match super::processus_courant().files.lock().get(fd).map(|d| d.kind.clone()) {
        Some(FdKind::GpuTravail(t)) => Ok(t),
        Some(_) => Err(-errno::EINVAL),
        None => Err(-errno::EBADF),
    }
}
/// Les appels sur un `sync_file` : `SYNC_IOC_MERGE` seulement.
pub(super) fn ioctl_travail(travail: Travail, requete: u32, a: u64) -> i64 {
    if requete != 0xc030_3e03 { return -errno::EINVAL; }
    let fusionne = || -> Issue {
        let mut b = lis(a, 48)?;
        if m64(&b, 40) != 0 { return Err(-errno::EINVAL); }
        // Un seul anneau, dans l'ordre : le plus recent finit le dernier.
        let fd = descripteur(travail.dernier_de(travail_du_fd(m32(&b, 32) as i32)?))?;
        pose32(&mut b, 36, fd as u32);
        rends(a, &b).inspect_err(|_| referme(fd))
    };
    fusionne().unwrap_or_else(|e| e)
}
fn synchro_attend(c: &Client, a: u64) -> Issue {
    let mut b = lis(a, 40)?;
    let (fin, drapeaux) = (echeance(m64(&b, 8).min(i64::MAX as u64)), m32(&b, 20));
    // 1 : toutes ; 2 : attendre aussi celles que rien ne signale encore.
    if drapeaux & !3 != 0 { return Err(-errno::EINVAL); }
    let ns = numeros(m64(&b, 0), m32(&b, 16))?;
    loop {
        let mut finies = 0;
        for (i, n) in ns.iter().enumerate() {
            let fini = match c.lit_synchro(*n).map_err(refus)? {
                Some(t) => clients::fini(t),
                None if drapeaux & 2 != 0 => false,
                None => return Err(-errno::EINVAL),
            };
            if fini {
                finies += 1;
                if drapeaux & 1 == 0 { pose32(&mut b, 24, i as u32); return rends(a, &b); }
            }
        }
        if finies == ns.len() { pose32(&mut b, 24, 0); return rends(a, &b); }
        let ici = monotonic_ns();
        if ici >= fin { return Err(-ETIME); }
        if task::sleep_ns_signalable((fin - ici).min(300_000)).is_some() { return Err(-errno::EINTR); }
    }
}

fn cree(c: &Client, a: u64) -> Issue {
    let b = lis(a, 32)?;
    let demande: [u64; 4] = core::array::from_fn(|i| m64(&b, 8 * i));
    let [octets, aligne, domaines, drapeaux] = demande;
    // Memoire du processeur, de la carte ou graphique : la meme sur cette puce.
    // Les memoires speciales (GDS, GWS, OA) n'existent pas ici.
    // Bit 10 : memoire chiffree (TMZ), jamais reglee.
    if octets == 0 || octets > OBJET_MAX || drapeaux & 1 << 10 != 0 || domaines & 7 == 0 || domaines & !7 != 0 || (aligne != 0 && !aligne.is_power_of_two()) || aligne > 1 << 24 {
        return Err(-errno::EINVAL);
    }
    let n = c.cree(octets, aligne, demande).map_err(refus)?;
    let mut s = [0u8; 32];
    pose32(&mut s, 0, n);
    rends(a, &s).inspect_err(|_| { let _ = c.ferme(n); })
}
/// `mmap` sur le noeud : decalage dans l'objet, ce qui tient la memoire, et si
/// elle passe par les caches.
pub(super) fn projette(c: &Client, decalage: u64, octets: u64) -> Result<(u64, crate::kernel::vmm::BailGpu, bool), i64> {
    let depuis = decalage & ((1 << RANG) - 1);
    let mem = c.objet((decalage >> RANG) as u32, |o| o.mem.clone()).map_err(refus)?;
    if depuis.checked_add(octets).is_none_or(|f| f > mem.octets) { return Err(-errno::EINVAL); }
    let en_cache = mem.en_cache();
    Ok((depuis, mem, en_cache))
}
fn operation(c: &Client, a: u64) -> Issue {
    let b = lis(a, 16)?;
    let demande = c.objet(m32(&b, 0), |o| o.demande).map_err(refus)?;
    match m32(&b, 4) {
        0 => {
            let mut s = [0u8; 32];
            for (i, v) in demande.iter().enumerate() { pose64(&mut s, 8 * i, *v); }
            rends(m64(&b, 8), &s)
        }
        // Ou le placer : une seule memoire, rien a deplacer.
        1 => Ok(0),
        _ => Err(-errno::EINVAL),
    }
}
/// Drapeaux, pavage, taille et 64 mots que l'application note sur son image.
fn notes(c: &Client, a: u64) -> Issue {
    let mut b = lis(a, 288)?;
    match m32(&b, 4) {
        1 if m32(&b, 24) <= 256 => c.objet(m32(&b, 0), |o| o.notes = b[8..].to_vec()).map(|_| 0).map_err(refus),
        2 => {
            let n = c.objet(m32(&b, 0), |o| o.notes.clone()).map_err(refus)?;
            b[8..].fill(0);
            b[8..8 + n.len()].copy_from_slice(&n);
            rends(a, &b)
        }
        _ => Err(-errno::EINVAL),
    }
}
fn adresse(c: &Client, a: u64) -> Issue {
    let b = lis(a, 40)?;
    let (n, operation, drapeaux) = (m32(&b, 0), m32(&b, 8), m32(&b, 12));
    let (ou, depuis, octets) = (m64(&b, 16) & ADRESSE, m64(&b, 24), m64(&b, 32));
    if (ou | depuis | octets) % PAGE != 0 || octets == 0 || octets > OBJET_MAX || ou.checked_add(octets).is_none_or(|f| f > 1 << 48) {
        return Err(-errno::EINVAL);
    }
    let cache = || sans_occupation(|| c.dernier(), || c.cache(ou, octets));
    match operation {
        1 | 4 => {
            // Pages sans memoire (PRT) : non servies.
            if drapeaux & 0x10 != 0 || drapeaux & 2 == 0 { return Err(-errno::EINVAL); }
            if operation == 4 { match cache() { Ok(()) | Err(-2) => {} Err(e) => return Err(e) } }
            let droits = LIT | if drapeaux & 4 != 0 { ECRIT } else { 0 } | if drapeaux & 8 != 0 { EXECUTE } else { 0 }
                | mode_de_cache(drapeaux).ok_or(-errno::EINVAL)?;
            c.montre(n, ou, depuis, octets, droits).map(|_| 0).map_err(refus)
        }
        2 | 3 => cache().map(|_| 0),
        _ => Err(-errno::EINVAL),
    }
}

fn contexte(c: &Client, a: u64) -> Issue {
    let b = lis(a, 16)?;
    let mut s = [0u8; 16];
    let n = m32(&b, 8);
    match m32(&b, 0) {
        1 => pose32(&mut s, 0, c.contexte().map_err(refus)?),
        2 if c.oublie_contexte(n) => {}
        // Etat : perdu avec l'anneau (« innocent » : la cause n'est pas attribuee).
        3 | 4 if c.a_contexte(n) => if c.perdu() {
            if m32(&b, 0) == 3 { pose32(&mut s, 12, 2) } else { pose64(&mut s, 0, 1 | 2) }
        },
        // Cadence demandee : aucune particuliere.
        5 if c.a_contexte(n) => {}
        6 if c.a_contexte(n) && m32(&b, 4) == 0 => {}
        _ => return Err(-errno::EINVAL),
    }
    rends(a, &s)
}

fn soumet(c: &Client, a: u64) -> Issue {
    let b = lis(a, 24)?;
    let (ctx, n) = (m32(&b, 0), m32(&b, 8) as usize);
    if !c.a_contexte(ctx) || m32(&b, 12) != 0 || n == 0 || n > 64 { return Err(-errno::EINVAL); }
    let (mut tampons, mut note, mut signale) = (Vec::new(), None, Vec::new());
    for p in lis(m64(&b, 16), 8 * n)?.chunks_exact(8) {
        let morceau = lis(m64(p, 0), 16)?;
        let mots = m32(&morceau, 4) as usize;
        if mots == 0 || mots > 1 << 16 { return Err(-errno::EINVAL); }
        let d = lis(m64(&morceau, 8), 4 * mots)?;
        match m32(&morceau, 0) {
            1 if mots >= 8 => {
                // Un seul anneau : le graphique execute aussi le calcul (type 1).
                // Ni moteur constant ni reprise. Drapeau 8, « ecrire sans invalider » :
                // notre borne invalide toujours, donc fait plus que demande.
                if m32(&d, 20) > 1 || m32(&d, 24) != 0 || m32(&d, 28) != 0 || m32(&d, 4) & !(2 | 8 | 16 | 64) != 0 { return Err(-errno::EINVAL); }
                tampons.push((m64(&d, 8) & ADRESSE, m32(&d, 16)));
            }
            2 if mots >= 2 => note = Some((m32(&d, 0), m32(&d, 4))),
            // Un seul anneau, dans l'ordre : ce qui est deja confie passera avant.
            3 | 7 => {}
            4 => for s in d.chunks_exact(4) {
                c.lit_synchro(m32(s, 0)).map_err(refus)?.ok_or(-errno::EINVAL)?;
            },
            5 if signale.len() + mots > 1 << 16 => return Err(-errno::EINVAL),
            5 => for s in d.chunks_exact(4) {
                c.lit_synchro(m32(s, 0)).map_err(refus)?;
                signale.push(m32(s, 0));
            },
            // Quels objets servent : tous ceux du client restent en place.
            6 => {}
            _ => return Err(-errno::EINVAL),
        }
    }
    let t = loop {
        match c.soumet(&tampons, note) {
            Err(Refus::Occupe) => { if task::sleep_ns_signalable(200_000).is_some() { return Err(-errno::EINTR); } clients::avance(); }
            r => break r.map_err(refus)?,
        }
    };
    for s in signale { c.pose_synchro(s, Some(t)).map_err(refus)?; }
    rends(a, &(t.numero as u64).to_le_bytes())
}
fn attend_plusieurs(c: &Client, a: u64) -> Issue {
    let b = lis(a, 24)?;
    let (n, toutes, fin) = (m32(&b, 8) as usize, m32(&b, 12) != 0, echeance(m64(&b, 16)));
    if n == 0 || n > 256 { return Err(-errno::EINVAL); }
    let bornes: Vec<Travail> = lis(m64(&b, 0), 24 * n)?.chunks_exact(24).map(|f| c.travail(m64(f, 16))).collect();
    let mut s = [0u8; 8];
    if toutes {
        for t in &bornes { if !attend(*t, fin)? { return rends(a, &s); } }
        pose32(&mut s, 0, 1);
        return rends(a, &s);
    }
    loop {
        if let Some(i) = bornes.iter().position(|t| clients::fini(*t)) {
            pose32(&mut s, 0, 1);
            pose32(&mut s, 4, i as u32);
            return rends(a, &s);
        }
        let ici = monotonic_ns();
        if ici >= fin { return rends(a, &s); }
        if task::sleep_ns_signalable((fin - ici).min(300_000)).is_some() { return Err(-errno::EINTR); }
    }
}

fn info(a: u64) -> Issue {
    let b = lis(a, 32)?;
    let (ou, taille, question) = (m64(&b, 0), m32(&b, 8) as usize, m32(&b, 12));
    let rend = |r: &[u8]| rends(ou, &r[..r.len().min(taille)]);
    let (libre, total) = clients::place();
    match question {
        // L'acceleration marche.
        0 => rend(&1u32.to_le_bytes()),
        // Moteurs : un anneau graphique (GFX 9.3), rien d'autre.
        2 => {
            let mut s = [0u8; 32];
            if m32(&b, 16) == 0 && m32(&b, 20) == 0 {
                for (o, v) in [(0, 9), (4, 3), (16, 32), (20, 32), (24, 1), (28, 0x9_0300)] { pose32(&mut s, o, v); }
            }
            rend(&s)
        }
        3 => rend(&((m32(&b, 16) == 0) as u32).to_le_bytes()),
        5 => rend(&clients::horloge().ok_or(-errno::ENODEV)?.to_le_bytes()),
        0xe => {
            let v = clients::microcode(m32(&b, 16)).ok_or(-errno::EINVAL)?;
            let mut s = [0u8; 8];
            pose32(&mut s, 0, v);
            pose32(&mut s, 4, 53);
            rend(&s)
        }
        // Memoire employee.
        0x10 | 0x11 | 0x17 => rend(&((total - libre) / 2).to_le_bytes()),
        // Un registre, et un seul : GB_ADDR_CONFIG, le pavage des images.
        0x15 => {
            if m32(&b, 16) != 0x263e || m32(&b, 20) != 1 { return Err(-errno::EINVAL); }
            rend(&clients::pavage().ok_or(-errno::ENODEV)?.to_le_bytes())
        }
        0x16 => rend(&fiche(clients::unites().ok_or(-errno::ENODEV)?)),
        // Une seule memoire, annoncee par moities : celle « de la carte », sa part
        // visible du processeur (toute), et la partagee.
        0x19 => {
            let mut s = [0u8; 96];
            let t = total / 2;
            for i in 0..3 {
                for (k, v) in [t, t, (total - libre) / 2, OBJET_MAX.min(t)].into_iter().enumerate() { pose64(&mut s, 32 * i + 8 * k, v); }
            }
            rend(&s)
        }
        // Aucun decodeur video.
        0x21 => rend(&[0u8; 192]),
        _ => Err(-errno::EINVAL),
    }
}
/// `drm_amdgpu_info_device`, d'apres les fusibles de la puce pour les unites.
fn fiche(unites: u32) -> [u8; 440] {
    let mut s = [0u8; 440];
    let (id, revision) = clients::identite();
    for (o, v) in [
        (0, id), (8, 0xa1), (12, revision), (16, 142), (20, 1), (24, 1), (28, 100_000),
        (48, unites.count_ones()), (52, unites), (56, unites), (120, 3), (124, 2), (128, 8),
        (160, 4096), (164, 2 << 20), (168, 4096), (172, 32768), (176, 8), (180, 128), (188, 1),
        (240, 64), (244, 256), (248, 8), (252, 4), (256, 32), (260, 1792), (264, 32), (272, unites),
    ] { pose32(&mut s, o, v); }
    for (o, v) in [
        (32, 2_000_000), (40, 1_600_000), (136, 1), (144, 0x20_0000), (152, 0x8000_0000_0000),
        (336, 0xffff_8000_0000_0000), (344, 0xffff_ffff_ffe0_0000),
    ] { pose64(&mut s, o, v); }
    s
}
