//! Où va ce qui s'ouvre au-dessus de la barre.
//! Repris de `crates/shell/src/overlay.rs` de Smooth 0.7.1 (GPL-3.0-only) : les fonctions sans Windows, inchangées.
use crate::layout;
use crate::state::*;
use crate::ui::Ctx;
use crate::views;
use smooth_compose::painter::Shared;
use smooth_core::config::{Island, StartAt, SwitcherAt};
use smooth_core::layout::Seat;
use smooth_core::Rect;

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
}

/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    panel_owner(w).filter(|_| !floats(st, w))
}
/// Whether a panel that could grow out of an island opens beside the bar instead. Start can do so on its own.
pub fn floats(st: &State, w: &What) -> bool {
    panel_owner(w).is_some() && (st.cfg.bar.floats() || *w == What::Start && st.cfg.search.start_at != StartAt::Pill)
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(w: &What) -> Option<Island> {
    match w {
        What::Home | What::Player | What::Start | What::Code | What::Clips | What::Shot | What::Update => Some(Island::Pill),
        What::Quick(_) => Some(Island::Status),
        _ => layout::widget_owner(w),
    }
}
/// The places of the islands while that is open. The pill of an upright bar says less where it would lie down on it.
pub fn arrange(st: &State, sh: &Shared, ctx: &mut Ctx, open: Option<&Panel>, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    if st.no_place.get() == Some(ctx.monitor) {
        st.no_place.set(None);
    }
    let places = layout::islands(st, sh, ctx, grown);
    let pill = places.iter().find(|p| p.0 == Island::Pill && st.pill_lies(ctx.monitor)).map(|p| p.1);
    let Some((p, b)) = open.zip(pill) else { return places };
    let a = place_of(st, sh, *ctx, &Panel { from: layout::anchored(&p.what, p.from, &places), ..p.clone() }, None);
    if a.x >= b.right() || b.x >= a.right() || a.y >= b.bottom() || b.y >= a.bottom() {
        return places;
    }
    st.no_place.set(Some(ctx.monitor));
    layout::islands(st, sh, ctx, grown)
}

/// Where something goes that is open. `apps`: their island, if its icons get larger under the pointer.
pub fn place_of(st: &State, sh: &Shared, ctx: Ctx, p: &Panel, apps: Option<Rect>) -> Rect {
    let s = views::size(st, sh, ctx, &p.what);
    match &p.what {
        What::Settings(_) => layout::aside(ctx, s, st.settings_at).0,
        What::Switcher if st.cfg.switcher.place == SwitcherAt::Bar => {
            let (edge, screen) = (st.cfg.bar.edge, (ctx.w, ctx.h));
            let middle = Seat { at: edge.turn(screen).0 / 2.0, ..Default::default() };
            layout::above(st, ctx, edge.place(screen, middle), s, 10.0)
        }
        w if in_the_middle(w) => layout::middle(ctx, s),
        w if centred(st, w) => views::start::middle(st, ctx, s),
        What::StartFolder(_) => p.from.center(s.0, s.1),
        What::Note => p.from,
        What::Menu(_) => layout::at(st, ctx, p.from.x, p.from.y, s),
        // Magnified apps reach above the bar.
        What::Tip(_) => layout::above(st, ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
        w if floats(st, w) => layout::popover(st, ctx, p.from, s),
        _ => layout::above(st, ctx, p.from, s, 10.0),
    }
}

/// Start can open in the middle of the screen too.
fn centred(st: &State, w: &What) -> bool {
    *w == What::Start && st.cfg.search.start_at == StartAt::Middle
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Settings(_) | What::Welcome(_) | What::Switcher)
}
