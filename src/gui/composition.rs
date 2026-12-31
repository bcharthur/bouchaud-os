//! BOUCHAUD_GPU_COMPOSITION_V2, cote bureau : QUELLES fenetres le GPU compose
//! a cette trame, et lesquels de leurs pixels.
//!
//! Regle unique, tiree du plan de scene : tout calque dessine APRES une
//! fenetre (fenetres au-dessus, fantome de fermeture, menu, centre, dock,
//! infobulle, curseur) la recouvre. Le GPU pose la zone du client MOINS ces
//! calques ; le processeur peint, au pixel, ce qui est dessous (une ombre sur
//! le contenu, le curseur et les pixels du client sous lui). Ce qui ne se
//! decoupe pas proprement (plus de `MORCEAUX_MAX` morceaux, fenetre en
//! animation, client qui n'a pas encore peint) reste au processeur.
//!
//! Le plan de la trame en cours est publie ici pour `widgets::compose_client`,
//! qui ne recopie plus que les pixels du client hors des morceaux GPU.

use crate::drivers::composition_gpu::{self as cg, R, MORCEAUX_MAX};
use crate::gui::protocole::Rect;
use crate::gui::scene::{Calque, Element};
use crate::gui::window::Win;
use crate::kernel::sync::SpinLock;

pub const FENETRES_MAX: usize = 8;

#[derive(Clone, Copy)]
pub struct FenetreGpu {
    pub id: u64,
    /// Indice dans `wins` a la trame du plan.
    pub index: usize,
    /// Zone du client a l'ecran, bornee a ce qu'il a peint.
    pub zone: R,
    pub visibles: [R; MORCEAUX_MAX],
    pub n: usize,
}

/// Ce qui reste VISIBLE d'une fenetre cliente une fois retirees les zones
/// OPAQUES des calques superieurs : un degat du client hors de ces morceaux
/// ne se voit pas, ni le processeur ni le GPU n'ont a le traiter.
#[derive(Clone, Copy)]
pub struct Masque {
    pub id: u64,
    pub morceaux: [R; MORCEAUX_MAX],
    pub n: usize,
}

#[derive(Clone, Copy)]
pub struct Plan {
    pub fenetres: [Option<FenetreGpu>; FENETRES_MAX],
    pub masques: [Option<Masque>; FENETRES_MAX],
}

impl Plan {
    pub const fn vide() -> Plan {
        Plan { fenetres: [None; FENETRES_MAX], masques: [None; FENETRES_MAX] }
    }
    pub fn de(&self, id: u64) -> Option<&FenetreGpu> {
        self.fenetres.iter().flatten().find(|f| f.id == id)
    }
    pub fn nombre(&self) -> usize {
        self.fenetres.iter().flatten().count()
    }
}

static COURANT: SpinLock<Plan> = SpinLock::new(Plan::vide());

use core::sync::atomic::{AtomicU64, Ordering};
/// Temps du fil du bureau par trame : DESSIN (processeur : bureau et pixels
/// clients recopies) et PRESENTATION (commandes au GPU, attentes comprises).
static NS_DESSIN: AtomicU64 = AtomicU64::new(0);
static NS_PRESENTATION: AtomicU64 = AtomicU64::new(0);
static TRAMES_BUREAU: AtomicU64 = AtomicU64::new(0);

static HISTO_DESSIN: cg::Histo = cg::Histo::neuf();
static HISTO_PRESENTATION: cg::Histo = cg::Histo::neuf();

static DERNIER_BACKEND: core::sync::atomic::AtomicU8 =
    core::sync::atomic::AtomicU8::new(0);

pub(crate) fn presentation_backend() -> &'static str {
    #[cfg(not(bureau_ring3))]
    if let Some(v) = crate::gui::vu_du_bureau::lis(|v| ["CPU+SDMA", "CPU", "VIRGL"].into_iter().find(|b| *b == v.compose_gpu).unwrap_or("N/A")) { return v; }
    match DERNIER_BACKEND.load(core::sync::atomic::Ordering::Relaxed) {
        // Dessin par le processeur, copie vers l'ecran par le moteur SDMA.
        1 if crate::drivers::amd::sdma::en_service() => "CPU+SDMA",
        1 => "CPU",
        2 => "VIRGL",
        _ => "N/A",
    }
}

pub fn note_trame(dessin_ns: u64, presentation_ns: u64, backend_virgl: Option<bool>) {
    DERNIER_BACKEND.store(backend_virgl.map_or(0, |virgl| if virgl { 2 } else { 1 }),
        core::sync::atomic::Ordering::Relaxed);
    HISTO_DESSIN.note(dessin_ns);
    HISTO_PRESENTATION.note(presentation_ns);
    NS_DESSIN.fetch_add(dessin_ns, Ordering::Relaxed);
    NS_PRESENTATION.fetch_add(presentation_ns, Ordering::Relaxed);
    TRAMES_BUREAU.fetch_add(1, Ordering::Relaxed);
}

/// Number of desktop frames and upper bounds of the presentation histogram buckets.
pub(crate) fn presentation_stats() -> (u64, [Option<u64>; 3]) {
    #[cfg(not(bureau_ring3))]
    if let Some(v) = crate::gui::vu_du_bureau::lis(|v| v.presentations) { return v; }
    let histogram = HISTO_PRESENTATION.instantane();
    (TRAMES_BUREAU.load(Ordering::Relaxed), [50, 95, 99].map(|p| cg::centile_us(&histogram, p)))
}

fn r(rect: Rect) -> R {
    R::neuf(rect.x, rect.y, rect.largeur.min(i32::MAX as u32) as i32, rect.hauteur.min(i32::MAX as u32) as i32)
}

/// La zone composable du client de `w` a l'ecran (vide sans client actif).
pub fn zone_client(w: &Win) -> R {
    let Some(client) = w.app.client() else { return R::default() };
    if client.etat != crate::gui::client::Etat::Actif {
        return R::default();
    }
    let z = crate::gui::window::zone_utile(w);
    let (pl, ph) = client.composable();
    let l = (z.largeur.max(0) as usize).min(pl).min(i32::MAX as usize) as i32;
    let h = (z.hauteur.max(0) as usize).min(ph).min(i32::MAX as usize) as i32;
    R::neuf(z.x, z.y, l, h)
}

/// `planifie` sur le TAS (la pile du bureau est comptee), ou un plan vide si
/// aucune trame ne peut s'ouvrir.
#[inline(never)]
pub fn planifie_si(possible: bool, wins: &[Win], calques: &[Calque], ecran: R) -> alloc::boxed::Box<Plan> {
    if possible {
        alloc::boxed::Box::new(planifie(wins, calques, ecran))
    } else {
        alloc::boxed::Box::new(Plan::vide())
    }
}

/// Le plan de la trame : `calques` est le plan de scene de cette trame.
pub fn planifie(wins: &[Win], calques: &[Calque], ecran: R) -> Plan {
    let mut plan = Plan::vide();
    let directe = crate::gui::framebuffer::composition_directe();
    let gpu = directe || crate::drivers::virtio_gpu::composition_gpu_disponible();
    let places = if directe { crate::drivers::amd::sdma::PLACES } else { FENETRES_MAX };
    let mut k = 0usize;
    let mut km = 0usize;
    for (i, calque) in calques.iter().enumerate() {
        let Element::Fenetre(index) = calque.element else { continue };
        let Some(w) = wins.get(index) else { continue };
        if w.min || crate::gui::atelier::effets::ouverture(w.id.get()).is_some() {
            continue;
        }
        let zone = zone_client(w).inter(&ecran);
        if zone.vide() {
            continue;
        }
        // Le masque : la zone moins les parties OPAQUES de ce qui est dessus.
        if km < FENETRES_MAX {
            let mut opaques = [R::default(); 32];
            let mut t = 0usize;
            for dessus in &calques[i + 1..] {
                if let Some(o) = dessus.opaque_sur {
                    let o = r(o);
                    if o.touche(&zone) && t < opaques.len() {
                        opaques[t] = o;
                        t += 1;
                    }
                }
            }
            let mut morceaux = [R::default(); MORCEAUX_MAX];
            if let Some(n) = cg::soustrait(zone, &opaques[..t], &mut morceaux) {
                plan.masques[km] = Some(Masque { id: w.id.get(), morceaux, n });
                km += 1;
            }
        }
        if !gpu || (directe && !w.app.client().is_some_and(|c| c.tampons_rendus())) {
            continue;
        }
        let mut trous = [R::default(); 32];
        let mut t = 0usize;
        let mut trop = false;
        // Les coins bas arrondis restent au processeur (`CoinsBas`).
        let rayon = crate::gui::window::rayon(w) as i32;
        if rayon > 0 {
            for x in [zone.x, zone.x + zone.l - rayon] {
                trous[t] = R::neuf(x, zone.bas() - rayon, rayon, rayon);
                t += 1;
            }
        }
        for dessus in &calques[i + 1..] {
            let b = r(dessus.bornes_dessin);
            if !b.touche(&zone) {
                continue;
            }
            if t == trous.len() {
                trop = true;
                break;
            }
            trous[t] = b;
            t += 1;
        }
        if trop {
            continue;
        }
        let mut visibles = [R::default(); MORCEAUX_MAX];
        let Some(n) = cg::soustrait(zone, &trous[..t], &mut visibles) else { continue };
        if n == 0 {
            continue;
        }
        if k == places {
            break;
        }
        plan.fenetres[k] = Some(FenetreGpu { id: w.id.get(), index, zone, visibles, n });
        k += 1;
    }
    plan
}

/// Publie le plan de la trame en cours (lu par `compose_client`).
pub fn publie(plan: &Plan) {
    *COURANT.lock() = *plan;
}

/// Une trame se peint : `morceaux_gpu` ne vaut que pour elle. Hors d'une trame,
/// un instantane de fenetre (genie, zoom) a besoin de TOUS ses pixels.
static EN_TRAME: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub fn en_trame(oui: bool) {
    EN_TRAME.store(oui, Ordering::Release);
}

/// Ce que le GPU posait et ne pose plus : `sale` recoit ces morceaux, que
/// l'image du bureau ne contient pas.
pub fn quittes(avant: &Plan, apres: &Plan, mut sale: impl FnMut(Rect)) {
    for f in avant.fenetres.iter().flatten() {
        let gardes = apres.de(f.id).map_or(&[][..], |g| &g.visibles[..g.n]);
        for v in &f.visibles[..f.n] {
            let mut reste = [R::default(); MORCEAUX_MAX * 4];
            let n = cg::soustrait(*v, gardes, &mut reste).unwrap_or_else(|| { reste[0] = *v; 1 });
            reste[..n].iter().for_each(|m| sale(Rect::neuf(m.x, m.y, m.l as u32, m.h as u32)));
        }
    }
}

/// Repose dans l'image du bureau les pixels que le GPU va chercher lui-meme :
/// une capture lit cette image.
pub fn materialise(wins: &[Win]) {
    crate::kernel::panique_voulue::execute();
    crate::gui::atelier::fond::materialise();
    let plan = *COURANT.lock();
    for f in plan.fenetres.iter().flatten() {
        let Some(w) = wins.iter().find(|w| w.id.get() == f.id) else { continue };
        let (Some(c), z) = (w.app.client(), crate::gui::window::zone_utile(w)) else { continue };
        for v in &f.visibles[..f.n] {
            for y in v.y.max(z.y)..v.bas() {
                let ligne = crate::gui::framebuffer::ligne_mut(v.x.max(0) as usize, y.max(0) as usize, v.l as usize);
                crate::gui::widgets::copie_face_client(c, y as usize, z.y, (v.x - z.x).max(0) as usize, ligne);
            }
        }
    }
}

/// BOUCHAUD_VUE_ET_DIRECTE_V1 : l'ecran garde sa composition directe pendant
/// une vue distante. Les fenetres posees par le GPU ne rejoignent l'image du
/// bureau que vingt fois par seconde : le reseau n'en porte pas davantage, et
/// l'ecran ne paie plus cette copie a chaque trame.
const VUE_PERIODE_NS: u64 = 50_000_000;
static VUE_DUE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static VUE_SERVIE_NS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Une trame directe est partie : la vue ne l'a pas encore.
pub fn vue_due() {
    VUE_DUE.store(true, Ordering::Release);
}

/// Quand rappeler `sert_la_vue` ; `None` : rien a montrer.
pub fn vue_echeance_ns() -> Option<u64> {
    (crate::net::diag_distant::VUE.active() && VUE_DUE.load(Ordering::Acquire))
        .then(|| VUE_SERVIE_NS.load(Ordering::Relaxed) + VUE_PERIODE_NS)
}

pub fn sert_la_vue(wins: &[Win], maintenant_ns: u64) {
    use crate::net::diag_distant::VUE;
    if !vue_echeance_ns().is_some_and(|e| e <= maintenant_ns) {
        return;
    }
    VUE_DUE.store(false, Ordering::Release);
    VUE_SERVIE_NS.store(maintenant_ns, Ordering::Relaxed);
    VUE.debut_trame();
    materialise(wins);
    VUE.fin_trame();
    let (fond, n) = crate::drivers::amd::bureau::zones();
    for v in &fond[..n] {
        VUE.presente(v.x as usize, v.y as usize, v.l as usize, v.h as usize);
    }
    for f in COURANT.lock().fenetres.iter().flatten() {
        for v in &f.visibles[..f.n] {
            VUE.presente(v.x.max(0) as usize, v.y.max(0) as usize, v.l.max(0) as usize, v.h.max(0) as usize);
        }
    }
}

/// Les morceaux poses par le GPU pour la fenetre `id` a cette trame.
pub fn morceaux_gpu(id: u64) -> Option<([R; MORCEAUX_MAX], usize)> {
    if !EN_TRAME.load(Ordering::Acquire) {
        return None;
    }
    COURANT.lock().de(id).map(|f| (f.visibles, f.n))
}

/// Le releve `[GPU-COMPOSITION]` (une ligne par releve du bureau). Lu par
/// `tools/ci/run_gpu_composition.sh` pour l'A/B processeur / GPU.
/// `trames_clients` : trames recues des clients pendant la periode (le
/// compteur des clients est remis a zero a chaque releve).
pub fn releve(periode_ms: u64, trames_clients: u64) {
    static PRECEDENT: SpinLock<[u64; 9]> = SpinLock::new([0; 9]);
    let (trames, blits, poses, montes, textures, _ns, dispo) =
        crate::drivers::virtio_gpu::compteurs_composition_gpu();
    let cpu = crate::gui::widgets::pixels_client_copies_par_le_processeur();
    let maintenant = [trames, blits, poses, montes, cpu, NS_DESSIN.load(Ordering::Relaxed),
        NS_PRESENTATION.load(Ordering::Relaxed), TRAMES_BUREAU.load(Ordering::Relaxed), trames_clients];
    let avant = core::mem::replace(&mut *PRECEDENT.lock(), maintenant);
    // BOUCHAUD_GPU_ATTRIBUTION_V1 : centiles de la periode (bornes hautes).
    static HISTO_PRECEDENT: SpinLock<([u64; cg::CLASSES], [u64; cg::CLASSES])> =
        SpinLock::new(([0; cg::CLASSES], [0; cg::CLASSES]));
    let (hd, hp) = {
        let (d1, p1) = (HISTO_DESSIN.instantane(), HISTO_PRESENTATION.instantane());
        let mut g = HISTO_PRECEDENT.lock();
        let r = (cg::delta(&d1, &g.0), cg::delta(&p1, &g.1));
        *g = (d1, p1);
        r
    };
    let c = |h: &[u64; cg::CLASSES], q| cg::centile_us(h, q).unwrap_or(0);
    crate::serial_println!(
        "[GPU-TRAMES] dessin_cpu_us_p50={} p95={} p99={} max={} presentation_us_p50={} p95={} p99={} max={}",
        c(&hd, 50), c(&hd, 95), c(&hd, 99), HISTO_DESSIN.max_ns.load(Ordering::Relaxed) / 1000,
        c(&hp, 50), c(&hp, 95), c(&hp, 99), HISTO_PRESENTATION.max_ns.load(Ordering::Relaxed) / 1000);
    crate::drivers::virtio_gpu::releve_commandes();
    let d = |i: usize| maintenant[i].saturating_sub(avant[i]);
    let tb = d(7).max(1);
    {
        let p = COURANT.lock();
        for m in p.masques.iter().flatten() {
            let visible: u64 = m.morceaux[..m.n].iter().map(|r| r.aire()).sum();
            crate::serial_println!("[GPU-COMPOSITION-MASQUE] fenetre={} morceaux_visibles={} px_visibles={} gpu={}",
                m.id, m.n, visible, p.de(m.id).is_some() as u8);
        }
    }
    crate::serial_println!(
        "[GPU-COMPOSITION] disponible={} periode_ms={} trames_bureau={} trames_clients={} trames_gpu={} blits={} px_poses_gpu={} px_montes_hote={} px_client_copies_cpu={} us_dessin_cpu_par_trame={} us_presentation_par_trame={} textures={} fenetres_gpu={} cpu_pct={}",
        dispo as u8, periode_ms, d(7), trames_clients, d(0), d(1), d(2), d(3), d(4),
        d(5) / tb / 1000, d(6) / tb / 1000, textures, COURANT.lock().nombre(),
        crate::kernel::timer::cpu_load_pct());
}

/// Le degat `ecran` d'un client : les rectangles que le PROCESSEUR doit
/// repeindre (hors morceaux poses par le GPU, hors zones couvertes par un
/// calque OPAQUE superieur), ajoutes a `sortie` ; rend s'il reste du travail
/// au GPU. Plusieurs rectangles, pas leur englobant : deux bandes fines aux
/// bords d'une fenetre cachee ne doivent pas repeindre toute la fenetre.
#[inline(never)]
pub fn route_degat(id: u64, ecran: Rect, sortie: &mut alloc::vec::Vec<Rect>) -> bool {
    let (gpu, masque) = {
        let p = COURANT.lock();
        (p.de(id).map(|f| (f.visibles, f.n)), p.masques.iter().flatten().find(|m| m.id == id).copied())
    };
    let e = R::neuf(ecran.x, ecran.y, ecran.largeur.min(i32::MAX as u32) as i32,
        ecran.hauteur.min(i32::MAX as u32) as i32);
    let mut reste = [R::default(); MORCEAUX_MAX * 2];
    let k = match gpu {
        Some((g, n)) => cg::soustrait(e, &g[..n], &mut reste),
        None => { reste[0] = e; Some(1) }
    };
    let Some(k) = k else {
        sortie.push(ecran);
        return gpu.is_some();
    };
    for m in &reste[..k] {
        match &masque {
            // Seul ce qui n'est pas sous un calque opaque se voit.
            Some(mq) => for v in &mq.morceaux[..mq.n] {
                let x = m.inter(v);
                if !x.vide() {
                    sortie.push(Rect::neuf(x.x, x.y, x.l as u32, x.h as u32));
                }
            },
            None => sortie.push(Rect::neuf(m.x, m.y, m.l as u32, m.h as u32)),
        }
    }
    gpu.is_some()
}
