// SPDX-License-Identifier: GPL-3.0-only
//! Video, GIF ou image fixe, decodes par libmpv et montres par la carte.

use crate::sortie::Cadre;
use frame_render::GpuContext;
use frame_scene::WallpaperDisplayOverride;
use frame_video::{MpvLibrary, SoftwareVideo};
use std::path::Path;
use std::sync::Arc;
use wgpu::*;

type Echec = Box<dyn std::error::Error>;

/// Reveille le lecteur quand une image est prete.
pub struct Sonnette(i32);
impl Sonnette {
    pub fn neuve() -> std::io::Result<Self> {
        // SAFETY : aucun pointeur.
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if fd < 0 { Err(std::io::Error::last_os_error()) } else { Ok(Self(fd)) }
    }
    pub fn fd(&self) -> i32 { self.0 }
}

/// Ce que la carte lit : l'image RVB, ou ses trois plans YUV qu'elle convertit elle-meme.
pub enum Vues { Rvb(TextureView), Yuv([TextureView; 3]) }

pub struct Film { video: SoftwareVideo, textures: Vec<Texture>, pub cadre: Cadre, pub fixe: bool, joue: bool,
    /// Microsecondes passees a envoyer les images a la carte.
    pub envoi: u128 }

pub fn ouvre(chemin: &Path, sonne: impl Fn() + Send + Sync + 'static) -> Result<SoftwareVideo, Echec> {
    let mpv: Arc<MpvLibrary> = MpvLibrary::load(Some(Path::new("/usr/lib/frame/libmpv.so.2")))?;
    Ok(SoftwareVideo::open_file(&mpv, chemin, sonne)?)
}

impl Film {
    pub fn charge(gpu: &GpuContext, chemin: &Path, sonnette: &Sonnette, a: &WallpaperDisplayOverride, (l, h): (u32, u32)) -> Result<Self, Echec> {
        let fd = sonnette.0;
        let mut video = ouvre(chemin, move || {
            // SAFETY : huit octets vers l'eventfd, qui vit autant que le programme.
            unsafe { libc::write(fd, (&1u64 as *const u64).cast(), 8) };
        })?;
        let (vl, vh) = (video.width() as f32, video.height() as f32);
        let (el, eh) = (l as f32, h as f32);
        // Taille de l'image entiere a l'ecran.
        let e = match a.alignment.as_str() { "contain" => (el / vl).min(eh / vh), "center" => 1.0, _ => (el / vl).max(eh / vh) };
        let (al, ah) = if a.alignment == "stretch" { (el, eh) } else { (vl * e, vh * e) };
        // Reduire se fait mieux au decodage ; agrandir, sur la carte.
        if al < vl || ah < vh { video.reduce(al.round() as u32, ah.round() as u32); }
        let (sx, sy) = (el / al, eh / ah);
        let place = |s: f32, p: f32| if s < 1.0 { (1.0 - s) * p } else { (1.0 - s) * 0.5 };
        let (mut echelle, mut debut) = ([sx, sy], [place(sx, a.position_x), place(sy, a.position_y)]);
        for (i, retourne) in [a.flip_x, a.flip_y].into_iter().enumerate() {
            if retourne { debut[i] += echelle[i]; echelle[i] = -echelle[i]; }
        }
        let texture = |(width, height), format| gpu.device().create_texture(&TextureDescriptor {
            label: None, size: Extent3d { width, height, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
            dimension: TextureDimension::D2, format, usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[], texture_binding_view_dimension: None,
        });
        let plans = video.planes().map(|p| (p.planes.map(|p| (p.width, p.height)), p.matrix, p.add, p.chroma));
        let (textures, yuv) = match plans {
            Some((tailles, m, a, chroma)) => {
                let [(l, h), (cl, ch), _] = tailles;
                // Un plan reduit n'est pas centre sur les points qu'il couvre.
                let ecart = |c: f32, petit: u32, grand: u32| if petit < grand { -c / grand as f32 } else { 0.0 };
                (tailles.map(|t| texture(t, TextureFormat::R8Unorm)).to_vec(),
                    [m[0], m[1], m[2], a[0], m[3], m[4], m[5], a[1], m[6], m[7], m[8], a[2], ecart(chroma[0], cl, l), ecart(chroma[1], ch, h), 0.0, 0.0])
            }
            None => (vec![texture((video.width(), video.height()), TextureFormat::Rgba8Unorm)], [0.0; 16]),
        };
        println!("FRAME_FOND film={}x{} conversion={}", video.width(), video.height(), if textures.len() == 3 { "carte" } else { "processeur" });
        let fixe = chemin.extension().is_some_and(|e| ["png", "jpg", "jpeg", "webp", "bmp"].iter().any(|x| e.eq_ignore_ascii_case(x)));
        video.set_speed(a.playback_speed.into());
        let cadre = Cadre { echelle, debut, ton: [a.saturation, a.hue.to_radians(), a.brightness, a.contrast], gamma: [a.gamma, 0.0, 0.0, 0.0], yuv };
        let mut f = Self { video, textures, cadre, fixe, joue: false, envoi: 0 };
        f.releve(gpu);
        Ok(f)
    }

    pub fn vues(&self) -> Vues {
        let v = |t: &Texture| t.create_view(&Default::default());
        match &self.textures[..] { [y, u, w] => Vues::Yuv([v(y), v(u), v(w)]), t => Vues::Rvb(v(&t[0])) }
    }

    pub fn joue(&mut self, oui: bool) {
        if self.joue != oui { self.joue = oui; self.video.set_paused(!oui); }
    }

    /// Une image neuve est-elle arrivee ?
    pub fn avance(&mut self, gpu: &GpuContext) -> bool { 
        if !self.video.update() { return false; }
        let t = std::time::Instant::now();
        let faite = self.releve(gpu);
        self.envoi += t.elapsed().as_micros();
        faite
    }

    fn releve(&mut self, gpu: &GpuContext) -> bool {
        let pose = |t: &Texture, o: &[u8], pas: u32| gpu.queue().write_texture(t.as_image_copy(), o,
            TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pas), rows_per_image: None }, t.size());
        if self.textures.len() == 3 {
            let Some(p) = self.video.planes() else { return false };
            if p.planes.iter().zip(&self.textures).any(|(p, t)| (p.width, p.height) != (t.width(), t.height())) { return false; }
            for (p, t) in p.planes.iter().zip(&self.textures) { pose(t, p.bytes, p.stride as u32); }
            return true;
        }
        let pas = self.video.stride() as u32;
        let Some(o) = self.video.render() else { return false };
        pose(&self.textures[0], o, pas);
        true
    }
}
