//! Le fond joue par frame-rust (BOUCHAUD_FOND_FRAME_V1).
//!
//! `/bin/fond-frame` est un programme ring 3 (`userland/apps/frame`). ENTREE :
//! la position de la souris, une fois par image voulue. SORTIE : l'ecran, et
//! dessous sa copie floutee au quart, quatre rangs par ligne, pour le verre.
//! Tant qu'il n'a rien livre, ou s'il tombe, `fond` peint la premiere image du
//! fond choisi, sinon la soie.

use alloc::{format, vec::Vec};
use crate::gui::client::Client;
use super::echelle::{mix, place};

pub const PROGRAMME: &str = "/bin/fond-frame";
/// Images de passage de la soie a la scene.
const FONDU: u32 = 64;
/// Sans image si longtemps apres une demande, le programme est perdu. Une image
/// fixe ne donne signe de vie que toutes les dix secondes ; un grand fond met
/// quelques secondes a se charger, l'ancien restant affiche.
const MUET_MS: u64 = 30_000;
const ESSAIS: u32 = 3;

struct Source {
    client: Client,
    /// Une image est arrivee et n'a pas encore ete peinte.
    prete: bool,
    /// Instant de la demande en cours.
    demande_ms: Option<u64>,
    /// La demande d'avant, et l'attente avant la suivante (`fond_anime::ecart_ms`).
    derniere_ms: u64,
    ecart_ms: u64,
    fondu: u32,
    rangs: [Vec<u32>; 2],
    /// La soie telle qu'au debut du passage : la recalculer a chaque image
    /// prenait plus d'une trame.
    soie: Vec<u32>,
    /// Prochain releve de l'accent (`couleur::accent`).
    releve_ms: u64,
}

/// Entre deux releves de l'accent : un fond choisi en cours de session donne sa
/// couleur au bureau sans que chaque image d'une video ne la fasse trembler.
const RELEVE_MS: u64 = 5_000;
/// Ecart de teinte, en degres, sous lequel l'accent ne change pas.
const TEINTE_VOISINE: f32 = 20.0;

impl Source {
    /// Lit la copie floutee au quart : peu de pixels, deja moyennes.
    fn releve_accent(&mut self) {
        let (l, h) = (self.client.surface.largeur, crate::gui::framebuffer::height());
        let (ql, qh) = (l / 4, h / 4);
        if ql == 0 || qh == 0 { return; }
        let mut vus: Vec<u32> = Vec::with_capacity(512);
        let mut rang = alloc::vec![0u32; ql];
        for i in 0..16 {
            let q = i * qh / 16;
            lit_face(&self.client, h + q / 4, q % 4 * ql, &mut rang);
            vus.extend(rang.iter().step_by((ql / 32).max(1)));
        }
        let neuf = super::couleur::accent(vus.into_iter());
        let proche = match (neuf, super::reglages::accent()) {
            (Some(a), Some(b)) => {
                let d = (a.tsl().0 - b.tsl().0).abs();
                d.min(360.0 - d) < TEINTE_VOISINE
            }
            _ => false,
        };
        if !proche { super::reglages::regle_accent(neuf); }
    }
}

static mut SOURCE: Option<Source> = None;

fn source() -> Option<&'static mut Source> {
    // SAFETY : fil unique du gestionnaire de fenetres, comme `fond::CACHE`.
    unsafe { (*core::ptr::addr_of_mut!(SOURCE)).as_mut() }
}

/// La scene a-t-elle de quoi peindre ?
pub fn active() -> bool { source().is_some_and(|s| s.fondu != 0 || s.prete) }

/// Le programme tourne-t-il, image livree ou non ?
pub fn lance() -> bool { source().is_some() }

/// Un fond anime peut-il encore arriver bientot ? Faux des qu'il est la, ou que
/// quelque chose l'en empeche.
pub fn espere() -> bool {
    if active() { return false; }
    if source().is_some() { return true; }
    // SAFETY : comme `source`.
    let neuf = unsafe { *core::ptr::addr_of!(TENTATIVES) == 0 };
    neuf && (crate::kernel::native::graphismes::moteur_attendu() || crate::drivers::amd::clients::ouvert())
        && crate::fs::atelier::pret()
        && crate::fs::ramfs::fs().resolve_checked("/usr/lib/frame/frame-fond", 0).is_ok()
}

/// Lancements depuis la derniere longue periode sans chute.
static mut TENTATIVES: u32 = 0;
/// Rien n'a encore paru a l'ecran : la premiere image n'a rien a remplacer.
static mut D_EMBLEE: bool = false;
pub fn d_emblee(oui: bool) {
    // SAFETY : comme `source`.
    unsafe { *core::ptr::addr_of_mut!(D_EMBLEE) = oui };
}

/// Lance le programme quand la carte sert les applications, releve ses images,
/// le remplace s'il tombe. A chaque tour du bureau. `voulue` : le fond est vu.
/// Vrai : la scene vient de disparaitre, tout l'ecran est a repeindre.
pub fn tour(maintenant_ms: u64, (l, h): (usize, usize), voulue: bool) -> bool {
    static mut RELANCE: u64 = 0;
    // SAFETY : comme `source`.
    let (essais, quand) = unsafe { (&mut *core::ptr::addr_of_mut!(TENTATIVES), &mut *core::ptr::addr_of_mut!(RELANCE)) };
    if let Some(s) = source() {
        // Dix minutes sans chute : une chute a venir aura droit a ses essais.
        if maintenant_ms.saturating_sub(*quand) > 600_000 { *essais = 0; }
        s.prete |= s.client.pompe();
        if s.prete { s.demande_ms = None; }
        let muet = s.demande_ms.is_some_and(|d| maintenant_ms.saturating_sub(d) > MUET_MS);
        if muet || s.client.sorti() {
            crate::serial_println!("BOUCHAUD_FOND_FRAME arret pid={} muet={} essai={}", s.client.pid, muet as u8, essais);
            s.client.vivant();
            // SAFETY : comme `source` ; `s` n'est plus lu.
            unsafe { SOURCE = None };
            *quand = maintenant_ms + 5_000;
            return true;
        }
        return false;
    }
    if !voulue || *essais >= ESSAIS || maintenant_ms < *quand
        || !crate::drivers::amd::clients::ouvert() || !crate::fs::atelier::pret()
        || crate::fs::ramfs::fs().resolve_checked("/usr/lib/frame/frame-fond", 0).is_err() {
        return false;
    }
    *essais += 1;
    *quand = maintenant_ms;
    let zone = (l, h + h.div_ceil(16));
    match Client::lance_avec(PROGRAMME, "Fond", 0, zone, zone,
        &[format!("BO_FOND_HAUTEUR={h}"), format!("BO_FOND_GRAINE={}", super::fond::graine())]) {
        Ok(client) => {
            crate::serial_println!("BOUCHAUD_FOND_FRAME lance pid={} essai={}", client.pid, essais);
            // SAFETY : comme `source`.
            unsafe {
                SOURCE = Some(Source { client, prete: false, demande_ms: None, derniere_ms: 0, ecart_ms: 0, fondu: 0, rangs: [Vec::new(), Vec::new()], soie: Vec::new(), releve_ms: 0 });
            }
        }
        Err(e) => {
            crate::serial_println!("BOUCHAUD_FOND_FRAME refus {}", e);
            *essais = ESSAIS;
        }
    }
    false
}

/// La trame part : y a-t-il une image neuve a y mettre ? Demande la suivante.
/// `None` : la scene ne joue pas encore.
pub fn avance(maintenant_ms: u64, souris: (usize, usize)) -> Option<bool> {
    let s = source()?;
    let neuve = core::mem::take(&mut s.prete);
    if neuve && maintenant_ms >= s.releve_ms {
        s.releve_ms = maintenant_ms + RELEVE_MS;
        s.releve_accent();
    }
    // Le lecteur repart de l'image deja a l'ecran : un fondu la troublerait.
    if neuve && s.fondu == 0 && (super::fond::image_gardee() || unsafe { *core::ptr::addr_of!(D_EMBLEE) }) { s.fondu = FONDU; }
    if neuve && s.fondu < FONDU {
        if s.fondu == 0 { s.soie = super::fond::soie_entiere(); }
        s.fondu += 1;
        if s.fondu == FONDU { s.soie = Vec::new(); }
    }
    if s.demande_ms.is_none() && maintenant_ms >= s.derniere_ms + s.ecart_ms && s.client.protocole_actif() {
        s.client.envoie_pointeur(souris.0 as i32, souris.1 as i32, 0);
        s.demande_ms = Some(maintenant_ms);
        s.derniere_ms = maintenant_ms;
    }
    (s.fondu != 0).then_some(neuve)
}

/// L'attente entre deux demandes, selon ce que les fenetres laissent voir.
pub fn regle_ecart(ms: u64) {
    if let Some(s) = source() { s.ecart_ms = ms; }
}

/// La prochaine demande, si c'est elle qu'on attend.
pub fn prochaine_demande_ms() -> Option<u64> {
    source().filter(|s| s.ecart_ms != 0 && s.demande_ms.is_none()).map(|s| s.derniere_ms + s.ecart_ms)
}

/// Une image attend-elle sa trame ?
pub fn prete() -> bool { source().is_some_and(|s| s.prete) }

/// Un morceau de la face du programme : la seule lecture de sa surface.
fn lit_face(client: &Client, y: usize, x: usize, vers: &mut [u32]) {
    client.surface.copie_ligne_de(client.face(), y, x, vers.len(), vers);
}

/// Peint un morceau de la ligne `y`. `soie` peint l'ancien fond sous le verre,
/// encore visible pendant le passage. Faux : rien a peindre.
pub fn ligne(x0: usize, y: usize, sortie: &mut [u32], verre: bool, soie: impl FnOnce(&mut [u32])) -> bool {
    let Some(s) = source().filter(|s| s.fondu != 0) else { return false };
    // Toujours la face : le programme n'y ecrit plus.
    let (client, h) = (&s.client, crate::gui::framebuffer::height());
    let lit = |y: usize, x: usize, vers: &mut [u32]| lit_face(client, y, x, vers);
    if s.fondu == FONDU && !verre {
        lit(y, x0, sortie);
        return true;
    }
    let t = s.fondu * 256 / FONDU;
    let [a, b] = &mut s.rangs;
    if verre {
        if t < 256 { soie(sortie); }
        floue(client.surface.largeur, h, x0, y, sortie, [a, b], t, |q, x, r| lit(h + q / 4, q % 4 * (client.surface.largeur / 4) + x, r));
    } else {
        lit(y, x0, sortie);
        let debut = y * client.surface.largeur + x0;
        if let Some(avant) = s.soie.get(debut..debut + sortie.len()) { fond_mele(sortie, avant, t); }
    }
    true
}

/// `scene` prend `t` 256es, `avant` le reste.
fn fond_mele(scene: &mut [u32], avant: &[u32], t: u32) {
    let mut faits = 0;
    if super::fond::avx2() {
        // SAFETY : AVX2 present et sauve ; huit pixels par tour, dans les bornes.
        faits = unsafe { super::echelle::mele_avx2(scene, avant, t) };
    }
    for (p, a) in scene[faits..].iter_mut().zip(&avant[faits..]) { *p = mix(*a, *p, t); }
}

/// Le quart floute, agrandi en douceur. `lit(q, x, r)` : le rang `q` du quart, des `x`.
fn floue(l: usize, h: usize, x0: usize, y: usize, sortie: &mut [u32], [a, b]: [&mut Vec<u32>; 2], t: u32, lit: impl Fn(usize, usize, &mut [u32])) {
    if sortie.is_empty() { return; }
    let (ql, qh) = (l / 4, h / 4);
    let (q0, q1, fy) = place(y, qh);
    let debut = place(x0, ql).0;
    let n = place(x0 + sortie.len() - 1, ql).1 + 1 - debut;
    a.resize(n, 0);
    b.resize(n, 0);
    lit(q0, debut, a);
    lit(q1, debut, b);
    if super::fond::avx2() && t == 256 {
        // SAFETY : AVX2 present et sauve ; les indices restent dans `a`.
        let faits = unsafe {
            let n = super::echelle::mele_avx2(a, b, 256 - fy);
            for (p, q) in a[n..].iter_mut().zip(&b[n..]) { *p = mix(*p, *q, fy); }
            super::echelle::agrandit_avx2(a, x0, debut, sortie)
        };
        for i in (0..faits.0).chain(faits.1..sortie.len()) {
            let (g, d, fx) = place(x0 + i, ql);
            sortie[i] = mix(a[g - debut], a[d - debut], fx);
        }
        return;
    }
    for (p, n) in a.iter_mut().zip(b.iter()) { *p = mix(*p, *n, fy); }
    for (i, p) in sortie.iter_mut().enumerate() {
        let (g, d, fx) = place(x0 + i, ql);
        *p = mix(*p, mix(a[g - debut], a[d - debut], fx), t);
    }
}
