//! L'arrivee et le depart du bureau (BOUCHAUD_ATELIER_ACCUEIL_V1).
//!
//! Un seul decor du premier ecran a l'extinction : le degrade et la marque de
//! `ecran_faute::demarrage_ouvre`. A l'arrivee ce decor s'efface sur le fond,
//! puis la barre, le Dock et les widgets prennent place ; au depart il revient.
//!
//! Tout est date sur l'horloge monotone : une machine lente montre moins
//! d'images, jamais une animation plus longue.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::atelier::{animations::Mode, matiere, mouvement::{applique, Courbe, PLEIN}, reglages, toile};
use super::framebuffer as fb;
use super::windowing::Rect;
use crate::kernel::timer::monotonic_ms;
use crate::platform::pc::ecran_faute::{fond_a, place_jauge, place_marque, COTE_MARQUE};

/// Avancement de 0 a `PLEIN` d'un mouvement lance a `debut`.
fn avance(maintenant: u64, debut: u64, duree: u64, courbe: Courbe) -> u32 {
    let p = maintenant.saturating_sub(debut).min(duree) * PLEIN as u64 / duree.max(1);
    applique(courbe, p as u32)
}

/// Le degrade de demarrage, pose sur tout l'ecran a l'opacite donnee.
fn pose_decor(opacite: u8) {
    let (l, h) = (fb::width(), fb::height());
    for y in 0..h {
        fb::blend_rect_rgb(0, y, l, fond_a(y as u32, h as u32), opacite);
    }
}

fn pose_marque(image: &[u32], opacite: u32) {
    let (x, y) = place_marque(fb::width() as u32, fb::height() as u32);
    let cote = COTE_MARQUE as usize;
    let mut ligne = [0u32; COTE_MARQUE as usize];
    for (j, source) in image.chunks_exact(cote).enumerate() {
        for (d, s) in ligne.iter_mut().zip(source) {
            *d = ((s >> 24) * opacite / 255) << 24 | s & 0xff_ffff;
        }
        fb::blit_argb_span(x as usize, y as usize + j, &ligne);
    }
}

fn pose_jauge(pour_mille: u32, opacite: u32) {
    let (x, y, l, h) = place_jauge(fb::width() as u32, fb::height() as u32);
    let r = |l: u32| Rect::new(x as i32, y as i32, l, h);
    matiere::pave(r(l), h / 2, 0xffffff, (36 * opacite / 255) as u8);
    let plein = l * pour_mille.min(PLEIN) / PLEIN;
    if plein > 0 {
        matiere::pave(r(plein.max(h)), h / 2, 0xf5f5f7, opacite as u8);
    }
}

fn marque() -> Vec<u32> {
    toile::marque(COTE_MARQUE as usize, 0x0a84ff)
}

/// Le plus long arret entre deux images depuis que le voile se leve.
static DERNIERE_MS: AtomicU64 = AtomicU64::new(0);
static TROU_MS: AtomicU64 = AtomicU64::new(0);

/// Une image, puis la main au reste du systeme.
fn montre() {
    let t = monotonic_ms();
    let avant = DERNIERE_MS.swap(t, Ordering::Relaxed);
    TROU_MS.fetch_max(t.saturating_sub(avant), Ordering::Relaxed);
    fb::present();
    crate::kernel::task::sleep_ticks(8);
}

/// Le fond anime d'abord : le bureau ne parait jamais sur une image arretee.
/// Seulement si le moteur 3D est promis ; la jauge avance pendant ce temps.
/// `prepare` se joue pendant que le programme charge son image.
fn attend_le_fond(marque: &[u32], prepare: &mut Option<&mut dyn FnMut()>) {
    use super::atelier::{fond, fond_frame};
    /// Au-dela, le bureau vient quand meme.
    const PATIENCE: u64 = 8_000;
    if !crate::kernel::native::graphismes::moteur_attendu() || !fond::anime_voulu() || reglages::animations() != Mode::Normal {
        return;
    }
    let debut = monotonic_ms();
    fond_frame::d_emblee(true);
    crate::fs::atelier::attend(3_000);
    let (x, y, l, h) = place_jauge(fb::width() as u32, fb::height() as u32);
    while fond_frame::espere() && monotonic_ms() - debut < PATIENCE {
        fond::tourne();
        if fond_frame::lance() {
            if let Some(prepare) = prepare.take() {
                prepare();
                pose_decor(255);
            }
        }
        // Un souffle dans la jauge pleine : la machine travaille.
        let t = (monotonic_ms() - debut) % 1_600;
        let p = applique(Courbe::EntreeSortieCubique, (t.min(1_600 - t) * PLEIN as u64 / 800) as u32);
        efface(x as usize, y as usize, l as usize, h as usize);
        pose_jauge(PLEIN, 255 - p * 120 / PLEIN);
        pose_marque(marque, 255);
        montre();
    }
    fond_frame::d_emblee(false);
    crate::serial_println!("BOUCHAUD_ACCUEIL_FOND anime={} attente_ms={}", fond_frame::active() as u8, monotonic_ms() - debut);
}

static A_LEVER: AtomicBool = AtomicBool::new(false);
/// L'ecran de demarrage est encore la : `arrivee` le levera, tout etant pret.
pub fn a_lever() { A_LEVER.store(true, Ordering::Relaxed); }

/// Du decor de demarrage au fond du bureau. `prepare` peint hors de vue ce qui
/// viendra ensuite : fait apres, il arretait le fond pres d'une seconde.
fn revele(prepare: &mut dyn FnMut()) {
    let marque = marque();
    // La jauge finit sa course avant que le decor ne parte.
    let depuis = crate::platform::pc::ecran_faute::jauge_affichee();
    if depuis > 0 {
        pose_decor(255);
        pose_marque(&marque, 255);
        let (x, y, l, h) = place_jauge(fb::width() as u32, fb::height() as u32);
        joue(260, Courbe::SortieCubique, |p| {
            efface(x as usize, y as usize, l as usize, h as usize);
            pose_jauge(depuis + PLEIN.saturating_sub(depuis) * p / PLEIN, 255);
            fb::present();
        });
    }
    let mut prepare = Some(prepare);
    attend_le_fond(&marque, &mut prepare);
    if let Some(prepare) = prepare { prepare(); }
    let debut = monotonic_ms();
    DERNIERE_MS.store(debut, Ordering::Relaxed);
    TROU_MS.store(0, Ordering::Relaxed);
    loop {
        let t = monotonic_ms();
        super::atelier::fond::tourne();
        let p = if reglages::animations() == Mode::Aucun { PLEIN } else { avance(t, debut, 520, Courbe::EntreeSortieCubique) };
        fb::reset_clip();
        super::atelier::fond::dessine();
        if p == PLEIN {
            fb::present();
            return;
        }
        pose_decor((255 - p * 255 / PLEIN) as u8);
        // La marque part la premiere, sa jauge pleine avec elle.
        let reste = 255 - (p * 2).min(PLEIN) * 255 / PLEIN;
        if reste > 0 {
            pose_marque(&marque, reste);
            pose_jauge(PLEIN, reste);
        }
        montre();
    }
}

/// Un element du bureau qui prend sa place : ses pixels, sans le fond.
struct Venue {
    x: usize,
    y: usize,
    l: usize,
    pixels: Vec<u32>,
    debut: u64,
    /// D'ou il vient, en pixels : negatif, d'en haut.
    ecart: i32,
}

const DUREE_VENUE: u64 = 460;

impl Venue {
    /// Peint l'element une fois, hors de vue, et n'en garde que ce qui differe
    /// du fond.
    fn prend((x, y, l, h): (i32, i32, i32, i32), debut: u64, ecart: i32, peintre: &dyn Fn()) -> Option<Venue> {
        let (x0, y0) = (x.max(0) as usize, y.max(0) as usize);
        let l = ((x + l).max(0) as usize).min(fb::width()).checked_sub(x0)?;
        let h = ((y + h).max(0) as usize).min(fb::height()).checked_sub(y0)?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(l * h).ok()?;
        fb::set_clip(x0, y0, l, h);
        super::widgets::draw_fond();
        for j in y0..y0 + h {
            pixels.extend_from_slice(crate::drivers::gfx::tampon_bureau().get(j * fb::width() + x0..j * fb::width() + x0 + l)?);
        }
        peintre();
        for (j, ligne) in pixels.chunks_exact_mut(l.max(1)).enumerate() {
            let depart = (y0 + j) * fb::width() + x0;
            let peinte = crate::drivers::gfx::tampon_bureau().get(depart..depart + l)?;
            for (avant, apres) in ligne.iter_mut().zip(peinte) {
                let differe = (*avant ^ *apres) & 0xff_ffff != 0;
                *avant = if differe { 0xff00_0000 | apres & 0xff_ffff } else { 0 };
            }
        }
        fb::reset_clip();
        Some(Venue { x: x0, y: y0, l, pixels, debut, ecart })
    }

    /// Rend vrai tant que l'element bouge.
    fn pose(&self, t: u64, deplace: bool) -> bool {
        if t < self.debut {
            return true;
        }
        let p = avance(t, self.debut, DUREE_VENUE, Courbe::SortieCubique);
        let dy = if deplace { self.ecart * (PLEIN - p) as i32 / PLEIN as i32 } else { 0 };
        let opacite = p * 255 / PLEIN;
        let mut rangee = Vec::with_capacity(self.l);
        for (j, ligne) in self.pixels.chunks_exact(self.l.max(1)).enumerate() {
            let y = (self.y + j) as i32 + dy;
            if y < 0 || y as usize >= fb::height() {
                continue;
            }
            rangee.clear();
            rangee.extend(ligne.iter().map(|v| if *v == 0 { 0 } else { opacite << 24 | v & 0xff_ffff }));
            fb::blit_argb_span(self.x, y as usize, &rangee);
        }
        p < PLEIN
    }
}

/// La barre descend, le Dock monte, puis les widgets arrivent un a un.
/// `widgets_prets` les fait avancer et dit quand ils ont leur image.
pub fn arrivee(barre: (i32, i32, i32, i32), dock: (i32, i32, i32, i32), peint_barre: &dyn Fn(), peint_dock: &dyn Fn(),
               mut widgets_prets: impl FnMut() -> bool) {
    /// Au-dela, ce qui est pret s'affiche tel quel.
    const ATTENTE_WIDGETS: u64 = 700;
    let mode = reglages::animations();
    if fb::width() == 0 {
        return;
    }
    let deplace = mode == Mode::Normal;
    let mut venues = Vec::new();
    let mut prepare = || if mode != Mode::Aucun {
        // Datees du debut du mouvement, ci-dessous.
        venues.extend(Venue::prend(barre, 0, -barre.3, peint_barre));
        venues.extend(Venue::prend(dock, 60, 70, peint_dock));
    };
    if A_LEVER.swap(false, Ordering::Relaxed) { revele(&mut prepare); } else { prepare(); }
    if mode == Mode::Aucun {
        return;
    }
    let debut = monotonic_ms();
    for v in &mut venues { v.debut += debut; }
    let (mut images, mut widgets_la) = (0u32, false);
    loop {
        let pret = widgets_prets();
        let t = monotonic_ms();
        if !widgets_la && (pret || t - debut > ATTENTE_WIDGETS) {
            widgets_la = true;
            for (rang, zone) in super::widgets::zones_widgets().into_iter().enumerate() {
                venues.extend(Venue::prend(zone, t.max(debut + 160) + 90 * rang as u64, 26, &super::widgets::draw_widget));
            }
        }
        fb::reset_clip();
        super::atelier::fond::tourne();
        super::widgets::draw_fond();
        let mut bouge = !widgets_la;
        for v in &venues {
            bouge |= v.pose(t, deplace);
        }
        let (mx, my) = super::mouse::pos();
        super::widgets::draw_cursor(mx, my);
        images += 1;
        if !bouge {
            fb::present();
            break;
        }
        montre();
    }
    crate::serial_println!("BOUCHAUD_ACCUEIL images={} duree_ms={} elements={} trou_max_ms={}", images, monotonic_ms() - debut, venues.len(),
        TROU_MS.load(Ordering::Relaxed));
}

// --- Le depart ---------------------------------------------------------------

/// Peut-on dormir ici ? Un arret demande hors de toute tache ne s'anime pas.
fn anime() -> bool {
    crate::kernel::task::try_current().is_some() && reglages::animations() != Mode::Aucun
}

/// Joue `image(avancement)` jusqu'a `PLEIN`, ou la derniere seulement.
fn joue(duree: u64, courbe: Courbe, mut image: impl FnMut(u32)) {
    let debut = monotonic_ms();
    while anime() {
        let p = avance(monotonic_ms(), debut, duree, courbe);
        if p == PLEIN {
            break;
        }
        image(p);
        crate::kernel::task::sleep_ticks(8);
    }
    image(PLEIN);
}

/// Repeint le decor sur une zone, pour y dessiner de nouveau.
pub fn efface(x: usize, y: usize, l: usize, h: usize) {
    for j in y..(y + h).min(fb::height()) {
        fb::fill_rect_rgb(x, j, l, 1, fond_a(j as u32, fb::height() as u32));
    }
}

/// Le bureau s'efface derriere le decor, puis la marque apparait.
pub fn depart() {
    fb::reset_clip();
    // Chaque image couvre ce qui restait de la precedente.
    let mut couvert = 0;
    joue(380, Courbe::EntreeSortieCubique, |p| {
        let pas = if p == PLEIN { 255 } else { (p - couvert) * 255 / (PLEIN - couvert) };
        couvert = p;
        if pas > 0 {
            pose_decor(pas as u8);
            fb::present();
        }
    });
    let marque = marque();
    let (x, y) = place_marque(fb::width() as u32, fb::height() as u32);
    let (jx, jy, jl, jh) = place_jauge(fb::width() as u32, fb::height() as u32);
    joue(240, Courbe::SortieCubique, |p| {
        efface(x as usize, y as usize, COTE_MARQUE as usize, COTE_MARQUE as usize);
        efface(jx as usize, jy as usize, jl as usize, jh as usize);
        pose_marque(&marque, p * 255 / PLEIN);
        pose_jauge(0, p * 255 / PLEIN);
        fb::present();
    });
}

/// Fait glisser la jauge du depart de `avant` a `apres`, avec sa legende.
pub fn etape(texte: &str, avant: u32, apres: u32) {
    let (x, y, l, h) = place_jauge(fb::width() as u32, fb::height() as u32);
    let (x, y, l, h) = (x as usize, y as usize, l as usize, h as usize);
    const LARGE: usize = 420;
    let (tx, ty) = (fb::width().saturating_sub(LARGE) / 2, y + 24);
    fb::reset_clip();
    efface(tx, ty, LARGE, 24);
    let w = fb::text_width(texte, 14.0, false);
    fb::draw_text_prop(fb::width().saturating_sub(w) / 2, ty, texte, 0x9a9aa2, 14.0, false);
    fb::present_rect(tx, ty, LARGE, 24);
    joue(180, Courbe::SortieCubique, |p| {
        efface(x, y, l, h);
        pose_jauge(avant + (apres.saturating_sub(avant)) * p / PLEIN, 255);
        fb::present_rect(x, y, l, h);
    });
}

/// Tout s'eteint doucement.
pub fn noir() {
    let mut couvert = 0;
    joue(320, Courbe::EntreeSortieCubique, |p| {
        let pas = if p == PLEIN { 255 } else { (p - couvert) * 255 / (PLEIN - couvert) };
        couvert = p;
        if pas > 0 {
            for y in 0..fb::height() {
                fb::blend_rect_rgb(0, y, fb::width(), 0, pas as u8);
            }
            fb::present();
        }
    });
}
