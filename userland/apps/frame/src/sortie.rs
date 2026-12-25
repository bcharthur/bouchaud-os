// SPDX-License-Identifier: GPL-3.0-only
//! De l'image de frame-rust a celle du bureau : cadre et couleurs d'un film,
//! effets (`vivant.wgsl`), canaux dans l'ordre XRGB, et une copie au quart,
//! floutee, pour le verre des widgets.

use crate::film::Vues;
use crate::vivant::{MH, ML, Regard};
use frame_render::GpuContext;
use std::collections::VecDeque;
use wgpu::*;

const PROGRAMME: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var lisse: sampler;
struct Cadre { echelle: vec2<f32>, debut: vec2<f32>, ton: vec4<f32>, gamma: vec4<f32>, yuv: mat3x4<f32>, chroma: vec4<f32> };
@group(0) @binding(2) var<uniform> cadre: Cadre;
@group(0) @binding(3) var plan_u: texture_2d<f32>;
@group(0) @binding(4) var plan_v: texture_2d<f32>;
struct S { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn sommet(@builtin(vertex_index) i: u32) -> S {
    let c = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return S(vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0), c);
}
// Un film : cadre, puis couleurs choisies (saturation, teinte, luminosite, contraste, gamma).
@fragment fn film(s: S) -> @location(0) vec4<f32> {
    let uv = s.uv * cadre.echelle + cadre.debut;
    return couleurs(uv, textureSampleLevel(image, lisse, uv, 0.0).rgb);
}
// Le meme, depuis les plans du decodeur : la carte convertit et lisse la chrominance.
@fragment fn film_yuv(s: S) -> @location(0) vec4<f32> {
    let uv = s.uv * cadre.echelle + cadre.debut;
    let c = uv + cadre.chroma.xy;
    let o = vec4<f32>(textureSampleLevel(image, lisse, uv, 0.0).r, textureSampleLevel(plan_u, lisse, c, 0.0).r, textureSampleLevel(plan_v, lisse, c, 0.0).r, 1.0);
    return couleurs(uv, clamp(o * cadre.yuv, vec3<f32>(0.0), vec3<f32>(1.0)));
}
fn couleurs(uv: vec2<f32>, lue: vec3<f32>) -> vec4<f32> {
    var c = lue;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) { c = vec3<f32>(0.0); }
    let y = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let k = vec3<f32>(0.57735); let d = c - y; let a = cadre.ton.y;
    c = y + (d * cos(a) + cross(k, d) * sin(a) + k * dot(k, d) * (1.0 - cos(a))) * cadre.ton.x;
    c = (c * cadre.ton.z - 0.5) * cadre.ton.w + 0.5;
    c = pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / cadre.gamma.x));
    return vec4<f32>(c, 1.0);
}
fn flou(uv: vec2<f32>, pas: vec2<f32>) -> vec4<f32> {
    var c = vec3<f32>(0.0); var n = 0.0;
    for (var i = -9; i <= 9; i++) {
        let g = exp(-f32(i * i) / 40.0);
        c += textureSampleLevel(image, lisse, uv + pas * f32(i), 0.0).rgb * g; n += g;
    }
    return vec4<f32>(c / n, 0.0);
}
@fragment fn flou_x(s: S) -> @location(0) vec4<f32> { return flou(s.uv, vec2<f32>(4.0 / f32(textureDimensions(image).x), 0.0)); }
@fragment fn flou_y(s: S) -> @location(0) vec4<f32> { return flou(s.uv, vec2<f32>(0.0, 1.0 / f32(textureDimensions(image).y))); }
";

/// Ou l'image d'un film tombe sur l'ecran, et ses couleurs.
#[derive(Clone, Copy)]
pub struct Cadre { pub echelle: [f32; 2], pub debut: [f32; 2], pub ton: [f32; 4], pub gamma: [f32; 4],
    /// YUV vers RVB, trois lignes, puis l'ecart de la chrominance.
    pub yuv: [f32; 16] }

impl Cadre {
    pub const ENTIER: Self = Self { echelle: [1.0; 2], debut: [0.0; 2], ton: [1.0, 0.0, 1.0, 1.0], gamma: [1.0, 0.0, 0.0, 0.0], yuv: [0.0; 16] };
}

/// Ce que les effets lisent a chaque image.
#[derive(Clone, Copy, Default)]
pub struct Vie { pub temps: f32, pub force: f32, pub film: bool, pub souris: [f32; 2] }

struct Passe { pipeline: RenderPipeline, groupe: BindGroup, vers: TextureView }

pub struct Sortie {
    vue: TextureView,
    propre: TextureView,
    /// Le film ; puis sources, halo (deux), rayons ; puis l'image vivante et le flou (deux).
    passes: [Passe; 8],
    /// Le film en RVB, ou en plans YUV.
    films: [RenderPipeline; 2],
    forme: BindGroupLayout,
    formev: BindGroupLayout,
    lisse: Sampler,
    cadre: Buffer,
    vie: Buffer,
    film: bool,
    force: f32,
    regard: Option<Regard>,
    masques: [Texture; 2],
    halos: [TextureView; 3],
    vide: TextureView,
    net: Texture,
    flou: Texture,
    /// La carte dessine pendant que le processeur decode : deux images d'avance,
    /// et celle que le bureau peut redemander.
    tampons: [Buffer; 3],
    libres: Vec<usize>,
    prets: VecDeque<(usize, Option<SubmissionIndex>)>,
    donne: Option<usize>,
    /// Microsecondes passees a attendre la carte, puis a copier.
    pub durees: [u128; 2],
    l: u32,
    h: u32,
}

const F: TextureFormat = TextureFormat::Rgba8Unorm;
const D: TextureFormat = TextureFormat::Rgba16Float;

impl Sortie {
    pub fn neuve(gpu: &GpuContext, l: u32, h: u32) -> Self {
        let d = gpu.device();
        let (ql, qh) = (l / 4, h / 4);
        let texture = |l, h, format, u| d.create_texture(&TextureDescriptor {
            label: None, size: Extent3d { width: l, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
            dimension: TextureDimension::D2, format, usage: u, view_formats: &[], texture_binding_view_dimension: None,
        });
        let (r, b) = (TextureUsages::RENDER_ATTACHMENT, TextureUsages::TEXTURE_BINDING);
        let vue = |t: &Texture| t.create_view(&TextureViewDescriptor::default());
        let (image, propre) = (vue(&texture(l, h, F, r | b)), vue(&texture(l, h, F, r | b)));
        let net = texture(l, h, F, r | b | TextureUsages::COPY_SRC);
        let demi = vue(&texture(ql, qh, F, r | b));
        let flou = texture(ql, qh, F, r | TextureUsages::COPY_SRC);
        let halos = [(); 3].map(|()| vue(&texture(ql, qh, D, r | b)));
        let demi_halo = vue(&texture(ql, qh, D, r | b));
        let masques = [(); 2].map(|()| texture(ML as u32, MH as u32, F, b | TextureUsages::COPY_DST));
        let vide = vue(&texture(ql, qh, F, b));
        let module = |s: &str| d.create_shader_module(ShaderModuleDescriptor { label: None, source: ShaderSource::Wgsl(s.into()) });
        let (simple, effets) = (module(PROGRAMME), module(include_str!("vivant.wgsl")));
        let lisse = d.create_sampler(&SamplerDescriptor { mag_filter: FilterMode::Linear, min_filter: FilterMode::Linear, ..Default::default() });
        let vis = ShaderStages::FRAGMENT;
        let lue = |binding| BindGroupLayoutEntry { binding, visibility: vis, count: None, ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true }, view_dimension: TextureViewDimension::D2, multisampled: false } };
        let mut entrees = vec![lue(0),
            BindGroupLayoutEntry { binding: 1, visibility: vis, count: None, ty: BindingType::Sampler(SamplerBindingType::Filtering) },
            BindGroupLayoutEntry { binding: 2, visibility: vis, count: None, ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None } }];
        entrees.extend((3..5).map(lue));
        let forme = d.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries: &entrees });
        entrees.extend((5..7).map(lue));
        let formev = d.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries: &entrees });
        let tampon = |size, usage| d.create_buffer(&BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
        let cadre = tampon(112, BufferUsages::UNIFORM | BufferUsages::COPY_DST);
        let vie = tampon(64, BufferUsages::UNIFORM | BufferUsages::COPY_DST);
        let programme = |entree: &str, effet: bool, format: TextureFormat| {
            let (module, forme) = if effet { (&effets, &formev) } else { (&simple, &forme) };
            let plan = d.create_pipeline_layout(&PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(forme)], immediate_size: 0 });
            d.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(entree), layout: Some(&plan), depth_stencil: None, multisample: Default::default(), multiview_mask: None, cache: None,
                vertex: VertexState { module, entry_point: Some("sommet"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                fragment: Some(FragmentState { module, entry_point: Some(entree), compilation_options: Default::default(), targets: &[Some(format.into())] }),
            })
        };
        let sobre = |entree: &str, de: &TextureView, vers: &TextureView| Passe {
            pipeline: programme(entree, false, F), groupe: Self::groupe(d, &forme, &lisse, &cadre, [de, &vide, &vide]), vers: vers.clone() };
        let m = [vue(&masques[0]), vue(&masques[1])];
        let effet = |entree: &str, format, de: &TextureView, vers: &TextureView, halo: [&TextureView; 2]| Passe {
            pipeline: programme(entree, true, format), groupe: Self::groupev(d, &formev, &lisse, &vie, [de, &m[0], &m[1], halo[0], halo[1]]), vers: vers.clone() };
        let rien = [&vide, &vide];
        let films = [programme("film", false, F), programme("film_yuv", false, F)];
        let passes = [
            sobre("film", &image, &propre),
            effet("sources", D, &propre, &halos[0], rien),
            effet("halo_x", D, &halos[0], &demi_halo, rien),
            effet("halo_y", D, &demi_halo, &halos[1], rien),
            effet("rayons", D, &halos[0], &halos[2], rien),
            effet("vivant", F, &propre, &vue(&net), [&halos[1], &halos[2]]),
            sobre("flou_x", &vue(&net), &demi),
            sobre("flou_y", &demi, &vue(&flou)),
        ];
        let tampons = [(); 3].map(|()| tampon(Self::pas(l) as u64 * h as u64 + Self::pas(ql) as u64 * qh as u64, BufferUsages::COPY_DST | BufferUsages::MAP_READ));
        Self { vue: image, propre, passes, films, forme, formev, lisse, cadre, vie, film: false, force: 0.0, regard: None, masques, halos, vide, net, flou, tampons, libres: vec![0, 1, 2], prets: VecDeque::new(), donne: None, durees: [0; 2], l, h }
    }

    fn groupe(d: &Device, forme: &BindGroupLayout, lisse: &Sampler, cadre: &Buffer, [de, u, v]: [&TextureView; 3]) -> BindGroup {
        d.create_bind_group(&BindGroupDescriptor { label: None, layout: forme, entries: &[
            BindGroupEntry { binding: 0, resource: BindingResource::TextureView(de) },
            BindGroupEntry { binding: 3, resource: BindingResource::TextureView(u) },
            BindGroupEntry { binding: 4, resource: BindingResource::TextureView(v) },
            BindGroupEntry { binding: 1, resource: BindingResource::Sampler(lisse) },
            BindGroupEntry { binding: 2, resource: cadre.as_entire_binding() } ] })
    }

    fn groupev(d: &Device, forme: &BindGroupLayout, lisse: &Sampler, vie: &Buffer, [de, lieux, relief, halo, rayon]: [&TextureView; 5]) -> BindGroup {
        let t = |binding, v| BindGroupEntry { binding, resource: BindingResource::TextureView(v) };
        d.create_bind_group(&BindGroupDescriptor { label: None, layout: forme, entries: &[t(0, de),
            BindGroupEntry { binding: 1, resource: BindingResource::Sampler(lisse) },
            BindGroupEntry { binding: 2, resource: vie.as_entire_binding() }, t(3, lieux), t(4, relief), t(5, halo), t(6, rayon)] })
    }

    /// Montre ce film, ou l'image dessinee dans `vue`. Les effets attendent d'avoir compris l'image.
    pub fn montre(&mut self, gpu: &GpuContext, film: Option<Vues>, c: Cadre) {
        let o: Vec<u8> = c.echelle.iter().chain(&c.debut).chain(&c.ton).chain(&c.gamma).chain(&c.yuv).flat_map(|v| v.to_le_bytes()).collect();
        gpu.queue().write_buffer(&self.cadre, 0, &o);
        self.film = film.is_some();
        let (vues, yuv) = match &film {
            Some(Vues::Yuv([y, u, v])) => ([y, u, v], 1),
            Some(Vues::Rvb(v)) => ([v, &self.vide, &self.vide], 0),
            None => ([&self.vue, &self.vide, &self.vide], 0),
        };
        self.passes[0].groupe = Self::groupe(gpu.device(), &self.forme, &self.lisse, &self.cadre, vues);
        self.passes[0].pipeline = self.films[yuv].clone();
        let m = [0, 1].map(|i| self.masques[i].create_view(&Default::default()));
        let de = if self.film { &self.propre } else { &self.vue };
        let g = |halo: [&TextureView; 2]| Self::groupev(gpu.device(), &self.formev, &self.lisse, &self.vie, [de, &m[0], &m[1], halo[0], halo[1]]);
        self.passes[1].groupe = g([&self.vide, &self.vide]);
        self.passes[5].groupe = g([&self.halos[1], &self.halos[2]]);
        self.regard = None;
        // Ce qui attendait etait de l'ancien fond.
        while let Some((i, _)) = self.prets.pop_front() { self.tampons[i].unmap(); self.libres.push(i); }
        self.vit(gpu, Vie::default());
    }

    /// Ce que l'image montre : les effets savent ou agir.
    pub fn comprise(&mut self, gpu: &GpuContext, r: Regard) {
        for (t, o) in self.masques.iter().zip([&r.lieux, &r.relief]) {
            gpu.queue().write_texture(t.as_image_copy(), o, TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ML as u32 * 4), rows_per_image: None }, t.size());
        }
        self.regard = Some(r);
    }

    /// L'instant des effets, pour la prochaine image.
    pub fn vit(&mut self, gpu: &GpuContext, v: Vie) {
        self.force = if self.regard.is_some() { v.force } else { 0.0 };
        let (horizon, soleil, eclat, c) = self.regard.as_ref().map_or((0.5, [0.5; 2], 0.0, [0.0; 3]), |r| (r.horizon, r.soleil, r.eclat, r.ciel));
        let o = [v.temps, self.force, f32::from(u8::from(v.film)), horizon, v.souris[0], v.souris[1], soleil[0], soleil[1],
            eclat, self.l as f32 / self.h as f32, 0.0, 0.0, c[0], c[1], c[2], 0.0];
        gpu.queue().write_buffer(&self.vie, 0, &o.map(f32::to_le_bytes).concat());
    }

    fn pas(l: u32) -> u32 { (l * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT) }

    pub fn vue(&self) -> &TextureView { &self.vue }

    /// Images dessinees, ou en train de l'etre, que le bureau n'a pas encore.
    pub fn avance(&self) -> usize { self.prets.len() }

    /// Confie l'image a la carte, sans l'attendre ; `livre` la copiera.
    pub fn prepare(&mut self, gpu: &GpuContext) -> Result<(), Box<dyn std::error::Error>> {
        let i = self.libres.pop().ok_or("trop d'images d'avance")?;
        let mut e = gpu.device().create_command_encoder(&Default::default());
        for (i, p) in self.passes.iter().enumerate() {
            if i == 0 && !self.film || (1..5).contains(&i) && self.force <= 0.0 { continue; }
            let mut r = e.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment { view: &p.vers, depth_slice: None, resolve_target: None,
                    ops: Operations { load: LoadOp::Clear(Color::BLACK), store: StoreOp::Store } })],
                ..Default::default()
            });
            r.set_pipeline(&p.pipeline);
            r.set_bind_group(0, &p.groupe, &[]);
            r.draw(0..3, 0..1);
        }
        let (pn, pf) = (Self::pas(self.l), Self::pas(self.l / 4));
        let coupe = pn as u64 * self.h as u64;
        for (t, offset, pas) in [(&self.net, 0, pn), (&self.flou, coupe, pf)] {
            e.copy_texture_to_buffer(t.as_image_copy(), TexelCopyBufferInfo { buffer: &self.tampons[i],
                layout: TexelCopyBufferLayout { offset, bytes_per_row: Some(pas), rows_per_image: None } }, t.size());
        }
        let envoi = gpu.queue().submit([e.finish()]);
        self.tampons[i].slice(..).map_async(MapMode::Read, |_| {});
        self.prets.push_back((i, envoi));
        Ok(())
    }

    /// Donne au bureau l'image suivante, ou la derniere s'il n'y en a pas d'autre.
    pub fn livre(&mut self, gpu: &GpuContext, vers: &mut [u8]) -> Result<(), Box<dyn std::error::Error>> {
        let debut = std::time::Instant::now();
        if let Some((i, envoi)) = self.prets.pop_front() {
            gpu.device().poll(PollType::Wait { submission_index: envoi, timeout: None })?;
            if let Some(avant) = self.donne.replace(i) { self.tampons[avant].unmap(); self.libres.push(avant); }
        }
        let attendu = debut.elapsed().as_micros();
        let tampon = &self.tampons[self.donne.ok_or("aucune image")?];
        let (pn, pf) = (Self::pas(self.l), Self::pas(self.l / 4));
        let coupe = pn as u64 * self.h as u64;
        {
            let lu = tampon.slice(..).get_mapped_range()?;
            let (ligne, quart) = (self.l as usize * 4, self.l as usize / 4 * 4);
            let (net, flou) = lu.split_at(coupe as usize);
            let (ecran, dessous) = vers.split_at_mut(ligne * self.h as usize);
            if pn as usize == ligne { ecran.copy_from_slice(net) } else {
                for (v, d) in ecran.chunks_exact_mut(ligne).zip(net.chunks_exact(pn as usize)) { v.copy_from_slice(&d[..ligne]); }
            }
            for (v, d) in dessous.chunks_exact_mut(quart).zip(flou.chunks(pf as usize)) { v.copy_from_slice(&d[..quart]); }
        }
        self.durees = [self.durees[0] + attendu, self.durees[1] + debut.elapsed().as_micros() - attendu];
        Ok(())
    }
}
