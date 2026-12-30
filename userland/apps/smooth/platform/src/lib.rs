//! Ce que Smooth demande au système, un module par sujet, sans Windows.
//!
//! Les types sont ceux de `crates/platform` d'origine (GPL-3.0-only) : ses vues les nomment. Ce qui n'existe pas dans
//! Bouchaud OS (VPN, bureaux virtuels, zone de notification…) garde son type et reste vide.

pub type Error = String;
pub type Result<T> = std::result::Result<T, Error>;

pub mod util {
    use smooth_core::date::Date;

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SystemLook {
        pub dark: bool,
        pub transparency: bool,
        pub animations: bool,
        pub h24: bool,
        pub language: &'static str,
        pub accent: Option<u32>,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Monitor {
        pub id: isize,
        pub name: String,
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
        pub scale: f32,
        pub primary: bool,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct MonitorName {
        pub path: String,
        pub label: String,
    }
    /// Secondes depuis 1970, temps universel.
    pub fn now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }
    /// L'horloge de Bouchaud OS est déjà à l'heure locale.
    pub fn local_now() -> i64 {
        now()
    }
    pub fn to_local(utc: i64) -> i64 {
        utc
    }
    pub fn decimal_comma() -> bool {
        smooth_core::i18n::tag().starts_with("fr")
    }
    pub fn thousand_points() -> bool {
        false
    }
    /// 0 = lundi.
    pub fn first_day() -> usize {
        0
    }
    pub fn short_date(d: Date) -> String {
        format!("{:02}/{:02}/{}", d.d, d.m, d.y)
    }
    pub fn data_dir() -> std::path::PathBuf {
        "/persist/smooth".into()
    }
    pub fn system(name: &str) -> String {
        format!("/bin/{name}")
    }
    pub fn explorer() -> String {
        "/bin/fichiers-gui".into()
    }
    pub fn files() -> String {
        explorer()
    }
    pub fn file_stem(path: &str) -> String {
        std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

pub mod image {
    use crate::Result;
    use std::path::Path;

    /// BGRA prémultiplié.
    #[derive(Clone, PartialEq)]
    pub struct Pixels {
        pub w: u32,
        pub h: u32,
        pub bgra: Vec<u8>,
    }
    impl std::fmt::Debug for Pixels {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{}x{}", self.w, self.h)
        }
    }
    impl Pixels {
        pub fn rgba(&self) -> Vec<u8> {
            self.bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
        }
        /// Three box passes: close to a Gaussian and fast.
        pub fn blur(&mut self, radius: usize) {
            let (w, h) = (self.w as usize, self.h as usize);
            if w == 0 || h == 0 || radius == 0 {
                return;
            }
            let mut tmp = vec![0u8; self.bgra.len()];
            let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, line: usize| {
                for l in 0..lines {
                    let at = |i: isize| l * line + (i.clamp(0, n as isize - 1) as usize) * step;
                    for c in 0..4 {
                        let r = radius as isize;
                        let mut sum: u32 = (-r..=r).map(|i| src[at(i) + c] as u32).sum();
                        for i in 0..n as isize {
                            dst[at(i) + c] = (sum / (2 * r as u32 + 1)) as u8;
                            sum = sum + src[at(i + r + 1) + c] as u32 - src[at(i - r) + c] as u32;
                        }
                    }
                }
            };
            for _ in 0..3 {
                pass(&self.bgra, &mut tmp, w, h, 4, w * 4);
                pass(&tmp, &mut self.bgra, h, w, w * 4, 4);
            }
        }
    }
    /// Un PNG, quel que soit son format de pixel.
    pub fn decode(octets: &[u8], _max: u32) -> Result<Pixels> {
        let mut d = png::Decoder::new(std::io::Cursor::new(octets));
        d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut r = d.read_info().map_err(|e| e.to_string())?;
        let mut brut = vec![0; r.output_buffer_size().ok_or("image trop grande")?];
        let i = r.next_frame(&mut brut).map_err(|e| e.to_string())?;
        let gris = i.color_type == png::ColorType::GrayscaleAlpha;
        let mut bgra = Vec::with_capacity((i.width * i.height * 4) as usize);
        for p in brut[..i.buffer_size()].chunks_exact(if gris { 2 } else { 4 }) {
            let [r, g, b, a] = if gris { [p[0], p[0], p[0], p[1]] } else { [p[0], p[1], p[2], p[3]] };
            let m = |v: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
            bgra.extend([m(b), m(g), m(r), a]);
        }
        Ok(Pixels { w: i.width, h: i.height, bgra })
    }
    pub fn load(path: &str, max: u32) -> Result<Pixels> {
        decode(&std::fs::read(path).map_err(|e| e.to_string())?, max)
    }
    pub fn png(p: &Pixels) -> Result<Vec<u8>> {
        let mut droit = p.rgba();
        for q in droit.chunks_exact_mut(4).filter(|q| q[3] != 0) {
            let a = q[3] as u32;
            q[..3].iter_mut().for_each(|v| *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8);
        }
        let mut out = vec![];
        let mut e = png::Encoder::new(&mut out, p.w, p.h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().and_then(|mut w| w.write_image_data(&droit)).map_err(|e| e.to_string())?;
        Ok(out)
    }
    pub fn save_png(path: &Path, p: &Pixels) -> Result<()> {
        std::fs::write(path, png(p)?).map_err(|e| e.to_string())
    }
}

pub mod media {
    use crate::image::Pixels;
    use std::sync::Arc;
    use std::time::Instant;

    #[derive(Clone, Debug)]
    pub struct Track {
        pub app: String,
        pub title: String,
        pub artist: String,
        pub cover: Option<Arc<Pixels>>,
        pub playing: bool,
        pub position: f64,
        pub duration: f64,
        pub at: Instant,
        pub can_next: bool,
        pub can_prev: bool,
        pub can_seek: bool,
        pub source: Option<usize>,
        pub sources: usize,
    }
    impl Track {
        pub fn now(&self) -> f64 {
            let p = self.position + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
            if self.duration > 0.0 {
                p.min(self.duration)
            } else {
                p
            }
        }
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Cmd {
        Sessions,
        Changed,
        Song,
        Toggle,
        Next,
        Prev,
        Seek(f64),
        Source(usize),
        Players,
        Preview(u64, Button),
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Button {
        Previous,
        Play,
        Pause,
        Next,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Player {
        pub key: u64,
        pub app: String,
        pub playing: bool,
        pub can_play_pause: bool,
        pub can_prev: bool,
        pub can_next: bool,
    }
}

pub mod wins {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Win {
        pub hwnd: isize,
        pub title: String,
        pub aumid: String,
        pub exe: String,
        pub pid: u32,
        pub minimized: bool,
        pub monitor: isize,
    }
}

pub mod apps {
    use smooth_core::removal::Remove;

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct App {
        pub id: String,
        pub name: String,
        pub target: String,
        pub shared: bool,
        pub place: String,
        pub folder: String,
        pub remove: Remove,
    }
}

pub mod files {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Hit {
        pub name: String,
        pub path: String,
        pub folder: bool,
    }
}

pub mod power {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Battery {
        pub percent: u8,
        pub charging: bool,
        pub plugged: bool,
        pub saver: bool,
        pub minutes: Option<u32>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Mode {
        Efficiency,
        Balanced,
        Performance,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Plan {
        pub id: u128,
        pub name: String,
        pub active: bool,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Screen {
        pub monitor: isize,
        pub level: f32,
    }
}

pub mod stats {
    pub use smooth_core::stats::{By, Instance, Process};

    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct Gpu {
        pub id: u64,
        pub name: String,
        pub load: f32,
        pub used: u64,
        pub total: u64,
        pub celsius: Option<f32>,
    }
    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct Disk {
        pub letter: char,
        pub label: String,
        pub free: u64,
        pub total: u64,
        pub busy: f32,
    }
    impl Disk {
        /// Sans lettre de lecteur : son nom seul.
        pub fn name(&self) -> String {
            if self.label.is_empty() { smooth_core::i18n::tr("Disk").into() } else { self.label.clone() }
        }
    }
    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct Stats {
        pub cpu: f32,
        pub uptime: i64,
        pub mem_used: u64,
        pub mem_total: u64,
        pub disks: Vec<Disk>,
        pub down: f64,
        pub up: f64,
        pub adapter: String,
        pub gpus: Vec<Gpu>,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Adapter {
        pub id: String,
        pub name: String,
    }
    /// Seules les applications installées par l'utilisateur se ferment d'ici.
    pub fn may_end(p: &Process) -> bool {
        p.exe.starts_with("/usr/")
    }
}

pub mod tray {
    use crate::image::Pixels;

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Icon {
        pub hwnd: isize,
        pub uid: u32,
        pub pin_key: String,
        pub tip: String,
        pub image: Option<std::sync::Arc<Pixels>>,
        pub hidden: bool,
    }
    impl Icon {
        pub fn available(&self) -> bool {
            !self.hidden && self.image.is_some()
        }
        pub fn of_windows(&self) -> bool {
            false
        }
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Progress {
        pub percent: u8,
        pub pace: Pace,
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Pace {
        Going,
        Paused,
        Failed,
    }
}

pub mod notify {
    use smooth_core::toast::{Click, Face};

    #[derive(Clone, Debug, PartialEq)]
    pub struct Note {
        pub id: u32,
        pub app: String,
        pub aumid: String,
        pub title: String,
        pub body: String,
        pub at: i64,
        pub face: Option<Face>,
        pub click: Option<Click>,
        pub source: Option<String>,
        pub tray: Option<crate::tray::Icon>,
        pub asks: bool,
    }
    impl Note {
        pub fn whole_sender(&self) -> String {
            self.source.as_ref().map_or_else(|| self.app.clone(), |s| format!("{} · {s}", self.app))
        }
    }
}

pub mod drives {
    use crate::stats::Disk;

    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct Drive {
        pub number: u32,
        pub disks: Vec<Disk>,
    }
    impl Drive {
        pub fn name(&self) -> String {
            self.disks.iter().map(Disk::name).collect::<Vec<_>>().join(", ")
        }
        pub fn free(&self) -> Option<u64> {
            self.disks.iter().any(|d| d.total > 0).then(|| self.disks.iter().map(|d| d.free).sum())
        }
    }
}

pub mod net {
    use crate::vpn::Vpn;
    pub use smooth_core::bluetooth::Bluetooth;

    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct Wifi {
        pub ssid: String,
        pub signal: u32,
        pub secure: bool,
        pub known: bool,
        pub connected: bool,
        pub profile: String,
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Asked {
        pub device: u128,
        pub connect: bool,
        pub failed: bool,
    }
    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct Net {
        pub online: bool,
        pub name: String,
        pub wireless: bool,
        pub bars: u8,
        pub wifi: Option<bool>,
        pub bluetooth: Option<bool>,
        pub airplane: Option<bool>,
        pub flight: bool,
        pub hotspot: Option<bool>,
        pub vpns: Vec<Vpn>,
        pub dialing: Option<(String, bool)>,
        pub networks: Vec<Wifi>,
        pub scanning: bool,
        pub blocked: bool,
        pub joining: Option<String>,
        pub failed: Option<String>,
        pub devices: Vec<Bluetooth>,
        pub asked: Vec<Asked>,
        pub switched: u32,
    }
    impl Net {
        pub fn keep_switches(&mut self, shown: &Net) {
            (self.wifi, self.bluetooth) = (shown.wifi, shown.bluetooth);
            (self.airplane, self.hotspot) = (shown.airplane, shown.hotspot);
        }
        pub fn asked(&self, d: &Bluetooth) -> Option<Asked> {
            self.asked.iter().find(|a| a.device == d.container).copied()
        }
    }
}

pub mod desks {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Desk {
        pub id: String,
        pub name: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Desks {
        pub all: Vec<Desk>,
        pub shown: usize,
    }
    impl Default for Desks {
        fn default() -> Self {
            Self { all: vec![Desk::default()], shown: 0 }
        }
    }
}

pub mod audio {
    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct Device {
        pub id: String,
        pub name: String,
        pub headphones: bool,
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Session {
        pub exe: String,
        pub volume: f32,
        pub muted: bool,
        pub playing: bool,
    }
    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct Sound {
        pub volume: f32,
        pub muted: bool,
        pub quiet: Option<bool>,
        pub device: String,
        pub devices: Vec<Device>,
        pub sessions: Vec<Session>,
        pub stepped: Option<(String, f32)>,
    }
    pub const BANDS: usize = 5;
}

pub mod keyboard {
    use smooth_core::keyboard::Layout;

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Now {
        pub window: isize,
        pub layouts: Vec<Layout>,
        pub id: isize,
        pub sign: Option<&'static str>,
        pub refused: bool,
    }
    impl Now {
        pub fn layout(&self) -> Option<&Layout> {
            self.layouts.iter().find(|l| l.id == self.id)
        }
    }
}

pub mod privacy {
    #[derive(Clone, Debug, PartialEq, Default)]
    pub struct InUse {
        pub microphone: Vec<String>,
        pub camera: Vec<String>,
    }
}

pub mod badges {
    pub type Numbers = std::collections::HashMap<String, String>;
}

pub mod calendars {
    use smooth_core::calendars::Day;
    use smooth_core::config::Calendar;
    use smooth_core::date::Date;
    use std::rc::Rc;

    /// Aucun second calendrier n'est connu ici.
    pub fn day(_of: Calendar, _day: Date) -> Option<Rc<Day>> {
        None
    }
}

pub mod vpn {
    pub const PAGE: &str = "bouchaud:reseau";
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Vpn {
        pub name: String,
        pub connected: bool,
    }
}

pub mod wallpaper {
    /// Les fonds d'écran livrés, au plus `max`.
    pub fn choices(max: usize) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir("/usr/share/fonds").into_iter().flatten().flatten().map(|f| f.path().to_string_lossy().into_owned()).filter(|p| p.ends_with(".png")).collect();
        v.sort();
        v.truncate(max);
        v
    }
}

pub mod hotspot {
    pub const PAGE: &str = "bouchaud:reseau";
}
