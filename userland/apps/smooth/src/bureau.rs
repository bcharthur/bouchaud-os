//! La barre du bureau, vivante (BOUCHAUD_SMOOTH_V1).
//!
//! Une application de la bibliothèque `bo` : le bureau lui envoie ce qui est ouvert et ce que mesure la machine
//! (`src/gui/smooth.rs`), elle rend une image et la place de ses îlots. La disposition, le contenu et les ressorts sont ceux
//! de Smooth ; le verre et les ombres sont posés par le bureau, dessous.
use crate::state::*;
use crate::ui::{draw_sprite, Ctx, Out, Ui};
use crate::{layout, views};
use bo::protocole::Genre;
use bo::{Event, Window};
use smooth_compose::{Bitmap, Gfx, Painter};
use smooth_core::color::Color;
use smooth_core::config::{AtRest, Config, DateShows, Island, Symbol};
use smooth_core::date::Date;
use smooth_core::tasks::Task;
use smooth_core::{rect, Rect};
use smooth_motion::{Animated, Motion, Style};
use smooth_platform as os;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Le bureau n'accepte pas plus de cases (`dock::MAX_CELLULES`), lanceur compris.
const CELLULES_MAX: usize = 24;

/// L'écran a une seule barre.
const ECRAN: isize = 1;
/// L'ordre des places envoyées au bureau (`Disposition::lit`).
const ILOTS: [Island; 5] = [Island::Cpu, Island::Memory, Island::Status, Island::Pill, Island::Apps];
/// Portée de la loupe et hauteur d'un saut, dans Smooth (`surface.rs`).
const PORTEE: f32 = 92.0;
const SAUT: f32 = 15.0;
/// Pas entre deux images d'un mouvement : l'écran du bureau va à 100 Hz.
const IMAGE: Duration = Duration::from_millis(10);

struct Barre {
    gfx: Rc<Gfx>,
    st: State,
    /// Taille de la bande.
    l: i32,
    h: i32,
    px: Vec<u32>,
    places: Vec<(Island, Rect)>,
    zones: HashMap<Island, Out>,
    pointeur: (f32, f32),
    loupe: Animated,
    sauts: HashMap<String, Instant>,
    bond: bool,
    motion: Motion,
    seconde: i64,
}

impl Barre {
    fn new(l: i32, h: i32) -> os::Result<Barre> {
        smooth_core::i18n::set_language("fr");
        let gfx = crate::gfx()?;
        gfx.shared.set_locale(smooth_core::i18n::tag(), smooth_core::i18n::zero());
        let mut cfg = Config::default();
        cfg.pill.at_rest = AtRest::Words;
        cfg.bar.labels = false;
        let look = os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "fr", accent: None };
        Ok(Barre {
            gfx,
            st: State::new(cfg, look),
            l,
            h,
            px: vec![0; (l * h) as usize],
            places: vec![],
            zones: HashMap::new(),
            pointeur: (-1.0, -1.0),
            loupe: Animated::new(0.0),
            sauts: HashMap::new(),
            bond: true,
            motion: Motion::default(),
            seconde: -1,
        })
    }

    /// Ce que le bureau vient de dire.
    fn apprend(&mut self, texte: &str) {
        let st = &mut self.st;
        let valeurs = |v: &str| v.split(' ').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u64>>();
        let (mut sombre, mut accent, mut memoire, mut processeur) = (true, st.accent, true, true);
        (st.tasks, st.wins, st.apps, st.active) = (vec![], vec![], vec![], 0);
        st.cfg.pill.words.clear();
        // Une ligne absente : cette machine n'a pas de batterie.
        st.battery = None;
        for (cle, v) in texte.lines().filter_map(|l| l.split_once('=')) {
            let oui = v == "1";
            match cle {
                "sombre" => sombre = oui,
                "accent" => accent = Color::parse(v).unwrap_or(accent),
                "loupe" => st.cfg.bar.growth = 1.0 + 0.4 * v.parse::<f32>().unwrap_or(100.0) / 100.0,
                "bond" => self.bond = oui,
                "calme" => self.motion.style = if oui { Style::Calm } else { Style::Springy },
                "processeur" => processeur = oui,
                "memoire" => memoire = oui,
                "date" => st.cfg.status.date = if oui { Config::default().status.date } else { DateShows::Off },
                "cpu" => st.stats.cpu = v.parse::<f32>().unwrap_or(0.0) / 100.0,
                "ram" => {
                    if let [u, t] = valeurs(v)[..] {
                        (st.stats.mem_used, st.stats.mem_total) = (u, t);
                    }
                }
                "heure" => {
                    if let [a, m, j, h, min, s] = valeurs(v)[..] {
                        st.day = Date::new(a as _, m as _, j as _);
                        st.now = st.day.at((h * 60 + min) as i64) + s as i64;
                    }
                }
                "reseau" => {
                    if let [relie, sans_fil] = valeurs(v)[..] {
                        st.net.online = relie == 1;
                        st.net.name = if relie == 1 { "Bouchaud OS".into() } else { String::new() };
                        (st.net.wireless, st.net.bars) = (sans_fil == 1, 4);
                    }
                }
                "batterie" => {
                    if let [percent, charging, plugged, minutes] = valeurs(v)[..] {
                        st.battery = Some(os::power::Battery {
                            percent: percent.min(100) as u8,
                            charging: charging == 1,
                            plugged: plugged == 1,
                            saver: false,
                            minutes: (minutes > 0).then_some(minutes as u32),
                        });
                    }
                }
                "son" => {
                    if let [pret, volume, muet] = valeurs(v)[..] {
                        st.cfg.status.show(Symbol::Sound, pret == 1);
                        (st.sound.volume, st.sound.muted) = (volume as f32 / 100.0, muet == 1);
                    }
                }
                "pastille" => st.cfg.pill.words = v.into(),
                "app" => {
                    let mut c = v.split('\t');
                    let (image, nom, epingle) = (c.next().unwrap_or(""), c.next().unwrap_or(""), c.next() == Some("1"));
                    let mut windows: Vec<isize> = vec![];
                    for f in c.next().unwrap_or("").split(',') {
                        let Ok(n) = f.trim_start_matches('*').parse() else { continue };
                        if f.starts_with('*') {
                            st.active = n;
                        }
                        windows.push(n);
                    }
                    let id = if epingle { image.to_string() } else { format!("{image}#{}", windows.first().unwrap_or(&0)) };
                    st.wins.extend(windows.iter().map(|w| os::wins::Win {
                        hwnd: *w,
                        title: nom.into(),
                        aumid: id.clone(),
                        exe: String::new(),
                        pid: 0,
                        minimized: false,
                        monitor: ECRAN,
                    }));
                    st.apps.push(os::apps::App { id: id.clone(), name: nom.into(), ..Default::default() });
                    st.tasks.push(Task { id, windows, pinned: epingle });
                }
                _ => {}
            }
        }
        st.opened = st.wins.iter().map(|w| w.hwnd).collect();
        st.accent = accent;
        st.colour(sombre, accent);
        let voulus = [(Island::Memory, memoire), (Island::Cpu, processeur), (Island::Status, true), (Island::Pill, true), (Island::Apps, true)];
        st.cfg.bar.order = voulus.into_iter().filter(|v| v.1).map(|v| v.0).collect();
        // Un relevé par seconde, comme la courbe de Smooth.
        if st.now != self.seconde {
            self.seconde = st.now;
            st.cpu.push_back(st.stats.cpu);
            while st.cpu.len() > 60 {
                st.cpu.pop_front();
            }
        }
        let vivantes: Vec<String> = st.tasks.iter().map(|t| t.id.clone()).collect();
        self.sauts.retain(|k, _| vivantes.contains(k));
    }

    fn ctx(&self) -> Ctx {
        // La disposition compte depuis le bas de l'écran : la bande suffit comme hauteur.
        Ctx { apps: 24, monitor: ECRAN, w: self.l as f32, h: self.h as f32 }
    }

    /// Place les îlots. Rend les places à dire au bureau.
    fn dispose(&mut self) -> Vec<u8> {
        let mut ctx = self.ctx();
        self.places = layout::islands(&self.st, &self.gfx.shared, &mut ctx, None);
        // Ce qui ne tient pas n'est pas montré : le bureau n'a pas de liste à ouvrir derrière un bouton « plus ».
        let tient = ctx.apps.min(CELLULES_MAX - 1);
        if self.st.tasks.len() > tient {
            self.st.tasks.truncate(tient);
            ctx = self.ctx();
            self.places = layout::islands(&self.st, &self.gfx.shared, &mut ctx, None);
        }
        for p in &mut self.places {
            p.1 = rect(p.1.x.round(), p.1.y.round(), p.1.w.round(), p.1.h.round());
        }
        let mut o = (1 + self.st.tasks.len() as u32).to_le_bytes().to_vec();
        for i in ILOTS {
            let r = self.places.iter().find(|p| p.0 == i).map_or(Rect::default(), |p| p.1);
            for v in [r.x, r.y, r.w, r.h] {
                o.extend((v as i32).to_le_bytes());
            }
        }
        o
    }

    fn en_mouvement(&self, t: Instant) -> bool {
        !self.loupe.settled(t) || self.sauts.values().any(|d| t < *d + self.motion.hop())
    }

    /// Redessine un îlot dans la bande, toute la hauteur : ses icônes en débordent.
    fn peint(&mut self, i: Island, t: Instant) {
        let Some(&(_, r)) = self.places.iter().find(|p| p.0 == i) else { return };
        let marge = if i == Island::Apps { 6.0 } else { 0.0 };
        let (x, w) = ((r.x - marge).max(0.0), r.w + 2.0 * marge);
        // La première passe dit quelles images il faut.
        for _ in 0..2 {
            let mut out = Out::default();
            let image = self.gfx.offscreen(w as u32, self.h as u32, 1.0, |p| out = self.dessine(p, i, r.offset(-x, 0.0), t));
            self.zones.insert(i, out);
            let voulues: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
            if voulues.is_empty() {
                return self.pose(x as i32, w as i32, &image.unwrap_or_default());
            }
            for k in voulues {
                let b = crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra));
                self.st.icons.borrow_mut().insert(k, b);
            }
        }
    }

    fn dessine(&self, p: &mut Painter, i: Island, r: Rect, t: Instant) -> Out {
        let (st, ctx) = (&self.st, Ctx { apps: self.st.tasks.len(), ..self.ctx() });
        let mut out = Out::default();
        let place = self.places.iter().find(|q| q.0 == i).map_or(Rect::default(), |q| q.1);
        let (x, y) = (self.pointeur.0 - place.x, self.pointeur.1 - place.y);
        p.inner(r, |p| {
            let mut ui = Ui::new(p, st, ctx);
            views::draw(&mut ui, &What::Island(i));
            out = ui.done();
            if let Some((s, rond)) = out.spots.iter().rev().find(|s| s.r.contains(x, y)).and_then(|s| Some((s, s.glow?))) {
                p.fill(s.r, rond, st.pal.text.alpha(0.07));
            }
            let force = self.loupe.value(t);
            for s in out.sprites.iter().rev() {
                let mut a = s.r;
                if s.magnify {
                    // La formule de `Lens::attach` : l'icône grandit sur sa base.
                    let pres = (1.0 - (a.cx() - x).abs() / PORTEE).max(0.0);
                    let k = 1.0 + force * (st.cfg.bar.grows() - 1.0) * pres * pres * (3.0 - 2.0 * pres);
                    let duree = self.motion.hop().as_secs_f32().max(0.001);
                    let leve = self.sauts.get(&s.key).map_or(0.0, |d| saut(t.saturating_duration_since(*d).as_secs_f32() / duree));
                    a = rect(a.cx() - a.w * k / 2.0, a.bottom() - a.h * k - SAUT * leve, a.w * k, a.h * k);
                }
                draw_sprite(p, &st.pal, &s.draw, a);
            }
        });
        out
    }

    /// BGRA prémultiplié vers les pixels de la bande, non prémultipliés.
    fn pose(&mut self, x: i32, w: i32, image: &[u8]) {
        for (y, ligne) in image.chunks_exact(4 * w.max(1) as usize).enumerate() {
            for (i, p) in ligne.chunks_exact(4).enumerate().take((self.l - x).max(0) as usize) {
                let a = p[3] as u32;
                let droit = |c: u8| if a == 0 { 0 } else { (c as u32 * 255 / a).min(255) };
                self.px[y * self.l as usize + x as usize + i] = a << 24 | droit(p[2]) << 16 | droit(p[1]) << 8 | droit(p[0]);
            }
        }
    }

    fn tout(&mut self, t: Instant) {
        self.px.fill(0);
        for i in ILOTS {
            self.peint(i, t);
        }
    }

    /// Le pointeur bouge : rend les îlots à redessiner.
    fn survole(&mut self, x: i32, y: i32, t: Instant) -> Vec<Island> {
        let sur = |b: &Barre| b.places.iter().find(|p| p.1.contains(b.pointeur.0, b.pointeur.1)).map(|p| p.0);
        let (avant, quitte) = (self.pointeur, sur(self));
        self.pointeur = (x as f32, y as f32);
        let entre = sur(self);
        if self.pointeur == avant {
            return vec![];
        }
        let force = (entre == Some(Island::Apps)) as u8 as f32;
        if self.loupe.target() != force {
            self.loupe.go(t, force, self.motion.follow());
        }
        let mut touches: Vec<Island> = [quitte, entre].into_iter().flatten().collect();
        touches.dedup();
        touches
    }

    /// Un clic lance l'application fermée qu'il désigne : son icône saute, comme dans Smooth.
    fn appuie(&mut self, t: Instant) {
        let Some(r) = self.places.iter().find(|p| p.0 == Island::Apps).map(|p| p.1) else { return };
        let (x, y) = (self.pointeur.0 - r.x, self.pointeur.1 - r.y);
        let sous = self.zones.get(&Island::Apps).and_then(|o| o.spots.iter().rev().find(|s| s.r.contains(x, y))?.pic.clone());
        if let Some(id) = sous.filter(|id| self.bond && self.st.tasks.iter().any(|t| t.id == *id && t.windows.is_empty())) {
            self.sauts.insert(id, t);
        }
    }
}

/// La hauteur d'un saut, de 0 à 1, à la part `t` de sa durée (`play::hop`) : l'envol, la chute, un petit rebond.
fn saut(t: f32) -> f32 {
    let arc = |de: f32, a: f32| if t > de && t < a { 1.0 - (2.0 * (t - de) / (a - de) - 1.0).powi(2) } else { 0.0 };
    arc(0.08, 0.64) + 0.16 * arc(0.64, 1.0)
}

/// Tant que le bureau vit.
pub fn run() -> os::Result<()> {
    let mut w = Window::open("Smooth").map_err(|e| e.to_string())?;
    let (l, h) = w.taille();
    let mut b = Barre::new(l, h)?;
    let (mut places, mut mesure) = (vec![], false);
    // Rien à montrer avant de savoir ce qui est ouvert.
    let mut sait = false;
    let mut a_peindre: Vec<Island> = vec![];
    loop {
        let t = Instant::now();
        let bouge = sait && b.en_mouvement(t);
        if sait && !w.en_attente() && (bouge || !a_peindre.is_empty()) {
            let mut voulus = std::mem::take(&mut a_peindre);
            if bouge && !voulus.contains(&Island::Apps) {
                voulus.push(Island::Apps);
            }
            if voulus.len() >= ILOTS.len() {
                b.tout(t);
            } else {
                voulus.into_iter().for_each(|i| b.peint(i, t));
            }
            w.presente(|toile| toile.pixels().copy_from_slice(&b.px)).map_err(|e| e.to_string())?;
            if !std::mem::replace(&mut mesure, true) {
                bo::journal(&format!("SMOOTH_BARRE premiere_us={} applications={}", t.elapsed().as_micros(), b.st.tasks.len()));
            }
        }
        // Le temps de dessiner est pris sur le pas : le mouvement garde sa cadence.
        let delai = bouge.then(|| IMAGE.saturating_sub(t.elapsed()).max(Duration::from_millis(1)));
        match w.attend(&[], delai) {
            Event::Bureau(o) => {
                b.apprend(&String::from_utf8_lossy(&o));
                let nouvelles = b.dispose();
                if nouvelles != places {
                    w.demande(Genre::IlotsBureau, &nouvelles).map_err(|e| e.to_string())?;
                    places = nouvelles;
                }
                sait = true;
                a_peindre = ILOTS.to_vec();
            }
            Event::Survol { x, y } => {
                for i in b.survole(x, y, Instant::now()) {
                    if !a_peindre.contains(&i) {
                        a_peindre.push(i);
                    }
                }
            }
            Event::Appui { .. } => b.appuie(Instant::now()),
            Event::Fermeture => return Ok(()),
            _ => {}
        }
    }
}

/// `barre etat.txt sortie.png LARGEUR [x y]` : la bande pour cet état, pointeur posé, sur un fond uni. Écrit aussi ce qu'elle
/// dirait au bureau et où sont les cases dessinées : `tests/barre.rs` compare les deux.
pub fn image(entree: &str, sortie: &str, reste: &[String]) -> os::Result<()> {
    let nombre = |n: usize| reste.get(n).and_then(|v| v.parse::<i32>().ok());
    let l = nombre(0).unwrap_or(1280);
    let mut b = Barre::new(l, 80)?;
    b.apprend(&std::fs::read_to_string(entree).map_err(|e| e.to_string())?);
    let dit = b.dispose();
    let t = Instant::now();
    if let (Some(x), Some(y)) = (nombre(1), nombre(2)) {
        b.survole(x, y, t);
        b.loupe.set(1.0);
    }
    b.tout(t);
    let premiere = t.elapsed();
    let t = Instant::now();
    for _ in 0..50 {
        b.peint(Island::Apps, t);
    }
    eprintln!("tout={premiere:?} applications={:?}", t.elapsed() / 50);
    let mots: Vec<String> = dit.chunks_exact(4).map(|o| i32::from_le_bytes([o[0], o[1], o[2], o[3]]).to_string()).collect();
    println!("ilots {}", mots.join(" "));
    let x = b.places.iter().find(|p| p.0 == Island::Apps).map_or(0.0, |p| p.1.x);
    for s in &b.zones[&Island::Apps].spots {
        println!("case {} {}", x + s.r.x, x + s.r.right());
    }
    let fond = [0x50u32, 0x30, 0x40];
    let mut bgra = vec![];
    for p in &b.px {
        let a = p >> 24;
        bgra.extend([0usize, 1, 2].map(|n| ((((p >> (8 * n)) & 255) * a + fond[n] * (255 - a)) / 255) as u8));
        bgra.push(255);
    }
    os::image::save_png(std::path::Path::new(sortie), &os::image::Pixels { w: l as _, h: 80, bgra })
}
