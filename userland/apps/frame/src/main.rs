// SPDX-License-Identifier: GPL-3.0-only
//! Le fond du bureau de Bouchaud OS, joue par frame-rust.
//!
//! ENTREE : `BO_SURFACE_FD` et `BO_GUI_FD`, donnes par le bureau ; un message
//! `Pointer` par image voulue. SORTIE : une image par message, et sa version
//! floutee (le verre des widgets) dans les lignes sous l'ecran.
//! Sans message, rien n'est dessine : un fond cache ne coute rien.

mod bureau;
mod sortie;

use bureau::{Bureau, Evenement};
use frame_render::{
    Dx12PresentationMode, GpuContext, GpuContextConfig, GpuPowerProfile, GraphicsBackendPreference,
    SceneAssetSource, SceneRenderer,
};
use std::path::{Path, PathBuf};
use std::time::Instant;

type Echec = Box<dyn std::error::Error>;

/// Les scenes de la personne d'abord, sinon celle du systeme.
fn choisit(graine: u64) -> PathBuf {
    if let Some(s) = std::env::args_os().nth(1) {
        return s.into();
    }
    let mut siennes: Vec<_> = std::fs::read_dir("/home/atelier/Fonds").into_iter().flatten().flatten()
        .map(|e| e.path()).filter(|p| p.join("project.json").is_file()).collect();
    siennes.sort();
    if siennes.is_empty() { return "/usr/lib/frame/scene".into(); }
    siennes.swap_remove(graine as usize % siennes.len())
}

fn graine() -> u64 {
    std::env::var("BO_FOND_GRAINE").ok().and_then(|g| g.parse().ok()).unwrap_or_else(|| {
        let mut o = [0u8; 4];
        let _ = std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").unwrap(), &mut o);
        u32::from_le_bytes(o) as u64
    })
}

fn charge(gpu: &GpuContext, chemin: &Path, graine: u64) -> Result<SceneRenderer, Echec> {
    let proprietes = [("graine".to_string(), serde_json::json!((graine.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f64 / (1u64 << 24) as f64))].into();
    let sources = SceneAssetSource::open(chemin, None)?.with_user_property_overrides(proprietes);
    Ok(SceneRenderer::load_offscreen(gpu, &sources)?)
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

fn joue() -> Result<(), Echec> {
    let mut bureau = Bureau::ouvre()?;
    let (l, h) = (bureau.largeur, bureau.ecran);
    let config = GpuContextConfig {
        backend: GraphicsBackendPreference::Vulkan, // OpenGL : voir construit.sh
        dx12_presentation: Dx12PresentationMode::HwndSwapchain,
        power_profile: GpuPowerProfile::LowPower,
        allow_software_fallback: std::env::var_os("BO_FOND_LOGICIEL").is_some(),
    };
    let gpu = GpuContext::new(GpuContext::create_instance(config), None, config)?;
    let g = graine();
    let chemin = choisit(g);
    let scene = charge(&gpu, &chemin, g).or_else(|e| {
        println!("FRAME_FOND refus scene={} cause={e}", chemin.display());
        charge(&gpu, Path::new("/usr/lib/frame/scene"), g)
    })?;
    println!("FRAME_FOND gpu={:?} scene={} graine={g} {l}x{h}", gpu.summary().name, chemin.display());
    let mut sortie = sortie::Sortie::neuve(&gpu, l, h);
    let debut = Instant::now();
    let mut avant = debut;
    let mut main = Main { p: [0.5; 2], v: [0.0; 2] };
    let (mut but, mut du) = ([0.5f32; 2], true);
    let (mut n, mut cumul, mut pire) = (0u32, 0u128, 0u128);
    bureau.salue()?;
    loop {
        for e in bureau.ecoute()? {
            match e {
                Evenement::Souris(x, y) => {
                    but = [x as f32 / l as f32, y as f32 / h as f32];
                    du = true;
                }
                Evenement::Fin => return Ok(()),
            }
        }
        if !du { continue; }
        let Some(tampon) = bureau.libre() else { continue };
        du = false;
        let t = Instant::now();
        // Apres une pause, reprendre la ou l'on en etait, sans saut.
        main.suit(but, (t - avant).as_secs_f32().min(0.05));
        avant = t;
        scene.render_to_view(&gpu, sortie.vue(), l, h, 20.0 + (t - debut).as_secs_f32(), Some((main.p[0], main.p[1])));
        sortie.livre(&gpu, bureau.pixels(tampon))?;
        bureau.presente(tampon)?;
        if gpu.is_device_lost() { return Err("carte graphique perdue".into()); }
        let us = t.elapsed().as_micros();
        (n, cumul, pire) = (n + 1, cumul + us, pire.max(us));
        if n == 1 || n % 6000 == 0 {
            println!("FRAME_FOND images={n} moyenne_us={} pire_us={pire}", cumul / n as u128);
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
