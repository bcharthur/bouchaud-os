// SPDX-License-Identifier: GPL-3.0-only
//! Le fond du bureau de Bouchaud OS, joue par frame-rust.
//!
//! ENTREE : `BO_SURFACE_FD` et `BO_GUI_FD`, donnes par le bureau ; un message
//! `Pointer` quand il est pret a montrer une image ; et le fond choisi
//! (`ordre.rs`). SORTIE : l'image, et sa version floutee (le verre des widgets)
//! dans les lignes sous l'ecran. Le bureau n'est servi que s'il y a du neuf :
//! une image fixe, ou un fond cache, ne coute rien.

use frame_fond::bureau::{Bureau, Evenement};
use frame_fond::film::{Film, Sonnette};
use frame_fond::ordre::{Ordre, Reponse, place};
use frame_fond::sortie::{Cadre, Sortie};
use frame_fond::{Fond, reconnait};
use frame_render::{
    ColorAdjustments, Dx12PresentationMode, GpuContext, GpuContextConfig, GpuPowerProfile, GraphicsBackendPreference,
    Live2DRenderer, SceneAlignment, SceneAssetSource, SceneQualityConfig, SceneRenderer,
};
use frame_scene::{AppSettings, WallpaperProject};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

type Echec = Box<dyn std::error::Error>;
/// Le fond livre avec le systeme.
const DEFAUT: &str = "/usr/lib/frame/fonds/carene";
/// Le bureau croit perdu un programme muet trop longtemps (`fond_frame.rs`).
const SIGNE_DE_VIE: Duration = Duration::from_secs(10);
const REGARDE: Duration = Duration::from_millis(250);

fn graine() -> u64 {
    std::env::var("BO_FOND_GRAINE").ok().and_then(|g| g.parse().ok())
        .unwrap_or_else(|| SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64))
}

/// La main, suivie sans a-coup : un ressort amorti, sans rebond.
struct Main { p: [f32; 2], v: [f32; 2] }

impl Main {
    fn suit(&mut self, but: [f32; 2], dt: f32) {
        const W: f32 = 22.0;
        for i in 0..2 {
            let (ecart, e) = (self.p[i] - but[i], (-W * dt).exp());
            let t = (self.v[i] + W * ecart) * dt;
            self.v[i] = (self.v[i] - W * t) * e;
            self.p[i] = but[i] + (ecart + t) * e;
        }
    }
}

enum Image { Scene(Box<SceneRenderer>), Live2d(Box<Live2DRenderer>), Film(Film) }

struct Lecteur { gpu: GpuContext, l: u32, h: u32, sonnette: Sonnette, graine: u64 }

impl Lecteur {
    fn charge(&self, chemin: &Path, r: &AppSettings) -> Result<Image, Echec> {
        let a = r.display_override_for_path(chemin);
        let mut p = r.property_overrides_for_path(chemin);
        match reconnait(chemin)? {
            Fond::Film(f) => Ok(Image::Film(Film::charge(&self.gpu, &f, &self.sonnette, &a, (self.l, self.h))?)),
            Fond::Scene(f) => {
                let mut q = SceneQualityConfig::from_settings(r);
                q.alignment = SceneAlignment::parse(&a.alignment);
                q.position = [a.position_x, a.position_y];
                q.color = ColorAdjustments::from_display_override(&a);
                // Une scene peut naitre differente a chaque demarrage.
                p.entry("graine".into()).or_insert_with(|| ((self.graine.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f64 / (1u64 << 24) as f64).into());
                let s = SceneAssetSource::open(&f, r.we_assets_override.as_deref())?.with_user_property_overrides(p);
                let s = SceneRenderer::load_offscreen_for_viewport_with_quality(&self.gpu, &s, Some((self.l, self.h)), q)?;
                Ok(Image::Scene(Box::new(s)))
            }
            Fond::Live2d(f) => {
                let projet = WallpaperProject::load_from_dir(f.parent().unwrap_or(&f)).ok();
                let dit = |n: &str| p.get(n).and_then(|v| v.as_str().map(str::to_string))
                    .or_else(|| projet.as_ref()?.all_properties().get(n)?.value.as_str().map(str::to_string));
                let couleur = dit("schemecolor").or_else(|| dit("backgroundcolor")).and_then(|c| frame_render::parse_live2d_bg_color(&c));
                let fond = dit("backgroundimage").filter(|b| !b.trim().is_empty())
                    .map(|b| f.parent().unwrap_or(&f).join(b.trim())).filter(|b| b.is_file());
                let mut m = Live2DRenderer::load_offscreen(&self.gpu, &f, couleur.unwrap_or([0.09, 0.11, 0.14]), fond.as_deref())?;
                m.set_alignment(SceneAlignment::parse(&a.alignment));
                Ok(Image::Live2d(Box::new(m)))
            }
        }
    }
}

/// Le fond voulu : l'ordre en cours, sinon les reglages, sinon (ou sur « Arrêter ») celui du systeme.
struct Choix { reglages: AppSettings, date: Option<SystemTime>, ordre: Option<Ordre>, joue: PathBuf }

impl Choix {
    /// Le fond des reglages, celui du prochain demarrage.
    fn voulu(&self) -> PathBuf {
        self.reglages.assignment_for_monitor("default").or_else(|| self.reglages.monitors.values().next())
            .map(|a| a.wallpaper_path.clone()).filter(|p| !self.reglages.wallpapers_stopped && p.exists()).unwrap_or_else(|| DEFAUT.into())
    }

    /// Le fond a charger, s'il change, et l'ordre auquel repondre.
    fn regarde(&mut self) -> Option<(PathBuf, Option<u64>)> {
        let ou = AppSettings::default_path();
        let date = std::fs::metadata(&ou).and_then(|m| m.modified()).ok();
        let ordre = Ordre::lit();
        let neuf = ordre.as_ref().filter(|o| self.ordre.as_ref().map(|a| a.numero) != Some(o.numero)).cloned();
        if date != self.date || neuf.is_some() {
            self.date = date;
            if let Ok(r) = AppSettings::load_or_default(&ou) { self.reglages = r; }
        }
        self.ordre = ordre;
        if let Some(o) = neuf {
            self.joue.clone_from(&o.chemin);
            return Some((o.chemin, Some(o.numero)));
        }
        // En pause, l'application arrete ses programmes : ne rien changer.
        if self.ordre.is_some() || place("pause").exists() { return None; }
        let voulu = self.voulu();
        if voulu == self.joue { return None; }
        self.joue.clone_from(&voulu);
        Some((voulu, None))
    }
}

/// La premiere image d'un fond : le bureau la montre au demarrage suivant, avant
/// que la carte ne serve (`src/gui/atelier/fond.rs`). `octets` : l'ecran, puis `origine`.
struct Premiere { octets: Vec<u8>, origine: String }

impl Premiere {
    fn garde(self) {
        let Some(maison) = std::env::var_os("HOME") else { return };
        std::thread::spawn(move || {
            let vers = PathBuf::from(maison).join(".local/share/frame-rust/premiere-image");
            if std::fs::read(&vers).is_ok_and(|v| v.get(self.octets.len()..) == Some(self.origine.as_bytes())) { return; }
            let neuf = vers.with_extension("neuf");
            let mut o = self.octets;
            o.extend_from_slice(self.origine.as_bytes());
            let fait = std::fs::create_dir_all(vers.parent().unwrap()).and_then(|()| std::fs::write(&neuf, &o)).and_then(|()| std::fs::rename(&neuf, &vers));
            println!("FRAME_FOND premiere_image={}", fait.err().map_or("gardee".into(), |e| e.to_string()));
        });
    }
}

fn joue() -> Result<(), Echec> {
    let mut bureau = Bureau::ouvre()?;
    let (l, h) = (bureau.largeur, bureau.ecran);
    let config = GpuContextConfig {
        backend: GraphicsBackendPreference::Vulkan, // OpenGL : voir applique.py
        dx12_presentation: Dx12PresentationMode::HwndSwapchain,
        power_profile: GpuPowerProfile::LowPower,
        allow_software_fallback: std::env::var_os("BO_FOND_LOGICIEL").is_some(),
    };
    let gpu = GpuContext::new(GpuContext::create_instance(config), None, config)?;
    println!("FRAME_FOND gpu={:?} {l}x{h}", gpu.summary().name);
    let mut sortie = Sortie::neuve(&gpu, l, h);
    let lecteur = Lecteur { gpu, l, h, sonnette: Sonnette::neuve()?, graine: graine() };
    let gpu = &lecteur.gpu;
    let mut choix = Choix { reglages: AppSettings::default(), date: None, ordre: None, joue: PathBuf::new() };
    let mut image: Option<Image> = None;
    // Le fond pendant lequel le lecteur precedent est tombe : ne pas y retourner.
    let essai = place("essai");
    let fatal = std::fs::read_to_string(&essai).ok().map(PathBuf::from);
    let debut = Instant::now();
    let (mut avant, mut vu, mut livre) = (debut, None::<Instant>, debut);
    let mut charge = None::<Instant>;
    let mut pause = false;
    let mut main = Main { p: [0.5; 2], v: [0.0; 2] };
    let (mut but, mut du, mut neuf, mut demande) = ([0.5f32; 2], false, false, debut);
    let mut suite = false;
    let (mut a_garder, mut premiere) = (false, None::<Premiere>);
    let (mut n, mut cumul, mut pire) = (0u32, 0u128, 0u128);
    bureau.salue()?;
    loop {
        if vu.is_none_or(|v| v.elapsed() >= REGARDE) {
            if let Some((chemin, numero)) = choix.regarde() {
                let t = Instant::now();
                let _ = std::fs::write(&essai, chemin.to_string_lossy().as_bytes());
                let lu = if fatal.as_deref() == Some(&*chemin) && numero.is_none() { Err("le lecteur est tomb\u{e9} sur ce fond".into()) }
                    else { lecteur.charge(&chemin, &choix.reglages) };
                let refus = lu.as_ref().err().map(ToString::to_string);
                println!("FRAME_FOND fond={} ms={} refus={}", chemin.display(), t.elapsed().as_millis(), refus.as_deref().unwrap_or("non"));
                match lu {
                    Ok(i) => { image = Some(i); (a_garder, premiere) = (true, None); }
                    // Au demarrage, un fond illisible laisse la place a celui du systeme.
                    Err(_) if image.is_none() => image = Some(lecteur.charge(Path::new(DEFAUT), &choix.reglages)?),
                    Err(_) => {}
                }
                match &image {
                    Some(Image::Film(f)) => {
                        sortie.montre(gpu, Some(&f.vue()), f.cadre);
                        sortie.prepare(gpu)?;
                    }
                    _ => sortie.montre(gpu, None, Cadre::ENTIER),
                }
                if let Some(numero) = numero { Reponse { numero, refus }.pose(); }
                (neuf, avant, charge) = (true, Instant::now(), Some(Instant::now()));
            }
            if charge.is_some_and(|c| c.elapsed() > Duration::from_secs(5)) {
                let _ = std::fs::remove_file(&essai);
                charge = None;
            }
            // Un essai ne change pas le demarrage : seulement le fond enregistre.
            if choix.voulu() == choix.joue && let Some(p) = premiere.take() { p.garde(); }
            pause = place("pause").exists();
            vu = Some(Instant::now());
        }
        let pas = Duration::from_secs_f64(1.0 / f64::from(choix.reglages.target_fps.clamp(1, 240)));
        // Quand la prochaine image est-elle due ?
        let mut attente = REGARDE;
        if du && !neuf && !pause && !matches!(image, Some(Image::Film(_))) { attente = attente.min((avant + pas).saturating_duration_since(Instant::now())); }
        // Le film a pu sonner pendant que son image attendait le bureau.
        if std::mem::take(&mut suite) { attente = Duration::ZERO; }
        for e in bureau.ecoute(attente, lecteur.sonnette.fd())? {
            match e {
                Evenement::Souris(x, y) => {
                    but = [x as f32 / l as f32, y as f32 / h as f32];
                    (du, demande) = (true, Instant::now());
                }
                Evenement::Fin => return Ok(()),
            }
        }
        let Some(im) = &mut image else { continue };
        if let Image::Film(f) = im {
            // Un fond que personne ne regarde ne decode rien.
            f.joue(!pause && (du || demande.elapsed() < Duration::from_secs(1)));
            // Une image d'avance : quand le bureau la demande, il ne reste qu'a la copier.
            if !neuf && f.avance(gpu) { sortie.prepare(gpu)?; neuf = true; }
        } else { neuf |= !pause && avant.elapsed() + Duration::from_micros(500) >= pas; }
        if !du || !(neuf || livre.elapsed() >= SIGNE_DE_VIE) { continue; }
        let Some(tampon) = bureau.libre() else { continue };
        (du, neuf, suite) = (false, false, true);
        let t = Instant::now();
        // Apres une pause, reprendre la ou l'on en etait, sans saut.
        let dt = (t - avant).as_secs_f32().min(0.05);
        main.suit(but, dt);
        // Garder la cadence demandee, sans rattraper un retard.
        avant = if t - avant < pas * 2 { avant + pas } else { t };
        match im {
            Image::Scene(s) => s.render_to_view(gpu, sortie.vue(), l, h, 20.0 + (t - debut).as_secs_f32(), Some((main.p[0], main.p[1]))),
            Image::Live2d(m) => {
                m.set_mouse_norm(main.p[0], main.p[1]);
                m.step(dt);
                m.render_to_view(gpu, sortie.vue(), l, h);
            }
            Image::Film(_) => {}
        }
        if !matches!(im, Image::Film(_)) { sortie.prepare(gpu)?; }
        sortie.livre(bureau.pixels(tampon))?;
        if std::mem::take(&mut a_garder) {
            premiere = Some(Premiere {
                octets: bureau.pixels(tampon)[..l as usize * h as usize * 4].to_vec(),
                origine: format!("{} {:?}", choix.joue.display(), choix.reglages.display_override_for_path(&choix.joue)),
            });
        }
        bureau.presente(tampon)?;
        livre = t;
        if gpu.is_device_lost() { return Err("carte graphique perdue".into()); }
        let us = t.elapsed().as_micros();
        (n, cumul, pire) = (n + 1, cumul + us, pire.max(us));
        if n == 1 || n.is_multiple_of(6000) {
            println!("FRAME_FOND images={n} moyenne_us={} pire_us={pire}", cumul / u128::from(n));
            pire = 0;
        }
    }
}

fn main() {
    if let Err(e) = joue() {
        println!("FRAME_FOND arret cause={e}");
        std::process::exit(1);
    }
}
