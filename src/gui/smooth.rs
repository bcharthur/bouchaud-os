//! BOUCHAUD_SMOOTH_V1 : la barre du bureau, dessinee hors du noyau par
//! `/bin/smooth` (`userland/apps/smooth`), avec les propres vues de Smooth.
//!
//! Le bureau lui dit ce qui est ouvert et ce que mesure la machine ; elle rend
//! une image et la place de ses ilots. Le bureau pose le verre dessous, les
//! pixels dessus, et vise les clics d'apres ces places. Sans elle, ou si elle
//! meurt, la barre du noyau reprend et elle est relancee.

use alloc::{string::String, vec::Vec};
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering::{Acquire, Release}};

use crate::gui::atelier::{dock::{Boite, HAUTEUR_ZONE, MAX_CELLULES}, ilots::Ilot, matiere, reglages};
use crate::gui::client::Client;
use crate::gui::framebuffer as fb;
use crate::gui::window::{self, Win};
use crate::gui::windowing::Rect;
use crate::kernel::sync::{SleepMutex, SpinLock};

const CHEMIN: &str = "/bin/smooth";
const HAUTEUR: usize = HAUTEUR_ZONE as usize;
/// Relances apres une mort, avant de s'en tenir a la barre du noyau.
const RELANCES: u8 = 5;

/// Les ilots, en coordonnees d'ecran : ceux de `Ilot`, puis les applications.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Disposition { boites: [Boite; 5], cellules: usize }

impl Disposition {
    /// `cellules:u32`, puis `x y w h` (i32) par ilot, relatifs a sa bande. Rien
    /// n'en sort : une barre defaillante ne prend pas les clics des fenetres.
    fn lit(o: &[u8], largeur: i32, haut: i32) -> Option<Disposition> {
        if o.len() != 84 { return None; }
        let n = |i: usize| i32::from_le_bytes([o[i], o[i + 1], o[i + 2], o[i + 3]]);
        let mut boites = [Boite::default(); 5];
        for (i, b) in boites.iter_mut().enumerate() {
            let (x, y, w, h) = (n(4 + i * 16), n(8 + i * 16), n(12 + i * 16), n(16 + i * 16));
            if w == 0 { continue; }
            if x < 0 || y < 0 || w < 0 || h <= 0 || x > largeur || y > HAUTEUR as i32
                || w > largeur - x || h > HAUTEUR as i32 - y { return None; }
            *b = Boite { x, y: haut + y, w, h };
        }
        let cellules = usize::try_from(n(0)).ok().filter(|&c| (1..=MAX_CELLULES).contains(&c))?;
        (boites[Ilot::Etat as usize].w > 0 && boites[4].w > 0).then_some(Disposition { boites, cellules })
    }
}

static PRETE: AtomicBool = AtomicBool::new(false);
static DISPOSITION: SpinLock<Option<Disposition>> = SpinLock::new(None);
/// `HAUTEUR` lignes de la largeur de l'ecran, ARGB non premultiplie.
static IMAGE: SleepMutex<Vec<u32>> = SleepMutex::new(Vec::new());

/// BOUCHAUD_BUREAU_RELEVE_V1 : le bureau est tombe en la tenant.
pub fn image_a_moi() -> bool { IMAGE.est_a_moi() }
/// # Safety
/// Voir `SleepMutex::rend_abandonne`.
pub unsafe fn rend_image() { IMAGE.rend_abandonne() }
pub fn avec_image_tenue(f: impl FnOnce()) { let _tenue = IMAGE.lock(); f() }
/// Le programme de la barre repart avec le bureau.
pub fn oublie() { *DISPOSITION.lock() = None; PRETE.store(false, Release); }

/// Smooth montre-t-elle la barre ?
pub fn prete() -> bool { PRETE.load(Acquire) }

fn disposition() -> Option<Disposition> { if prete() { *DISPOSITION.lock() } else { None } }

/// Les quatre premiers ilots, dans l'ordre de `Ilot`.
pub fn ilots() -> Option<[Boite; 4]> {
    disposition().map(|d| [d.boites[0], d.boites[1], d.boites[2], d.boites[3]])
}

/// L'ilot des applications et son nombre de cases, la premiere ouvrant le lanceur.
pub fn applications() -> Option<(Boite, usize)> { disposition().map(|d| (d.boites[4], d.cellules)) }

/// Le programme de la barre, du cote du bureau.
#[derive(Default)]
pub struct Barre {
    client: Option<Client>,
    lancements: u8,
    /// Pas de relance avant cet instant.
    pas_avant: u64,
    signature: u64,
    envoye: u64,
    dedans: bool,
}

impl Barre {
    /// Un tour : lance, dit l'etat, releve l'image. Vrai si la barre est a repeindre.
    pub fn tour(&mut self, wins: &[Win], cwd: usize, maintenant: u64) -> bool {
        let Some(client) = self.client.as_mut() else {
            if self.lancements <= RELANCES && maintenant >= self.pas_avant { self.lance(cwd); }
            return false;
        };
        if !client.vivant() {
            crate::serial_println!("BOUCHAUD_SMOOTH_FIN pid={} lancements={}", client.pid, self.lancements);
            self.client = None;
            self.pas_avant = maintenant + 1000;
            *DISPOSITION.lock() = None;
            return PRETE.swap(false, Release);
        }
        let signature = signature(wins);
        if (signature != self.signature || maintenant.saturating_sub(self.envoye) >= 1000)
            && client.envoie_etat_bureau(&etat(wins)) {
            (self.signature, self.envoye) = (signature, maintenant);
        }
        if !client.pompe() { return false; }
        let (l, haut) = (fb::width(), fb::height() as i32 - HAUTEUR as i32);
        let mut deplacee = false;
        if let Some(o) = client.ilots.take() {
            let Some(d) = Disposition::lit(&o, l as i32, haut) else {
                crate::serial_println!("BOUCHAUD_SMOOTH_ILOTS_REFUSES");
                return false;
            };
            *DISPOSITION.lock() = Some(d);
            deplacee = true;
        } else if DISPOSITION.lock().is_none() {
            return false;
        }
        let mut image = IMAGE.lock();
        image.resize(l * HAUTEUR, 0);
        for (y, ligne) in image.chunks_mut(l).enumerate() {
            crate::gui::widgets::copie_face_client(client, y, 0, 0, ligne);
        }
        drop(image);
        if !PRETE.swap(true, Release) {
            crate::serial_println!("BOUCHAUD_SMOOTH_PRETE pid={}", client.pid);
        }
        // Les bancs visent la barre d'apres cette ligne : pas avant que le
        // bureau n'ecoute les clics.
        if deplacee && crate::gui::window_manager::BUREAU_OUVERT.load(Acquire) { crate::gui::window_manager::journalise_demarrer(window::fenetres_autres(wins).count()); }
        true
    }

    fn lance(&mut self, cwd: usize) {
        self.lancements += 1;
        let zone = (fb::width(), HAUTEUR);
        match Client::lance_avec(CHEMIN, "Smooth", cwd, zone, zone, &[]) {
            Ok(mut client) => {
                crate::serial_println!("BOUCHAUD_SMOOTH_LANCE pid={}", client.pid);
                client.envoie_configuration(false);
                self.client = Some(client);
                // Un nouveau programme ne sait rien : tout lui redire.
                (self.signature, self.envoye) = (0, 0);
            }
            Err(e) => {
                crate::serial_println!("BOUCHAUD_SMOOTH_ABSENT {}", e);
                self.lancements = RELANCES + 1;
            }
        }
    }

    /// Faut-il l'attendre au demarrage du bureau ?
    pub fn attendue(&self) -> bool { self.client.is_some() && !prete() }

    /// Le pointeur, tant qu'il est sur la bande ; `libre` : aucun panneau ouvert.
    pub fn pointeur(&mut self, x: i32, y: i32, boutons: u32, libre: bool) {
        let Some(client) = self.client.as_mut() else { return };
        let y = y - (fb::height() as i32 - HAUTEUR as i32);
        let dedans = libre && y >= 0 && window::dock_visible();
        if dedans { client.envoie_pointeur(x, y, boutons); }
        else if self.dedans { client.envoie_pointeur(-1, -1, 0); }
        self.dedans = dedans;
    }
}

/// Ce qui, en changeant, doit se voir tout de suite. Le reste attend la seconde.
fn signature(wins: &[Win]) -> u64 {
    use crate::gui::degats::mele;
    let (p, c) = (reglages::palette(), reglages::choix());
    let mut e = mele(0xcbf2_9ce4_8422_2325, p.accent as i64);
    for v in [reglages::apparence() as i64, c.loupe as i64, c.bond as i64, c.processeur as i64, c.memoire as i64,
        c.date as i64, reglages::diagnostic() as i64] { e = mele(e, v); }
    for &k in c.barre.kinds() { e = mele(e, k as i64); }
    for w in wins { e = mele(mele(mele(e, w.id.get() as i64), w.min as i64), w.title.len() as i64); }
    e
}

/// Lignes `cle=valeur`, lues par `userland/apps/smooth/src/bureau.rs`.
fn etat(wins: &[Win]) -> String {
    use crate::gui::widgets;
    let (p, c) = (reglages::palette(), reglages::choix());
    let mut t = String::with_capacity(1024);
    let m = crate::kernel::system_metrics::current().unwrap_or_default();
    let d = crate::arch::x86_64::rtc::maintenant_lisse();
    let _ = writeln!(t, "sombre={}", (reglages::apparence() == crate::gui::atelier::theme::Apparence::Sombre) as u8);
    let _ = writeln!(t, "accent=#{:06x}", p.accent & 0xff_ffff);
    let _ = writeln!(t, "loupe={}\nbond={}\nprocesseur={}\nmemoire={}\ndate={}", c.loupe, c.bond as u8, c.processeur as u8,
        c.memoire as u8, c.date as u8);
    let _ = writeln!(t, "calme={}", (reglages::animations() != crate::gui::atelier::animations::Mode::Normal) as u8);
    let _ = writeln!(t, "cpu={}\nram={} {}", m.cpu_busy_pct.unwrap_or(0), m.ram_used_bytes, m.ram_total_bytes);
    let _ = writeln!(t, "heure={} {} {} {} {} {}", d.year, d.month, d.day, d.hour, d.minute, d.second);
    let _ = writeln!(t, "reseau={} {}", (widgets::etat_reseau() == widgets::EtatReseau::Connecte) as u8,
        crate::drivers::e1000::wifi_porte_le_trafic() as u8);
    if let Some(b) = crate::kernel::portable::batterie() {
        let _ = writeln!(t, "batterie={} {} {} {}", b.pourcent, b.charge as u8, b.secteur as u8, b.minutes.unwrap_or(0));
    }
    let _ = writeln!(t, "son={} {} {}", crate::drivers::ac97::pret() as u8, crate::drivers::ac97::volume(),
        crate::drivers::ac97::muet() as u8);
    let focus = widgets::indice_focus(wins);
    // Un titre vient d'un programme : ni tabulation, ni nouvelle ligne.
    let propre = |nom: &str| nom.chars().filter(|c| !c.is_control()).take(40).collect::<String>();
    if reglages::diagnostic() {
        let s = crate::gui::frame_clock::snapshot();
        let _ = writeln!(t, "pastille={} images par seconde", if s.active { s.fps_arrondi() } else { 0 });
    } else if focus.is_some() {
        let _ = writeln!(t, "pastille={}", propre(widgets::application_active(wins)));
    }
    let mut app = |image: &str, nom: &str, epingle: bool, rangs: &mut dyn Iterator<Item = usize>| {
        let _ = write!(t, "app={}\t{}\t{}\t", image, propre(nom), epingle as u8);
        for i in rangs { let _ = write!(t, "{}{},", if focus == Some(i) { "*" } else { "" }, wins[i].id.get()); }
        let _ = writeln!(t);
    };
    // Le meme ordre que les cases du clic : epinglees, puis les autres fenetres.
    for (k, (nom, kind)) in window::epingles().enumerate().take(MAX_CELLULES) {
        let image = crate::gui::icones::pour_kind(kind).map_or("", |i| crate::gui::icones::NOMS[i]);
        app(image, nom, true, &mut (0..wins.len()).filter(|&i| window::epingle_de(&wins[i]) == Some(k)));
    }
    for i in window::fenetres_autres(wins).take(MAX_CELLULES) {
        app(widgets::image_fenetre(&wins[i]), &wins[i].title, false, &mut core::iter::once(i));
    }
    t
}

/// Le verre du bureau sous chaque ilot, puis les pixels de Smooth.
pub fn dessine() {
    let Some(d) = disposition() else { return };
    let plaques = || d.boites.iter().filter(|b| b.w > 0).map(|b| Rect::new(b.x, b.y, b.w as u32, b.h as u32));
    // Les ombres d'abord : aucune ne tombe sur l'ilot voisin.
    for r in plaques() { matiere::ombre_verre(r, r.height / 2, i32::MIN); }
    for r in plaques() {
        if fb::decoupe_touche(r.x as usize, r.y as usize, r.width as usize, r.height as usize) {
            matiere::plaque_dock(r, r.height / 2);
        }
    }
    let (l, haut) = (fb::width(), fb::height().saturating_sub(HAUTEUR));
    let (_, y0, _, y1) = fb::clip_rect();
    let image = IMAGE.lock();
    for y in y0.max(haut)..y1.min(haut + HAUTEUR) {
        if let Some(ligne) = image.get((y - haut) * l..(y - haut + 1) * l) { fb::blit_argb_span(0, y, ligne); }
    }
}
