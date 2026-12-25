#!/usr/bin/env python3
"""applique.py SOURCE : adapte frame-rust (au commit de construit.sh) a Bouchaud OS.

Chaque remplacement doit trouver son texte une fois : si frame-rust change, la
construction s'arrete au lieu de livrer autre chose que ce qui a ete relu."""
import json, re, shutil, sys
from pathlib import Path
ICI, S = Path(__file__).resolve().parent, Path(sys.argv[1])
C = S / "crates"

def change(chemin, *paires):
    p = S / chemin
    t = p.read_text()
    for a, b in paires:
        if t.count(a) != 1:
            sys.exit(f"frame-rust a change : {chemin} ({t.count(a)} fois) : {a[:70]!r}")
        t = t.replace(a, b)
    p.write_text(t)

def garde(chemin, debut, fin):
    """Le texte du fichier entre deux reperes, `debut` compris."""
    t = (S / chemin).read_text()
    i = t.index(debut)
    return t[i:t.index(fin, i)]

# L'interface : Nautile au lieu de GTK et WebKit.
change("Cargo.toml",
       ('    "crates/tools",', '    "crates/fond", "crates/wry",'),
       ("[workspace.package]", '[patch.crates-io]\nwry = { path = "crates/wry" }\n\n[workspace.package]'))
shutil.copytree(ICI / "wry", C / "wry")
shutil.copy(ICI / "bureau/Cargo.toml", C / "desktop-host/Cargo.toml")
shutil.copy(ICI / "bureau/src/lib.rs", C / "desktop-host/src/lib.rs")
change("crates/ui/Cargo.toml", ('gtk = "0.19.0"\n', ""), ('webkit2gtk = "3.1.0"\n', ""),
       ('zbus = { version = "5.19.0", default-features = false, features = ["async-io", "blocking-api"] }\n', ""))
L = "crates/ui/src/linux/"
historique = garde(L + "setup.rs", "type Assignments =", "#[cfg(test)]")
delai = garde(L + "setup.rs", "const ROLLBACK_WINDOW", "\n") + "\n"
(S / L / "setup.rs").write_text((ICI / "ui/setup.rs").read_text() + delai + historique)
change(L + "monitors.rs",
       ("use zbus::blocking::{Connection, MessageIterator};\n", ""),
       ('const DISPLAY_CONFIG: &str = "org.gnome.Mutter.DisplayConfig";\n', ""),
       (garde(L + "monitors.rs", "fn listen()", "/// Returns `true` once"),
        "pub(crate) fn watch() { super::process::release_large_buffers(); }\n\n"))
for f in ("window", "hotkeys", "instance", "open", "notify"):
    shutil.copy(ICI / f"ui/{f}.rs", S / L / f"{f}.rs")
# Les adresses de la page sont relatives : le port change a chaque lancement.
change("crates/ui/src/protocol.rs",
       ('pub const UI_ORIGIN: &str = "frameui://localhost";', 'pub const UI_ORIGIN: &str = "";'),
       ('pub const UI_ENTRY_URL: &str = "frameui://localhost/index.html";', 'pub const UI_ENTRY_URL: &str = "/index.html";'))

# Un fichier choisi par la personne : tous les formats de mpv.sh, images comprises
# (FFmpeg n'est sur d'un JPEG qu'a 25 %).
V = "crates/video/src/linux/software.rs"
change(V,
       ("    pub fn open_source(\n        lib: &Arc<MpvLibrary>,\n        file: Arc<File>,\n        render_vendor: Option<u32>,\n        wake: impl Fn() + Send + Sync + 'static,\n    ) -> Result<Self> {\n",
        '''    pub fn open_source(
        lib: &Arc<MpvLibrary>,
        file: Arc<File>,
        render_vendor: Option<u32>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let mut video = Self::open_with(lib, file, &[], wake)?;
        if wants_hardware(video.width, video.height) {
            video.use_hardware(render_vendor);
        }
        Ok(video)
    }

    /// Any file mpv can play, still pictures included. Its demuxers are those of `mpv.sh`.
    pub fn open_file(lib: &Arc<MpvLibrary>, path: &std::path::Path, wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let file = File::open(path).map_err(|e| VideoError::Render(format!("{}: {e}", path.display())))?;
        Self::open_with(lib, Arc::new(file), &[("demuxer-lavf-format", ""), ("demuxer-lavf-probescore", "20"), ("image-display-duration", "inf"), ("vd-lavc-threads", "6")], wake)
    }

    /// Scales the frames to `width`x`height` while decoding: FFmpeg shares that work between
    /// cores, on a thread of its own, where [`Self::render`] would do it alone.
    pub fn reduce(&mut self, width: u32, height: u32) {
        self.set_output_size(width, height);
        let even = |v: u32| v.next_multiple_of(2);
        let filter = format!("lavfi=[scale=w={}:h={}:flags=bicubic]", even(self.width), even(self.height));
        if let Err(error) = self.handle.set_property_string("vf", &filter) {
            tracing::debug!(%error, "frames are scaled when rendered");
        }
    }

    /// The current frame as decoded, for the GPU to convert (`portage/mpv-plans.patch`).
    /// `None` when it is not planar 8-bit YUV of the expected size: use [`Self::render`].
    pub fn planes(&mut self) -> Option<Planes<'_>> {
        let mut size: [c_int; 2] = [self.width as c_int, self.height as c_int];
        let mut stride = 1usize;
        let mut block: c_int = 0;
        let mut raw = RawPlanes { planes: [std::ptr::null(); 3], strides: [0; 3], w: 0, h: 0, cw: 0, ch: 0, matrix: [0.0; 9], add: [0.0; 3], chroma: [0.0; 2] };
        let param = |kind, data| MpvRenderParam { kind, data };
        let mut params = [
            param(render_param::SW_SIZE, size.as_mut_ptr().cast()),
            param(render_param::SW_FORMAT, c"plans".as_ptr().cast_mut().cast()),
            param(render_param::SW_STRIDE, std::ptr::from_mut(&mut stride).cast()),
            param(render_param::SW_POINTER, std::ptr::from_mut(&mut raw).cast()),
            param(render_param::BLOCK_FOR_TARGET_TIME, std::ptr::from_mut(&mut block).cast()),
            param(render_param::INVALID, std::ptr::null_mut()),
        ];
        // SAFETY: `params` is INVALID-terminated and its payloads live across the call.
        let code = unsafe { (self.context.api.render)(self.context.raw, params.as_mut_ptr()) };
        if code < 0 || raw.planes.iter().any(|p| p.is_null()) { return None; }
        let (w, h, cw, ch) = (raw.w as usize, raw.h as usize, raw.cw as usize, raw.ch as usize);
        let plane = |n: usize, w: usize, h: usize| {
            // SAFETY: mpv keeps this picture until the next render call, which needs `&mut self`.
            Plane { bytes: unsafe { std::slice::from_raw_parts(raw.planes[n], raw.strides[n] * (h - 1) + w) }, stride: raw.strides[n], width: w as u32, height: h as u32 }
        };
        Some(Planes { planes: [plane(0, w, h), plane(1, cw, ch), plane(2, cw, ch)], matrix: raw.matrix, add: raw.add, chroma: raw.chroma })
    }

    fn open_with(
        lib: &Arc<MpvLibrary>,
        file: Arc<File>,
        more: &[(&str, &str)],
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
'''),
       ("/// An `mpv_render_context` of the software API.\n", '''/// `struct plans` of `portage/mpv-plans.patch`.
#[repr(C)]
struct RawPlanes { planes: [*const u8; 3], strides: [usize; 3], w: c_int, h: c_int, cw: c_int, ch: c_int, matrix: [f32; 9], add: [f32; 3], chroma: [f32; 2] }

/// One plane of a decoded frame, one byte per sample.
pub struct Plane<'a> { pub bytes: &'a [u8], pub stride: usize, pub width: u32, pub height: u32 }

/// A decoded frame: RGB = `matrix` * YUV + `add`; `chroma` is where the chroma samples
/// sit, in luma pixels from the centre of the pixels they cover.
pub struct Planes<'a> { pub planes: [Plane<'a>; 3], pub matrix: [f32; 9], pub add: [f32; 3], pub chroma: [f32; 2] }

/// An `mpv_render_context` of the software API.
'''),
       ("for (name, value) in OPTIONS {", "for (name, value) in OPTIONS.iter().chain(more).copied() {"),
       ("        if wants_hardware(video.width, video.height) {\n            video.use_hardware(render_vendor);\n        }\n        Ok(video)\n    }\n\n    /// Waits",
        "        Ok(video)\n    }\n\n    /// Waits"))

change("crates/video/src/lib.rs", ("pub use linux::SoftwareVideo;", "pub use linux::{Plane, Planes, SoftwareVideo};"))
change("crates/video/src/linux/mod.rs", ("pub use software::SoftwareVideo;", "pub use software::{Plane, Planes, SoftwareVideo};"))

# La pause : l'application arrete ses programmes ; le lecteur doit la connaitre.
change("crates/ui/src/supervisor.rs", ("        self.paused = paused;\n        if paused {", "        self.paused = paused;\n        frame_desktop_host::pause(paused);\n        if paused {"),
       ("        self.paused = false;\n        self.last_error = None;", "        self.paused = false;\n        frame_desktop_host::pause(false);\n        self.last_error = None;"))

# Le lecteur : OpenGL au lieu de Vulkan, sans Pango (fond « Musique » seulement).
change("crates/render/Cargo.toml", ('"dx12", "vulkan", "wgsl"', '"dx12", "vulkan", "gles", "wgsl"'), ('pangocairo = "0.22"', ""))
change("crates/render/src/context.rs", ("Vulkan => wgpu::Backends::VULKAN", "Vulkan => wgpu::Backends::GL"))
shutil.copy(ICI.parent / "sans_pango.rs", C / "render/src/linux/music_text.rs")
shutil.copytree(ICI.parent / "src", C / "fond/src")
shutil.copy(ICI.parent / "Cargo.toml", C / "fond/Cargo.toml")
# La taille : le programme part dans une image a place comptee.
# Seul ce qui calcule des pixels garde la vitesse maximale.
VITE = ("frame-fond", "frame-render", "frame-video", "image", "image-webp", "png", "gif", "zune-core", "zune-jpeg", "fdeflate", "lz4_flex", "bytemuck")
change("Cargo.toml", ('opt-level = 3\nlto = "thin"', 'opt-level = "s"\nlto = "fat"'),
       ('strip = "symbols"\n', 'strip = "symbols"\n' + "".join(f'\n[profile.release.package.{p}]\nopt-level = 3\n' for p in VITE)))

# Un reglage de plus par fond : la force des effets vivants (`vivant.wgsl`).
change("crates/scene/src/config.rs",
       ("    /// Mirror wallpaper horizontally (#93).\n    #[serde(default)]\n    pub flip_x", "    /// Strength of the living effects (`0.0..=2.0`, default `1.0`).\n    #[serde(default = \"default_one\")]\n    pub living: f32,\n    /// Mirror wallpaper horizontally (#93).\n    #[serde(default)]\n    pub flip_x"),
       ("            gamma: 1.0,\n            flip_x: false,", "            gamma: 1.0,\n            living: 1.0,\n            flip_x: false,"),
       ("        self.gamma = clamp_finite(self.gamma, 0.25, 2.5, 1.0);\n", "        self.gamma = clamp_finite(self.gamma, 0.25, 2.5, 1.0);\n        self.living = clamp_finite(self.living, 0.0, 2.0, 1.0);\n"))
t = (S / "crates/ui/src/ipc.rs").read_text()
for a, b, n in (("        gamma: Option<f32>,\n", "        gamma: Option<f32>,\n        #[serde(default)]\n        living: Option<f32>,\n", 1), ("    pub gamma: f32,\n", "    pub gamma: f32,\n    pub living: f32,\n", 1),
                (" gamma: disp.gamma,", " gamma: disp.gamma, living: disp.living,", 3)):
    if t.count(a) != n: sys.exit(f"frame-rust a change : ipc.rs ({t.count(a)} fois) : {a!r}")
    t = t.replace(a, b)
(S / "crates/ui/src/ipc.rs").write_text(t)
change("crates/ui/src/app.rs", ("                gamma,\n                flip_x,", "                gamma,\n                living,\n                flip_x,"),
       ("                if let Some(v) = gamma {", "                if let Some(v) = living {\n                    disp.living = v;\n                }\n                if let Some(v) = gamma {"),
       ("            item.gamma = disp.gamma;\n", "            item.gamma = disp.gamma;\n            item.living = disp.living;\n"))
change("crates/ui/assets/index.html",
       ('                <div class="prop-row is-stacked" id="wp-stop-row">',
        '''                <div class="prop-row is-stacked">
                  <div class="prop-label" data-i18n="inspector.living">Living effects</div>
                  <div class="prop-slider-wrap">
                    <input type="range" class="win-slider" id="wp-living" min="0" max="2" step="0.05" value="1" />
                    <span class="mono-val" id="wp-living-val">100%</span>
                  </div>
                </div>
                <div class="prop-row is-stacked" id="wp-stop-row">'''))
change("crates/ui/assets/app.js",
       ("    const gam = Number(wp.gamma != null ? wp.gamma : 1.0);\n", "    const gam = Number(wp.gamma != null ? wp.gamma : 1.0);\n    const viv = Number(wp.living != null ? wp.living : 1.0);\n"),
       ('    setRange("wp-gamma", "wp-gamma-val", gam, (v) => v.toFixed(2));\n', '    setRange("wp-gamma", "wp-gamma-val", gam, (v) => v.toFixed(2));\n    setRange("wp-living", "wp-living-val", viv, (v) => `${Math.round(v * 100)}%`);\n'),
       ("      Math.abs(gam - 1.0) > 0.005;", "      Math.abs(viv - 1.0) > 0.005 ||\n      Math.abs(gam - 1.0) > 0.005;"),
       ('    const wpGamInp = document.getElementById("wp-gamma");\n', '    const wpGamInp = document.getElementById("wp-gamma");\n    const wpVivInp = document.getElementById("wp-living");\n'),
       ("        gamma: Number.isFinite(gam) ? gam : 1.0,\n", "        gamma: Number.isFinite(gam) ? gam : 1.0,\n        living: Number(wpVivInp.value),\n"),
       ('      [wpGamInp, "wp-gamma-val", (v) => v.toFixed(2)],\n', '      [wpGamInp, "wp-gamma-val", (v) => v.toFixed(2)],\n      [wpVivInp, "wp-living-val", (v) => `${Math.round(v * 100)}%`],\n'),
       ('        if (wpGamInp) wpGamInp.value = "1";\n', '        if (wpGamInp) wpGamInp.value = "1";\n        wpVivInp.value = "1";\n'),
       ('          [wpGamInp, "wp-gamma-val", "1.00"],\n', '          [wpGamInp, "wp-gamma-val", "1.00"],\n          [wpVivInp, "wp-living-val", "100%"],\n'))

# Le francais. Les onglets Musique et YouTube attendent un lecteur MPRIS et yt-dlp,
# que Bouchaud OS n'a pas : ils ne se montrent pas.
textes = dict(l.split("=", 1) for l in (ICI / "fr.txt").read_text().splitlines() if l and l[0] != "#")
textes |= {f"linux.{k}": v for k, v in textes.items()}
(S / "crates/ui/assets/i18n/fr.json").write_text(json.dumps(textes, ensure_ascii=False))
change("crates/ui/src/protocol.rs",
       ("/// Embedded Arabic translation", '/// Embedded French translation catalog.\npub const FR_JSON: &str = include_str!("../assets/i18n/fr.json");\n\n/// Embedded Arabic translation'),
       ('        "i18n/ar.json" if', '        "i18n/fr.json" if language == "fr" => {\n            text_response(StatusCode::OK, "application/json; charset=utf-8", FR_JSON)\n        }\n        "i18n/ar.json" if'))
change("crates/ui/src/i18n.rs",
       ("{AR_JSON, ES_JSON,", "{AR_JSON, ES_JSON, FR_JSON,"),
       ("fn ar_catalog()", "fn fr_catalog() -> &'static HashMap<String, String> {\n    static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();\n    CATALOG.get_or_init(|| serde_json::from_str(FR_JSON).unwrap_or_default())\n}\n\nfn ar_catalog()"),
       ('        "ar" => ar_catalog()', '        "fr" => fr_catalog().get(key).map(String::as_str),\n        "ar" => ar_catalog()'))
change("crates/ui/src/app.rs",
       ('                    "ar" => "ar",', '                    "fr" => "fr",\n                    "ar" => "ar",'),
       ('            Some("tr") => return "tr",', '            Some("tr") => return "tr",\n            Some("fr") => return "fr",'))
change("crates/scene/src/config.rs",
       ('            value if value.split([\'-\', \'_\']).next() == Some("es") => "es".to_string(),',
        '            value if value.split([\'-\', \'_\']).next() == Some("es") => "es".to_string(),\n            "fr" => "fr".to_string(),'))
# Le Workshop se telecharge avec Wallpaper Engine et le catalogue libre n'est fait que de
# pages web : Decouvrir s'ouvre sur les fonds animes que Bouchaud OS sait jouer.
# Faire defiler la page en passant sur un curseur ne doit pas le changer.
change("crates/ui/assets/app.js", ('(() => {\n  "use strict";\n', '''(() => {
  "use strict";
  document.addEventListener("wheel", (e) => {
    if (e.target instanceof Element && e.target.closest('input[type="range"]')) e.stopPropagation();
  }, { capture: true, passive: true });
'''))
change("crates/ui/assets/app.js", ('["en", "zh-CN"', '["en", "fr", "zh-CN"'),
       ('    discoverSource: "workshop",', '    discoverSource: "motionbgs",'),
       ('valid.includes(src) ? src : "workshop"', 'valid.includes(src) ? src : "motionbgs"'))
change("crates/ui/assets/index.html",
       ('<option value="es"', '<option value="fr">Français</option>\n                <option value="es"'),
       ('<button class="folder-tab" data-view="music"', '<button class="folder-tab" style="display:none" data-view="music"'),
       ('<button class="folder-tab" data-view="youtube"', '<button class="folder-tab" style="display:none" data-view="youtube"'))
# Nautile dessine sa propre barre sous celle, deja peinte, des curseurs.
with open(S / "crates/ui/assets/styles.css", "a") as f:
    f.write("\ninput[type=range]::slider-track, input[type=range]::slider-fill { background: transparent !important; border: 0 !important; }\n")
    # Ce que Bouchaud OS n'offre pas encore a un fond ne se montre pas : son, regles
    # par application, raccourcis globaux, batterie, demarrage, mises a jour.
    absents = [f'.settings-group-label[data-i18n="settings.group.{g}"]' for g in
               ("audio", "appRules", "hotkeys", "pausePower", "windowStartup", "updates")]
    cartes = [f'.win-setting-card:has([data-i18n="settings.{c}"])' for c in ("gpu", "singleDecode", "weAssetsFolder", "allowWebRedirects", "allowWebPointerInput")]
    f.write(", ".join(absents + [a + " + .settings-stack" for a in absents] + cartes + [
        "#btn-mute", "#wp-audio-card", '[data-discover-src="workshop"]', '[data-discover-src="free"]']) + " { display: none !important; }\n")
    # Nautile garde l'ancienne marge de l'invite quand le champ change de largeur.
    f.write(".we-search input::placeholder { position: absolute !important; left: 11px; width: auto !important; margin: 0 !important; }\n")
