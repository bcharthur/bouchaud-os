//! Couche framebuffer du bureau : primitives de dessin.
//!
//! Abstraction au-dessus du pilote d'affichage (`drivers::gfx`, framebuffer HD
//! truecolor via Bochs VBE). Le reste du GUI dessine via ce module, ce qui
//! permet de changer de backend d'affichage sans toucher aux applications.

#[allow(unused_imports)]
pub use crate::drivers::gfx::{
    draw_text, draw_text_scaled, draw_text_rgb, draw_text_prop, text_width,
    fill_rect_rgb, blit_rgb, blend_rgb, blend_rect_rgb, blend_span, melange_rampe, blit_argb_span, pixel_rgb,
    get_pixel_rgb, ligne_mut,
    enter, fill_rect, handoff_to_userland, leave, pixel, present, present_rect, rect,
    resume_from_userland, userland_owns_display,
    set_clip, reset_clip, pixels_dessines, pixels_texte, clip_rect, decoupe_touche,
    note_pixels_dessines, regle_avx2,
    dernier_present_rect, lfb_present_generation, trace_present,
    debit_framebuffer_mio_s,
    debut_trame, fin_trame, trame_possible, composition_directe,
    height, width,
    HEIGHT, WIDTH,
    C_BLACK, C_BLUE, C_CYAN, C_DKGRAY, C_GRAY, C_GREEN, C_RED, C_TITLE,
    C_WHITE, C_YELLOW,
};

pub use crate::drivers::gfx::fin_trame_gpu;
