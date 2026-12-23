//! Le fond joue par frame-rust (BOUCHAUD_FOND_FRAME_V1).
//!
//! `/bin/fond-frame` est un programme ring 3 (`userland/apps/frame`). ENTREE :
//! la position de la souris, une fois par image voulue. SORTIE : l'ecran, et
//! dessous sa copie floutee au quart, quatre rangs par ligne, pour le verre.
//! Tant qu'il n'a rien livre, ou s'il tombe, `fond` peint la soie.

use alloc::{format, vec::Vec};
use crate::gui::client::Client;
use super::echelle::mix;

pub const PROGRAMME: &str = "/bin/fond-frame";
/// Images de passage de la soie a la scene.
const FONDU: u32 = 64;
/// Sans image si longtemps apres une demande, le programme est perdu.
const MUET_MS: u64 = 5_000;
const ESSAIS: u32 = 3;

struct Source {
    client: Client,
    /// Une image est arrivee et n'a pas encore ete peinte.
    prete: bool,
    /// Instant de la demande en cours.
    demande_ms: Option<u64>,
    fondu: u32,
    rangs: [Vec<u32>; 2],
}

static mut SOURCE: Option<Source> = None;

fn source() -> Option<&'static mut Source> {
    // SAFETY : fil unique du gestionnaire de fenetres, comme `fond::CACHE`.
    unsafe { (*core::ptr::addr_of_mut!(SOURCE)).as_mut() }
}

/// La scene a-t-elle de quoi peindre ?
pub fn active() -> bool { source().is_some_and(|s| s.fondu != 0 || s.prete) }

/// Lance le programme quand la carte sert les applications, releve ses images,
/// le remplace s'il tombe. A chaque tour du bureau. `voulue` : le fond est vu.
pub fn tour(maintenant_ms: u64, (l, h): (usize, usize), voulue: bool) {
    static mut RELANCE: (u32, u64) = (0, 0);
    // SAFETY : comme `source`.
    let (essais, quand) = unsafe { &mut *core::ptr::addr_of_mut!(RELANCE) };
    if let Some(s) = source() {
        s.prete |= s.client.pompe();
        if s.prete { s.demande_ms = None; }
        let muet = s.demande_ms.is_some_and(|d| maintenant_ms.saturating_sub(d) > MUET_MS);
        if muet || s.client.sorti() {
            crate::serial_println!("BOUCHAUD_FOND_FRAME arret pid={} muet={} essai={}", s.client.pid, muet as u8, essais);
            s.client.vivant();
            // SAFETY : comme `source` ; `s` n'est plus lu.
            unsafe { SOURCE = None };
            *quand = maintenant_ms + 5_000;
        }
        return;
    }
    if !voulue || *essais >= ESSAIS || maintenant_ms < *quand
        || !crate::drivers::amd::clients::ouvert() || !crate::fs::atelier::pret()
        || crate::fs::ramfs::fs().resolve_checked("/usr/lib/frame/frame-fond", 0).is_err() {
        return;
    }
    *essais += 1;
    let zone = (l, h + h.div_ceil(16));
    match Client::lance_avec(PROGRAMME, "Fond", 0, zone, zone,
        &[format!("BO_FOND_HAUTEUR={h}"), format!("BO_FOND_GRAINE={}", super::fond::graine())]) {
        Ok(client) => {
            crate::serial_println!("BOUCHAUD_FOND_FRAME lance pid={} essai={}", client.pid, essais);
            // SAFETY : comme `source`.
            unsafe {
                SOURCE = Some(Source { client, prete: false, demande_ms: None, fondu: 0, rangs: [Vec::new(), Vec::new()] });
            }
        }
        Err(e) => {
            crate::serial_println!("BOUCHAUD_FOND_FRAME refus {}", e);
            *essais = ESSAIS;
        }
    }
}

/// La trame part : y a-t-il une image neuve a y mettre ? Demande la suivante.
/// `None` : la scene ne joue pas encore.
pub fn avance(maintenant_ms: u64, souris: (usize, usize)) -> Option<bool> {
    let s = source()?;
    let neuve = core::mem::take(&mut s.prete);
    if neuve { s.fondu = (s.fondu + 1).min(FONDU); }
    if s.demande_ms.is_none() && s.client.protocole_actif() {
        s.client.envoie_pointeur(souris.0 as i32, souris.1 as i32, 0);
        s.demande_ms = Some(maintenant_ms);
    }
    (s.fondu != 0).then_some(neuve)
}

/// Une image attend-elle sa trame ?
pub fn prete() -> bool { source().is_some_and(|s| s.prete) }

/// Peint un morceau de la ligne `y`. `soie` peint l'ancien fond, encore visible
/// pendant le passage. Faux : rien a peindre.
pub fn ligne(x0: usize, y: usize, sortie: &mut [u32], verre: bool, soie: impl FnOnce(&mut [u32])) -> bool {
    let Some(s) = source().filter(|s| s.fondu != 0) else { return false };
    // Toujours la face : le programme n'y ecrit plus.
    let (client, h) = (&s.client, crate::gui::framebuffer::height());
    let lit = |y: usize, x: usize, vers: &mut [u32]| client.surface.copie_ligne_de(client.face(), y, x, vers.len(), vers);
    if s.fondu == FONDU && !verre {
        lit(y, x0, sortie);
        return true;
    }
    let t = s.fondu * 256 / FONDU;
    if t < 256 { soie(sortie); }
    let [a, b] = &mut s.rangs;
    if verre {
        floue(client.surface.largeur, h, x0, y, sortie, [a, b], t, |q, x, r| lit(h + q / 4, q % 4 * (client.surface.largeur / 4) + x, r));
    } else {
        a.resize(sortie.len(), 0);
        lit(y, x0, a);
        for (p, n) in sortie.iter_mut().zip(a.iter()) { *p = mix(*p, *n, t); }
    }
    true
}

/// Le quart floute, agrandi en douceur. `lit(q, x, r)` : le rang `q` du quart, des `x`.
fn floue(l: usize, h: usize, x0: usize, y: usize, sortie: &mut [u32], [a, b]: [&mut Vec<u32>; 2], t: u32, lit: impl Fn(usize, usize, &mut [u32])) {
    if sortie.is_empty() { return; }
    let (ql, qh) = (l / 4, h / 4);
    // Le centre du pixel, en huitiemes de pixel du quart.
    let place = |v: usize, n: usize| {
        let v = (2 * v + 1).saturating_sub(4);
        ((v / 8).min(n - 1), (v / 8 + 1).min(n - 1), (v % 8) as u32 * 32)
    };
    let (q0, q1, fy) = place(y, qh);
    let debut = place(x0, ql).0;
    let n = place(x0 + sortie.len() - 1, ql).1 + 1 - debut;
    a.resize(n, 0);
    b.resize(n, 0);
    lit(q0, debut, a);
    lit(q1, debut, b);
    for (p, n) in a.iter_mut().zip(b.iter()) { *p = mix(*p, *n, fy); }
    for (i, p) in sortie.iter_mut().enumerate() {
        let (g, d, fx) = place(x0 + i, ql);
        *p = mix(*p, mix(a[g - debut], a[d - debut], fx), t);
    }
}
