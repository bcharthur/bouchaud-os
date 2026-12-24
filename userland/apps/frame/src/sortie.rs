// SPDX-License-Identifier: GPL-3.0-only
//! De l'image de frame-rust a celle du bureau : canaux dans l'ordre XRGB, et
//! une copie au quart, floutee, pour le verre des widgets.

use frame_render::GpuContext;
use wgpu::*;

const PROGRAMME: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var lisse: sampler;
struct Cadre { echelle: vec2<f32>, debut: vec2<f32>, ton: vec4<f32>, gamma: vec4<f32> };
@group(0) @binding(2) var<uniform> cadre: Cadre;
struct S { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn sommet(@builtin(vertex_index) i: u32) -> S {
    let c = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return S(vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0), c);
}
@fragment fn net(s: S) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(image, vec2<i32>(s.p.xy), 0).bgr, 0.0);
}
// Un film : cadre, puis couleurs choisies (saturation, teinte, luminosite, contraste, gamma).
@fragment fn film(s: S) -> @location(0) vec4<f32> {
    let uv = s.uv * cadre.echelle + cadre.debut;
    var c = textureSampleLevel(image, lisse, uv, 0.0).rgb;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) { c = vec3<f32>(0.0); }
    let y = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let k = vec3<f32>(0.57735); let d = c - y; let a = cadre.ton.y;
    c = y + (d * cos(a) + cross(k, d) * sin(a) + k * dot(k, d) * (1.0 - cos(a))) * cadre.ton.x;
    c = (c * cadre.ton.z - 0.5) * cadre.ton.w + 0.5;
    c = pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / cadre.gamma.x));
    return vec4<f32>(c.bgr, 0.0);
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
pub struct Cadre { pub echelle: [f32; 2], pub debut: [f32; 2], pub ton: [f32; 4], pub gamma: [f32; 4] }

impl Cadre {
    pub const ENTIER: Self = Self { echelle: [1.0; 2], debut: [0.0; 2], ton: [1.0, 0.0, 1.0, 1.0], gamma: [1.0, 0.0, 0.0, 0.0] };
}

struct Passe { pipeline: RenderPipeline, groupe: BindGroup, vers: TextureView }

pub struct Sortie {
    vue: TextureView,
    /// Scene, puis film, puis les deux passes du flou.
    passes: [Passe; 4],
    forme: BindGroupLayout,
    lisse: Sampler,
    cadre: Buffer,
    film: bool,
    net: Texture,
    flou: Texture,
    tampon: Buffer,
    lisible: bool,
    l: u32,
    h: u32,
}

const F: TextureFormat = TextureFormat::Rgba8Unorm;

impl Sortie {
    pub fn neuve(gpu: &GpuContext, l: u32, h: u32) -> Self {
        let d = gpu.device();
        let (ql, qh) = (l / 4, h / 4);
        let texture = |l, h, u| d.create_texture(&TextureDescriptor {
            label: None, size: Extent3d { width: l, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
            dimension: TextureDimension::D2, format: F, usage: TextureUsages::RENDER_ATTACHMENT | u, view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let vue = |t: &Texture| t.create_view(&TextureViewDescriptor::default());
        let image = vue(&texture(l, h, TextureUsages::TEXTURE_BINDING));
        let net = texture(l, h, TextureUsages::COPY_SRC | TextureUsages::TEXTURE_BINDING);
        let demi = vue(&texture(ql, qh, TextureUsages::TEXTURE_BINDING));
        let flou = texture(ql, qh, TextureUsages::COPY_SRC);
        let module = d.create_shader_module(ShaderModuleDescriptor { label: None, source: ShaderSource::Wgsl(PROGRAMME.into()) });
        let lisse = d.create_sampler(&SamplerDescriptor { mag_filter: FilterMode::Linear, min_filter: FilterMode::Linear, ..Default::default() });
        let vis = ShaderStages::FRAGMENT;
        let forme = d.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries: &[
            BindGroupLayoutEntry { binding: 0, visibility: vis, count: None, ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true }, view_dimension: TextureViewDimension::D2, multisampled: false } },
            BindGroupLayoutEntry { binding: 1, visibility: vis, count: None, ty: BindingType::Sampler(SamplerBindingType::Filtering) },
            BindGroupLayoutEntry { binding: 2, visibility: vis, count: None, ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None } },
        ] });
        let plan = d.create_pipeline_layout(&PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&forme)], immediate_size: 0 });
        let cadre = d.create_buffer(&BufferDescriptor { label: None, size: 48, usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST, mapped_at_creation: false });
        let passe = |entree: &str, de: &TextureView, vers: TextureView| Passe {
            pipeline: d.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(entree), layout: Some(&plan), depth_stencil: None, multisample: Default::default(), multiview_mask: None, cache: None,
                vertex: VertexState { module: &module, entry_point: Some("sommet"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                fragment: Some(FragmentState { module: &module, entry_point: Some(entree), compilation_options: Default::default(), targets: &[Some(F.into())] }),
            }),
            groupe: Self::groupe(d, &forme, &lisse, &cadre, de),
            vers,
        };
        let vue_net = vue(&net);
        let passes = [passe("net", &image, vue_net.clone()), passe("film", &image, vue_net.clone()), passe("flou_x", &vue_net, demi.clone()), passe("flou_y", &demi, vue(&flou))];
        let tampon = d.create_buffer(&BufferDescriptor { label: None, mapped_at_creation: false,
            size: Self::pas(l) as u64 * h as u64 + Self::pas(ql) as u64 * qh as u64, usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ });
        Self { vue: image, passes, forme, lisse, cadre, film: false, net, flou, tampon, lisible: false, l, h }
    }

    fn groupe(d: &Device, forme: &BindGroupLayout, lisse: &Sampler, cadre: &Buffer, de: &TextureView) -> BindGroup {
        d.create_bind_group(&BindGroupDescriptor { label: None, layout: forme, entries: &[
            BindGroupEntry { binding: 0, resource: BindingResource::TextureView(de) },
            BindGroupEntry { binding: 1, resource: BindingResource::Sampler(lisse) },
            BindGroupEntry { binding: 2, resource: cadre.as_entire_binding() } ] })
    }

    /// Montre ce film, ou l'image dessinee dans `vue`.
    pub fn montre(&mut self, gpu: &GpuContext, film: Option<&TextureView>, c: Cadre) {
        let o: Vec<u8> = c.echelle.iter().chain(&c.debut).chain(&c.ton).chain(&c.gamma).flat_map(|v| v.to_le_bytes()).collect();
        gpu.queue().write_buffer(&self.cadre, 0, &o);
        self.film = film.is_some();
        self.passes[1].groupe = Self::groupe(gpu.device(), &self.forme, &self.lisse, &self.cadre, film.unwrap_or(&self.vue));
    }

    fn pas(l: u32) -> u32 { (l * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT) }

    pub fn vue(&self) -> &TextureView { &self.vue }

    /// Dessine l'image et la rend lisible ; `livre` n'a plus qu'a la copier.
    pub fn prepare(&mut self, gpu: &GpuContext) -> Result<(), Box<dyn std::error::Error>> {
        if std::mem::take(&mut self.lisible) { self.tampon.unmap(); }
        let mut e = gpu.device().create_command_encoder(&Default::default());
        for (i, p) in self.passes.iter().enumerate() {
            if i == usize::from(!self.film) { continue; }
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
            e.copy_texture_to_buffer(t.as_image_copy(), TexelCopyBufferInfo { buffer: &self.tampon,
                layout: TexelCopyBufferLayout { offset, bytes_per_row: Some(pas), rows_per_image: None } }, t.size());
        }
        gpu.queue().submit([e.finish()]);
        self.tampon.slice(..).map_async(MapMode::Read, |_| {});
        gpu.device().poll(PollType::wait_indefinitely())?;
        self.lisible = true;
        Ok(())
    }

    /// Donne au bureau l'image preparee, autant de fois qu'il faut.
    pub fn livre(&mut self, vers: &mut [u8]) -> Result<(), Box<dyn std::error::Error>> {
        let (pn, pf) = (Self::pas(self.l), Self::pas(self.l / 4));
        let coupe = pn as u64 * self.h as u64;
        {
            let lu = self.tampon.slice(..).get_mapped_range()?;
            let (ligne, quart) = (self.l as usize * 4, self.l as usize / 4 * 4);
            let (net, flou) = lu.split_at(coupe as usize);
            let (ecran, dessous) = vers.split_at_mut(ligne * self.h as usize);
            if pn as usize == ligne { ecran.copy_from_slice(net) } else {
                for (v, d) in ecran.chunks_exact_mut(ligne).zip(net.chunks_exact(pn as usize)) { v.copy_from_slice(&d[..ligne]); }
            }
            for (v, d) in dessous.chunks_exact_mut(quart).zip(flou.chunks(pf as usize)) { v.copy_from_slice(&d[..quart]); }
        }
        Ok(())
    }
}
