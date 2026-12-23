// SPDX-License-Identifier: GPL-3.0-only
//! Le texte du fond « Musique » de frame-rust, sans Pango : il n'est pas joue
//! sur Bouchaud OS.

pub(crate) struct InfoBlock<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub badge: &'a str,
    pub centered: bool,
}

pub(crate) fn rasterize_info_block(b: &InfoBlock<'_>, _: u32, _: u32, _: &mut [u8]) -> Result<(f32, f32, f32), String> {
    Err(format!("texte non pris en charge ({}, {}, {}, {})", b.title, b.artist, b.badge, b.centered))
}
