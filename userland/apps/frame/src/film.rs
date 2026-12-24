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

pub struct Film { video: SoftwareVideo, texture: Texture, pub cadre: Cadre, pub fixe: bool, joue: bool }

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
        let texture = gpu.device().create_texture(&TextureDescriptor {
            label: None, size: Extent3d { width: video.width(), height: video.height(), depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
            dimension: TextureDimension::D2, format: TextureFormat::Rgba8Unorm, usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[], texture_binding_view_dimension: None,
        });
        let fixe = chemin.extension().is_some_and(|e| ["png", "jpg", "jpeg", "webp", "bmp"].iter().any(|x| e.eq_ignore_ascii_case(x)));
        video.set_speed(a.playback_speed.into());
        let cadre = Cadre { echelle, debut, ton: [a.saturation, a.hue.to_radians(), a.brightness, a.contrast], gamma: [a.gamma, 0.0, 0.0, 0.0] };
        let mut f = Self { video, texture, cadre, fixe, joue: false };
        f.releve(gpu);
        Ok(f)
    }

    pub fn vue(&self) -> TextureView { self.texture.create_view(&Default::default()) }

    pub fn joue(&mut self, oui: bool) {
        if self.joue != oui { self.joue = oui; self.video.set_paused(!oui); }
    }

    /// Une image neuve est-elle arrivee ?
    pub fn avance(&mut self, gpu: &GpuContext) -> bool { self.video.update() && self.releve(gpu) }

    fn releve(&mut self, gpu: &GpuContext) -> bool {
        let pas = self.video.stride() as u32;
        let Some(o) = self.video.render() else { return false };
        gpu.queue().write_texture(self.texture.as_image_copy(), o,
            TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pas), rows_per_image: None }, self.texture.size());
        true
    }
}
