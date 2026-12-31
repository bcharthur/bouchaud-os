//! Le dessin du bureau : des pixels dans un tampon, et rien d'autre.
//!
//! Le noyau et `/bin/bureau` emploient ce meme fichier. L'ecran, lui, reste au pilote
//! (`super` : le tampon et sa taille).

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::{back, font, height, pixels, width};

// Index de palette (API stable). Les valeurs RGB associees sont dans PALETTE.
pub const C_BLACK: u8 = 0;
pub const C_WHITE: u8 = 1;
pub const C_GRAY: u8 = 2;
pub const C_DKGRAY: u8 = 3;
pub const C_BLUE: u8 = 4;
pub const C_DKBLUE: u8 = 5;
pub const C_GREEN: u8 = 6;
pub const C_RED: u8 = 7;
pub const C_CYAN: u8 = 8;
pub const C_YELLOW: u8 = 9;
pub const C_DESKTOP: u8 = 10; // fond du bureau
pub const C_TITLE: u8 = 11;   // barre de titre

/// Palette index -> couleur XRGB8888 (truecolor 24 bits effectifs).
const PALETTE: [u32; 16] = [
    0x0000_0000, // 0 noir
    0x00F0_F0F0, // 1 blanc doux
    0x00B0_B0B0, // 2 gris
    0x0050_5058, // 3 gris fonce
    0x002D_7DD2, // 4 bleu
    0x0014_2138, // 5 bleu fonce
    0x0036_B37A, // 6 vert
    0x00E0_5A5A, // 7 rouge
    0x004F_C3D9, // 8 cyan
    0x00F2_C744, // 9 jaune
    0x001B_2A4A, // 10 fond bureau (bleu nuit)
    0x002C_4373, // 11 barre de titre
    0x0040_3010, // 12 (libre)
    0x000A_4030, // 13 (libre)
    0x0070_7078, // 14 (libre)
    0x0030_3038, // 15 (libre)
];

#[inline]
pub(super) fn rgb(index: u8) -> u32 {
    PALETTE[(index as usize) & 0x0f]
}

pub fn clear(color: u8) {
    let c = rgb(color);
    for p in back().iter_mut() { *p = c; }
}

/// Voie palette 16 couleurs : console de demarrage et affichage de secours.
///
/// Volontairement HORS de la decoupe (`BOUCHAUD_GUI_CLIP_V1`). C'est par ici
/// que passe ce qui doit s'afficher quand plus rien d'autre ne marche -- une
/// panique, un message de demarrage. Le decouper reviendrait a pouvoir masquer
/// exactement le message qu'on a besoin de lire.
#[inline]
pub fn pixel(x: usize, y: usize, color: u8) {
    if x < width() && y < height() {
        back()[y * width() + x] = rgb(color);
    }
}

pub fn fill_rect(x: usize, y: usize, w: usize, h: usize, color: u8) {
    let c = rgb(color);
    let buf = back();
    if buf.is_empty() { return; }
    let x1 = (x + w).min(width());
    let y1 = (y + h).min(height());
    let mut yy = y;
    while yy < y1 {
        let row = yy * width();
        let mut xx = x;
        while xx < x1 { buf[row + xx] = c; xx += 1; }
        yy += 1;
    }
}

pub fn rect(x: usize, y: usize, w: usize, h: usize, color: u8) {
    if w == 0 || h == 0 { return; }
    fill_rect(x, y, w, 1, color);
    fill_rect(x, y + h - 1, w, 1, color);
    fill_rect(x, y, 1, h, color);
    fill_rect(x + w - 1, y, 1, h, color);
}

// --- Texte bitmap 8×8 (zéro allocation, zéro tas) ---------------------------

fn draw_char_bmp(x: usize, y: usize, c: u8, color: u8) {
    let glyph = font::glyph(c);
    for (row, bits) in glyph.iter().enumerate() {
        for col in 0..8 {
            if bits & (1 << col) != 0 { pixel(x + col, y + row, color); }
        }
    }
}

/// Dessine `s` en police bitmap 8×8, couleur de palette (zéro alloc).
pub fn draw_text(x: usize, y: usize, s: &str, color: u8) {
    for (i, ch) in s.chars().enumerate() {
        draw_char_bmp(x + i * 8, y, ch as u8, color);
    }
}

/// Police bitmap agrandie `scale` fois, couleur de palette.
pub fn draw_text_scaled(x: usize, y: usize, s: &str, color: u8, scale: usize) {
    let sc = scale.max(1);
    let fg = rgb(color);
    for (i, ch) in s.chars().enumerate() {
        let glyph = font::glyph(ch as u8);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..8usize {
                if bits & (1 << col) != 0 {
                    for dy in 0..sc { for dx in 0..sc {
                        pixel_rgb(x + i*8*sc + col*sc + dx, y + row*sc + dy, fg);
                    }}
                }
            }
        }
    }
}

/// Police bitmap `scale` fois, couleur RGB 24 bits directe.
pub fn draw_text_rgb(x: usize, y: usize, s: &str, rgb_color: u32, scale: usize) {
    let sc = scale.max(1);
    for (i, ch) in s.chars().enumerate() {
        let glyph = font::glyph(ch as u8);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..8usize {
                if bits & (1 << col) != 0 {
                    for dy in 0..sc { for dx in 0..sc {
                        pixel_rgb(x + i*8*sc + col*sc + dx, y + row*sc + dy, rgb_color);
                    }}
                }
            }
        }
    }
}

/// Dessine `s` en mode **proportionnel** via le rasterizer TTF from-scratch
/// (Selawik, repli DejaVu Sans, antialiasé). Repli bitmap si indisponible.
/// Retourne la position X finale.
pub fn draw_text_prop(x: usize, y: usize, s: &str, rgb_color: u32, px: f32, bold: bool) -> usize {
    use crate::gui::font as ftf;
    // Les polices sont embarquees et possedent deux rasteriseurs
    // anticreneles. Ne jamais substituer silencieusement la police bitmap :
    // un echec total doit rester visible dans les diagnostics, pas degrader
    // l'interface en glyphes 8x8.
    let _ = ftf::draw_text(x as i32, y as i32, s, rgb_color, px as i32, bold);
    x + ftf::text_width(s, px as i32, bold) as usize
}

/// Largeur en pixels d'une chaîne proportionnelle (sans dessin).
pub fn text_width(s: &str, px: f32, bold: bool) -> usize {
    crate::gui::font::text_width(s, px as i32, bold) as usize
}


/// Les boucles de pixels peuvent-elles employer AVX2 ? (`atelier::fond::avx2`)
pub fn regle_avx2(oui: bool) { pixels::AVX2.store(oui, Ordering::Relaxed); }

/// Remplit une ligne du tampon (BOUCHAUD_GFX_REMPLISSAGE_STOS_V1).
///
/// Au-dela de quelques pixels, `rep stosq` ecrit le motif `rgb:rgb` par mots
/// de 64 bits : deux pixels par iteration sous QEMU TCG, des lignes de cache
/// entieres sur le materiel. En dessous, son cout de demarrage domine et la
/// boucle ordinaire reste meilleure. Voir `pixels.rs`.
#[inline]
fn remplit(ligne: &mut [u32], rgb: u32) {
    const SEUIL_STOS: usize = 16;
    let n = ligne.len();
    if n < SEUIL_STOS {
        ligne.fill(rgb);
        return;
    }
    let mut debut = 0usize;
    if (ligne.as_ptr() as usize) & 7 != 0 {
        ligne[0] = rgb;
        debut = 1;
    }
    let paires = (n - debut) / 2;
    let motif = ((rgb as u64) << 32) | rgb as u64;
    // SAFETY : `debut + 2 * paires <= n` ; la destination est alignee sur 8
    // et entierement dans `ligne`. L'ABI garantit DF = 0 a l'entree d'un bloc
    // `asm!` : `rep stosq` avance.
    unsafe {
        core::arch::asm!("rep stosq",
            inout("rcx") paires => _,
            inout("rdi") ligne.as_mut_ptr().add(debut) => _,
            in("rax") motif,
            options(nostack, preserves_flags));
    }
    if debut + 2 * paires < n {
        ligne[n - 1] = rgb;
    }
}

// --- Primitives truecolor (RGB direct, 0x00RRGGBB) --------------------------
// Utilisees par le moteur de rendu web (couleurs CSS + images) ; le framebuffer
// est deja 32 bits, donc on ecrit la valeur RGB telle quelle.

// BOUCHAUD_GUI_CLIP_V1
//
// Rectangle de decoupe du backbuffer.
//
// # Le probleme qu'il resout
//
// Le compositeur bornait deja la COPIE finale vers l'ecran (`present_rect`),
// mais pas le DESSIN. `draw_wallpaper` repeignait un degrade plein ecran ligne
// par ligne a chaque trame -- 921 600 ecritures a 1280x720 -- meme quand seul
// un curseur de 14x22 avait bouge. Les icones, la barre, les cadres et tout le
// texte suivaient.
//
// Plutot qu'un parametre de region a chaque widget -- « une foret de conditions
// specifiques » -- la decoupe vit au seul endroit par ou passent tous les
// pixels : les quatre ecrivains ci-dessous. Aucun widget ne change, et aucun ne
// peut l'oublier.
//
// # Pourquoi c'est sur
//
// Le backbuffer persiste d'une trame a l'autre. Ne pas dessiner hors de la
// decoupe n'est donc correct que si l'on ne PRESENTE jamais hors d'elle. Le
// compositeur pose la decoupe egale au rectangle qu'il va presenter, ce qui
// tient l'invariant par construction : ce qui n'est pas dessine n'est pas
// copie, et ce qui est copie vient d'etre dessine.
static CLIP_X0: AtomicUsize = AtomicUsize::new(0);
static CLIP_Y0: AtomicUsize = AtomicUsize::new(0);
static CLIP_X1: AtomicUsize = AtomicUsize::new(0);
static CLIP_Y1: AtomicUsize = AtomicUsize::new(0);
static PIXELS_DESSINES: AtomicU64 = AtomicU64::new(0);

// BOUCHAUD_GFX_TEXTE_SEGMENT_V1
//
// Pixels de TEXTE melanges dans le backbuffer. Comptes a part, et non ajoutes
// a `PIXELS_DESSINES`, pour que les releves d'avant et d'apres restent
// comparables : le texte n'a jamais ete compte, il l'est desormais, et
// confondre les deux ferait passer une mesure nouvelle pour une regression.
//
// C'est la mesure qui manquait. Le rendu du texte etait le seul chemin de
// dessin invisible aux metriques, et c'est precisement la que le compositeur
// depensait le plus par rectangle de degat.
static PIXELS_TEXTE: AtomicU64 = AtomicU64::new(0);

/// Borne le dessin a ce rectangle jusqu'au prochain [`reset_clip`].
pub fn set_clip(x: usize, y: usize, w: usize, h: usize) {
    CLIP_X0.store(x.min(width()), Ordering::Relaxed);
    CLIP_Y0.store(y.min(height()), Ordering::Relaxed);
    CLIP_X1.store((x + w).min(width()), Ordering::Relaxed);
    CLIP_Y1.store((y + h).min(height()), Ordering::Relaxed);
}

/// Rend le dessin a l'ecran entier.
pub fn reset_clip() {
    CLIP_X0.store(0, Ordering::Relaxed);
    CLIP_Y0.store(0, Ordering::Relaxed);
    CLIP_X1.store(width(), Ordering::Relaxed);
    CLIP_Y1.store(height(), Ordering::Relaxed);
}

#[inline]
fn clip() -> (usize, usize, usize, usize) {
    (
        CLIP_X0.load(Ordering::Relaxed),
        CLIP_Y0.load(Ordering::Relaxed),
        CLIP_X1.load(Ordering::Relaxed),
        CLIP_Y1.load(Ordering::Relaxed),
    )
}

#[inline]
fn dans_clip(x: usize, y: usize) -> bool {
    let (x0, y0, x1, y1) = clip();
    x >= x0 && x < x1 && y >= y0 && y < y1
}

/// Intersection de deux rectangles en bornes `(x0, y0, x1, y1)` exclusives.
///
/// Extraite pour etre exercee sur l'hote : une intersection fausse ne produit
/// aucune erreur, seulement des pixels au mauvais endroit -- et quelques
/// pixels de decalage ne se voient pas dans un journal.
///
/// Rend un rectangle VIDE (x1 <= x0 ou y1 <= y0) quand les deux sont
/// disjoints ; l'appelant sort alors sans rien parcourir.
pub fn intersection(
    a: (usize, usize, usize, usize),
    b: (usize, usize, usize, usize),
) -> (usize, usize, usize, usize) {
    (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))
}

/// Rectangle de decoupe courant, en bornes exclusives `(x0, y0, x1, y1)`.
///
/// Pour les rares appelants qui copient par lignes entieres et ne peuvent pas
/// passer par les primitives ci-dessus -- la recopie d'une surface cliente.
pub fn clip_rect() -> (usize, usize, usize, usize) {
    clip()
}

// BOUCHAUD_GFX_CULLING_AMONT_V1
//
// La trame va-t-elle presenter un seul pixel de ce rectangle ?
//
// # Pourquoi un predicat, alors que la decoupe rejette deja
//
// Parce que la decoupe rejette les PIXELS, pas le TRAVAIL qui les produit.
//
// Le compositeur dessine une fois par rectangle de degat. `apps::draw_app`
// etait donc rappele pour chacun -- y compris pour un degat qui ne touche que
// la barre de titre. L'explorateur de fichiers y parcourt le RAMFS pour
// compter ses entrees et alloue une chaine par ligne ; le moniteur systeme y
// lit l'horloge temps reel par ports d'E/S, les statistiques du tas et le
// nombre de processus. Tout cela pour des pixels que la decoupe jetait.
//
// Sous TCG et sous le gros verrou du noyau, ce n'est pas un detail : ce sont
// des acces materiel et des prises de verrou faits plusieurs fois par trame
// pour rien.
//
// Un appelant qui l'oublie ne dessine pas faux -- la decoupe est toujours la.
// Il paie seulement ce qu'il aurait pu ne pas payer.
pub fn decoupe_touche(x: usize, y: usize, w: usize, h: usize) -> bool {
    if w == 0 || h == 0 { return false }
    let (x0, y0, x1, y1) = intersection(
        clip(),
        (x, y, x.saturating_add(w), y.saturating_add(h)),
    );
    x1 > x0 && y1 > y0
}

/// Compte des pixels ecrits par un chemin qui n'utilise pas les primitives.
pub fn note_pixels_dessines(nombre: u64) {
    PIXELS_DESSINES.fetch_add(nombre, Ordering::Relaxed);
}

/// Pixels de texte melanges dans le backbuffer depuis le demarrage.
pub fn pixels_texte() -> u64 {
    PIXELS_TEXTE.load(Ordering::Relaxed)
}

/// Pixels reellement ecrits dans le backbuffer depuis le demarrage.
///
/// C'est la mesure qui distingue « on copie moins » de « on dessine moins ».
/// La premiere etait deja vraie avant la decoupe ; seule la seconde compte
/// pour le temps passe.
pub fn pixels_dessines() -> u64 {
    PIXELS_DESSINES.load(Ordering::Relaxed)
}

#[inline]
pub fn pixel_rgb(x: usize, y: usize, rgb: u32) {
    if dans_clip(x, y) {
        back()[y * width() + x] = rgb;
        PIXELS_DESSINES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Tranche mutable d'une ligne du backbuffer, bornee a l'ecran.
///
/// C'est le chemin par lequel le compositeur ecrit la surface d'un client :
/// les pixels vont des frames partagees au double-tampon du bureau par un
/// `copy_from_slice`, sans passer par un tampon intermediaire ni par un test de
/// bornes par pixel. Rend une tranche vide si la ligne tombe hors de l'ecran,
/// ce qui laisse l'appelant ecrire `if dst.is_empty() { continue }` plutot que
/// de refaire le rognage de son cote.
pub fn ligne_mut(x: usize, y: usize, n: usize) -> &'static mut [u32] {
    if y >= height() || x >= width() {
        return &mut [];
    }
    let n = n.min(width() - x);
    let buf = back();
    if buf.is_empty() {
        return &mut [];
    }
    let debut = y * width() + x;
    &mut buf[debut..debut + n]
}

/// Lit la couleur RGB du pixel (x,y) dans le backbuffer.
pub fn get_pixel_rgb(x: usize, y: usize) -> u32 {
    if x < width() && y < height() {
        let b = back();
        if !b.is_empty() { b[y * width() + x] } else { 0 }
    } else { 0 }
}

/// Melange `rgb` sur le pixel (x,y) selon une couverture `alpha` (0..=255).
/// Lit le pixel de fond et compose : sert au rendu de police antialiasee.
pub fn blend_rgb(x: usize, y: usize, rgb: u32, alpha: u8) {
    if alpha == 0 || !dans_clip(x, y) { return; }
    let buf = back();
    if buf.is_empty() { return; }
    let idx = y * width() + x;
    // `alpha` est un u8 : `>= 255` ne peut valoir que `== 255`. Clippy le
    // refuse a juste titre -- une comparaison dont un cote est toujours faux
    // se lit comme une borne, alors que c'est une egalite.
    melange_pixel(buf, idx, rgb, alpha);
}

// BOUCHAUD_GFX_TEXTE_SEGMENT_V1
//
// Melange une SUITE de pixels d'un glyphe sur une ligne, decoupe comprise.
//
// `blend_rgb` relit la decoupe -- quatre chargements atomiques -- a chaque
// pixel. Un glyphe de 9x12 en coutait donc 432 rien que pour decider de ne pas
// dessiner. Ici la decoupe est evaluee UNE fois pour la ligne, et le writer
// reste le seul endroit qui l'applique : `BOUCHAUD_GUI_CLIP_V1` tient.
//
// `couverture[i]` est l'alpha du pixel `x + i`. Zero ne touche rien.
pub fn blend_span(x: usize, y: usize, rgb: u32, couverture: &[u8], gras: bool) {
    if couverture.is_empty() { return; }
    let buf = back();
    if buf.is_empty() { return; }
    let (cx0, cy0, cx1, cy1) = clip();
    if y < cy0 || y >= cy1 { return; }
    let row = y * width();
    let mut ecrits = 0u64;
    for (index, &alpha) in couverture.iter().enumerate() {
        if alpha == 0 { continue }
        let px = x + index;
        // Le gras redouble chaque pixel vers la droite ; les deux passent par
        // la meme decoupe.
        for px in [px, px + 1] {
            if px < cx0 || px >= cx1 { continue }
            melange_pixel(buf, row + px, rgb, alpha);
            ecrits += 1;
            if !gras { break }
        }
    }
    if ecrits != 0 { PIXELS_TEXTE.fetch_add(ecrits, Ordering::Relaxed); }
}

/// Melange une couleur uniforme sur une suite de pixels, chacun a SA
/// couverture (`alphas[i]` pour `x + i` ; 0 ne touche rien, 255 remplace).
///
/// BOUCHAUD_GFX_OMBRE_PAR_LIGNE_V1 : c'est la rampe d'une ombre douce sur les
/// bords verticaux d'une fenetre -- huit pixels voisins, huit opacites. Huit
/// appels a `blend_rect_rgb` d'un pixel relisaient chacun la decoupe et le
/// tampon ; ici une fois par ligne. Compte dans `pixels_dessines`, comme
/// `blend_rect_rgb` qu'il remplace.
pub fn melange_rampe(x: usize, y: usize, rgb: u32, alphas: &[u8]) {
    if alphas.is_empty() { return; }
    let buf = back();
    if buf.is_empty() { return; }
    let (cx0, cy0, cx1, cy1) = clip();
    if y < cy0 || y >= cy1 { return; }
    let debut = cx0.saturating_sub(x).min(alphas.len());
    let fin = cx1.saturating_sub(x).min(alphas.len());
    if fin <= debut { return; }
    let row = y * width() + x;
    let mut ecrits = 0u64;
    for (i, &alpha) in alphas[debut..fin].iter().enumerate() {
        if alpha == 0 { continue; }
        melange_pixel(buf, row + debut + i, rgb, alpha);
        ecrits += 1;
    }
    if ecrits != 0 { PIXELS_DESSINES.fetch_add(ecrits, Ordering::Relaxed); }
}

/// Melange source sur destination a l'index deja verifie.
#[inline]
fn melange_pixel(buf: &mut [u32], idx: usize, rgb: u32, alpha: u8) {
    // `alpha` est un u8 : `>= 255` ne peut valoir que `== 255`. Clippy le
    // refuse a juste titre -- une comparaison dont un cote est toujours faux
    // se lit comme une borne, alors que c'est une egalite.
    if alpha == 255 { buf[idx] = rgb & 0x00ff_ffff; return; }
    // Meme resultat au bit pres que la formule a trois canaux : `pixels.rs`.
    buf[idx] = pixels::melange(buf[idx], rgb, alpha as u32);
}

// BOUCHAUD_GFX_IMAGE_SEGMENT_V1
//
// Compose une ligne d'image `0xAARRGGBB` sur le backbuffer.
//
// Meme raison d'etre que `blend_span` : la decoupe est evaluee UNE fois pour la
// ligne au lieu d'une fois par pixel. Une icone de 56x56 coutait sinon 3 136
// appels a `blend_rgb`, chacun relisant quatre atomiques -- pour une image que
// le compositeur repeint a chaque degat qui la touche.
//
// L'alpha n'est PAS premultiplie : c'est ce que rend `atelier::assets::ouvre`, et le
// melange se fait ici.
pub fn blit_argb_span(x: usize, y: usize, ligne: &[u32]) {
    if ligne.is_empty() { return }
    let buf = back();
    if buf.is_empty() { return }
    let (cx0, cy0, cx1, cy1) = clip();
    if y < cy0 || y >= cy1 { return }
    // Bornes de colonnes, une fois pour toute la ligne.
    let debut = cx0.saturating_sub(x).min(ligne.len());
    let fin = cx1.saturating_sub(x).min(ligne.len());
    if fin <= debut { return }
    let base = y * width() + x;
    let ecrits = pixels::melange_image(&mut buf[base + debut..base + fin], &ligne[debut..fin]);
    if ecrits != 0 { PIXELS_DESSINES.fetch_add(ecrits, Ordering::Relaxed); }
}

/// Melange une COULEUR UNIFORME sur un segment horizontal, a couverture fixe.
///
/// BOUCHAUD_C12_MELANGE_PAR_SEGMENT_V1
///
/// `blend_rgb` melange un pixel et refait sa decoupe a chaque appel. L'anti-
/// crenelage des formes arrondies produit au contraire des SEGMENTS de
/// couverture constante -- la frange d'un coin est une poignee de courses, pas
/// une nuee de pixels isoles. Les traiter un par un rendrait au rasteriseur le
/// cout que son architecture par segments existe pour supprimer.
///
/// Ici la decoupe est faite UNE fois pour le segment, puis la boucle ne fait
/// plus que du melange. Une couverture pleine retombe sur `fill_rect_rgb`, donc
/// l'interieur des formes ne paie rien.
pub fn blend_rect_rgb(x: usize, y: usize, w: usize, rgb: u32, alpha: u8) {
    if alpha == 0 || w == 0 { return; }
    if alpha == 255 { fill_rect_rgb(x, y, w, 1, rgb); return; }
    let buf = back();
    if buf.is_empty() { return; }
    let (cx0, cy0, cx1, cy1) = clip();
    if y < cy0 || y >= cy1 { return; }
    let x0 = x.max(cx0);
    let x1 = (x + w).min(cx1);
    if x1 <= x0 { return; }
    let row = y * width();
    // Une tranche, une verification de bornes, et la part de la source
    // calculee une fois : `pixels::melange_ligne`.
    pixels::melange_ligne(&mut buf[row + x0..row + x1], rgb & 0x00ff_ffff, alpha as u32);
    note_pixels_dessines((x1 - x0) as u64);
}

pub fn fill_rect_rgb(x: usize, y: usize, w: usize, h: usize, rgb: u32) {
    let buf = back();
    if buf.is_empty() { return; }
    let (cx0, cy0, cx1, cy1) = clip();
    // L'intersection est faite UNE fois, pas par pixel : un remplissage
    // entierement hors decoupe sort sans avoir rien parcouru, et c'est
    // exactement le cas du fond d'ecran quand seul un curseur a bouge.
    let x0 = x.max(cx0);
    let y0 = y.max(cy0);
    let x1 = (x + w).min(cx1);
    let y1 = (y + h).min(cy1);
    if x1 <= x0 || y1 <= y0 { return; }
    // BOUCHAUD_GFX_REMPLISSAGE_TRANCHE_V1
    //
    // `buf[row + xx] = rgb` dans une boucle indexee, c'est une verification de
    // bornes par pixel. `fill` sur une tranche donne au compilateur ce qu'il
    // lui faut pour emettre un remplissage memoire vectorise : une seule
    // verification de bornes pour toute la ligne.
    //
    // Le fond d'ecran, les barres et desormais chaque segment de la forme des
    // fenetres passent par ici. Sur un remplissage plein ecran, cela fait 720
    // verifications de bornes au lieu de 921 600 -- et sous TCG, ou chaque
    // instruction est traduite, la boucle serree compte autant que le nombre
    // de pixels.
    let mut yy = y0;
    while yy < y1 {
        let row = yy * width();
        remplit(&mut buf[row + x0..row + x1], rgb);
        yy += 1;
    }
    PIXELS_DESSINES.fetch_add(((x1 - x0) * (y1 - y0)) as u64, Ordering::Relaxed);
}

/// Copie un bloc d'image RGB (`pix` de `iw`x`ih`) a la position (x,y), borne
/// a la zone (clip_x,clip_y,clip_w,clip_h). Pixels hors zone ignores.
pub fn blit_rgb(x: usize, y: usize, iw: usize, ih: usize, pix: &[u32],
                clip_x: usize, clip_y: usize, clip_w: usize, clip_h: usize) {
    let buf = back();
    if buf.is_empty() { return; }
    // La decoupe demandee par l'appelant ET celle de la trame : la plus
    // restrictive des deux gagne, sans quoi un widget pourrait dessiner hors
    // de la region que le compositeur va presenter.
    //
    // BOUCHAUD_GUI_CLIP_V2 : les bornes DROITES se calculent depuis les bornes
    // gauches D'ORIGINE. La version precedente faisait :
    //
    //     clip_x = max(clip_x, gx0)
    //     cx1    = min(clip_x + clip_w, gx1)   // <- clip_x deja deplace
    //
    // ce qui DECALE la fenetre vers la droite au lieu de l'intersecter : une
    // decoupe [10, 20) recadree par un global commencant a 15 devenait
    // [15, 25) et non [15, 20). Le rectangle gagnait a droite ce qu'il perdait
    // a gauche. Les ecritures restaient dans l'ecran -- `gx1` est borne par
    // `width()` -- donc ce n'etait pas une faute memoire, mais un widget pouvait
    // peindre cinq pixels hors de la zone qu'il avait demandee.
    let (gx0, gy0, gx1, gy1) = clip();
    let origine_x1 = clip_x.saturating_add(clip_w);
    let origine_y1 = clip_y.saturating_add(clip_h);
    let clip_x = clip_x.max(gx0);
    let clip_y = clip_y.max(gy0);
    let cx1 = origine_x1.min(gx1);
    let cy1 = origine_y1.min(gy1);
    for row in 0..ih {
        let py = match y.checked_add(row) {
            Some(v) => v,
            None => continue,
        };
        if py < clip_y || py >= cy1 { continue; }
        let base = match row.checked_mul(iw) {
            Some(v) => v,
            None => continue,
        };
        for col in 0..iw {
            let px = match x.checked_add(col) {
                Some(v) => v,
                None => continue,
            };
            if px < clip_x || px >= cx1 { continue; }
            if base + col < pix.len() {
                buf[py * width() + px] = pix[base + col];
            }
        }
    }
}
