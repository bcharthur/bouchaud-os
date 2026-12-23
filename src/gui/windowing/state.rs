use super::{Rect, WindowId};
use alloc::string::String;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowPlacement {
    Normal,
    Maximized,
    SnappedLeft,
    SnappedRight,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowConstraints {
    pub min_width: u32,
    pub min_height: u32,
}

impl Default for WindowConstraints {
    fn default() -> Self {
        Self { min_width: 160, min_height: 96 }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowFlags {
    pub resizable: bool,
    pub closable: bool,
    pub maximizable: bool,
    pub minimizable: bool,
    pub snappable: bool,
}

impl WindowFlags {
    pub const STANDARD: Self = Self {
        resizable: true,
        closable: true,
        maximizable: true,
        minimizable: true,
        snappable: true,
    };

    pub const FIXED_SURFACE: Self = Self {
        resizable: false,
        closable: true,
        maximizable: false,
        minimizable: true,
        snappable: false,
    };
}

impl Default for WindowFlags {
    fn default() -> Self { Self::STANDARD }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Window {
    pub id: WindowId,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub restore_rect: Option<Rect>,
    pub placement: WindowPlacement,
    /// Cadre et placement a retrouver en quittant le plein ecran demande par le
    /// programme (BOUCHAUD_PLEIN_ECRAN_CLIENT_V1). `Some` : il est en cours.
    pub avant_plein_ecran: Option<(Rect, WindowPlacement)>,
    pub min: bool,
    pub constraints: WindowConstraints,
    pub flags: WindowFlags,
}

impl Window {
    pub fn new(id: WindowId, title: String, rect: Rect, flags: WindowFlags) -> Self {
        Self {
            id,
            title,
            x: rect.x,
            y: rect.y,
            w: rect.width as i32,
            h: rect.height as i32,
            restore_rect: None,
            placement: WindowPlacement::Normal,
            avant_plein_ecran: None,
            min: false,
            constraints: WindowConstraints::default(),
            flags,
        }
    }

    pub fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.w.max(0) as u32, self.h.max(0) as u32)
    }

    pub fn set_rect(&mut self, rect: Rect) {
        self.x = rect.x; self.y = rect.y;
        self.w = rect.width as i32; self.h = rect.height as i32;
    }

    pub fn plein_ecran(&self) -> bool { self.avant_plein_ecran.is_some() }

    /// La zone utile couvre exactement `ecran` : titre et filets sortent du cadre.
    pub fn entre_plein_ecran(&mut self, ecran: Rect, titre: u32) {
        if self.plein_ecran() { return }
        self.avant_plein_ecran = Some((self.rect(), self.placement));
        let bord = super::geometry::WINDOW_BORDER as i32;
        self.set_rect(super::geometry::outer_rect_for_client_size(
            super::Point { x: ecran.x - bord, y: ecran.y - bord - titre as i32 },
            ecran.width, ecran.height, titre));
        self.placement = WindowPlacement::Maximized;
    }

    pub fn quitte_plein_ecran(&mut self) -> bool {
        let Some((rect, placement)) = self.avant_plein_ecran.take() else { return false };
        self.set_rect(rect);
        self.placement = placement;
        true
    }
}
