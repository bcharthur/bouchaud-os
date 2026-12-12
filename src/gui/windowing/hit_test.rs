use super::{Point, Rect, WindowId};

pub const TITLEBAR_HEIGHT: u32 = 32;
/// BOUCHAUD_VISUELS_FEUX_V1 : trois boutons a GAUCHE -- fermer, reduire,
/// agrandir. BouchaudVisuels, theme Tahoe (`janelas/src/mj1.rs::lights_layout`) : centres
/// a 16, 39 et 62 px, rayon 7.
pub const WINDOW_BUTTON_WIDTH: u32 = 23;
/// Retrait de la premiere case : son centre tombe a 16 px du bord.
pub const WINDOW_BUTTON_INSET: u32 = 5;
pub const RESIZE_BORDER: u32 = 5;

pub const WINDOW_CHROME: ChromeMetrics = ChromeMetrics {
    titlebar_height: TITLEBAR_HEIGHT,
    resize_border: RESIZE_BORDER,
    button_width: WINDOW_BUTTON_WIDTH,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HitRegion {
    Outside, Client, Titlebar, Close, Minimize, Maximize,
    Left, Right, Top, Bottom, NorthWest, NorthEast, SouthWest, SouthEast,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChromeMetrics {
    pub titlebar_height: u32,
    pub resize_border: u32,
    pub button_width: u32,
}

pub fn titlebar_rect(window: Rect, metrics: ChromeMetrics) -> Rect {
    Rect::new(window.x, window.y, window.width, metrics.titlebar_height)
}

fn button_rect(window: Rect, metrics: ChromeMetrics, rang: u32) -> Rect {
    Rect::new(window.x + (WINDOW_BUTTON_INSET + metrics.button_width * rang) as i32,
        window.y, metrics.button_width, metrics.titlebar_height)
}

pub fn close_button_rect(window: Rect, metrics: ChromeMetrics) -> Rect {
    button_rect(window, metrics, 0)
}

pub fn minimize_button_rect(window: Rect, metrics: ChromeMetrics) -> Rect {
    button_rect(window, metrics, 1)
}

pub fn maximize_button_rect(window: Rect, metrics: ChromeMetrics) -> Rect {
    button_rect(window, metrics, 2)
}

/// Controls have priority over resize borders. A fixed-surface window passes
/// `resizable = false`, in which case this function never returns a resize
/// region and edge pixels fall back to controls, titlebar, or client.
pub fn hit_test(window: Rect, point: Point, metrics: ChromeMetrics,
    resizable: bool) -> HitRegion {
    if !window.outset(metrics.resize_border).contains(point) { return HitRegion::Outside; }
    if close_button_rect(window, metrics).contains(point) { return HitRegion::Close }
    if maximize_button_rect(window, metrics).contains(point) { return HitRegion::Maximize }
    if minimize_button_rect(window, metrics).contains(point) { return HitRegion::Minimize }
    if !resizable {
        return if titlebar_rect(window, metrics).contains(point) { HitRegion::Titlebar }
            else if window.contains(point) { HitRegion::Client } else { HitRegion::Outside };
    }
    let border = metrics.resize_border as i32;
    let left = point.x < window.x + border;
    let right = point.x >= window.right() - border;
    let top = point.y < window.y + border;
    let bottom = point.y >= window.bottom() - border;
    match (left, right, top, bottom) {
        (true, _, true, _) => return HitRegion::NorthWest,
        (_, true, true, _) => return HitRegion::NorthEast,
        (true, _, _, true) => return HitRegion::SouthWest,
        (_, true, _, true) => return HitRegion::SouthEast,
        (true, _, _, _) => return HitRegion::Left,
        (_, true, _, _) => return HitRegion::Right,
        (_, _, true, _) => return HitRegion::Top,
        (_, _, _, true) => return HitRegion::Bottom,
        _ => {}
    }
    if titlebar_rect(window, metrics).contains(point) { HitRegion::Titlebar }
    else { HitRegion::Client }
}

/// BOUCHAUD_TITRE_CLIC_V1 : l'appui sur une barre de titre est-il devenu un
/// glissement ? En dessous du seuil du double-clic, c'est un clic : une fenetre
/// agrandie reste agrandie, et le bord de l'ecran n'aimante rien.
pub fn tire_assez(depart: (i32, i32), actuel: (i32, i32)) -> bool {
    (actuel.0 - depart.0).abs().max((actuel.1 - depart.1).abs()) > DoubleClickDetector::MAX_DISTANCE
}

/// Monotonic-time double click recognizer, independent from frame scheduling.
#[derive(Clone, Copy, Debug, Default)]
pub struct DoubleClickDetector { last: Option<(WindowId, u8, Point, u64)> }

impl DoubleClickDetector {
    pub const MAX_DELAY_MS: u64 = 400;
    pub const MAX_DISTANCE: i32 = 6;

    pub fn click(&mut self, id: WindowId, button: u8, point: Point, now_ms: u64) -> bool {
        let double = self.last.map(|(old_id, old_button, old_point, old_ms)| {
            old_id == id && old_button == button
                && now_ms.saturating_sub(old_ms) <= Self::MAX_DELAY_MS
                && (old_point.x - point.x).abs() <= Self::MAX_DISTANCE
                && (old_point.y - point.y).abs() <= Self::MAX_DISTANCE
        }).unwrap_or(false);
        self.last = if double { None } else { Some((id, button, point, now_ms)) };
        double
    }

    /// Oublie l'appui precedent : le suivant repartira de zero.
    ///
    /// Un appui qui a servi a TIRER une fenetre n'est pas la premiere moitie
    /// d'un double-clic. Sans cet oubli, relacher apres un deplacement puis
    /// reappuyer au meme endroit basculait le plein ecran -- exactement ce
    /// que l'utilisateur venait d'eviter en deplacant la fenetre a la main.
    pub fn oublie(&mut self) {
        self.last = None;
    }
}
