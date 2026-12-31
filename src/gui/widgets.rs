//! Widgets de rendu du bureau : fenetres, barre des taches, menu, curseur.

use crate::gui::apps;
use crate::gui::framebuffer as fb;
use crate::gui::window::{
    self, icon_rect, menu_rect, App, Win,
    BAR_H, ICONS, MENU, MENU_HEADER_H, MENU_ITEM_H, TITLE_H,
};
use crate::arch::x86_64::{rtc, smp};
use crate::kernel::timer;
use crate::fs::ramfs;
use alloc::format;
use alloc::string::String;

// ─── Utilitaires couleur ───────────────────────────────────────────────────

fn lerp_color(c1: u32, c2: u32, t: usize, max: usize) -> u32 {
    let m = max.max(1) as i32;
    let t = t as i32;
    let ch = |shift: u32| -> u32 {
        let a = ((c1 >> shift) & 0xff) as i32;
        let b = ((c2 >> shift) & 0xff) as i32;
        ((a + (b - a) * t / m).clamp(0, 255)) as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

fn draw_circle(cx: usize, cy: usize, r: i32, color: u32) {
    for dy in -r..=r {
        for dx in -r..=r {
            if dx*dx + dy*dy <= r*r {
                let px = cx as i32 + dx;
                let py = cy as i32 + dy;
                if px >= 0 && py >= 0 && (px as usize) < fb::width() && (py as usize) < fb::height() {
                    fb::pixel_rgb(px as usize, py as usize, color);
                }
            }
        }
    }
}

fn draw_circle_highlight(cx: usize, cy: usize, r: i32, base: u32) {
    draw_circle(cx, cy, r, base);
    // Top highlight arc
    for dx in -(r-1)..=(r-1) {
        let dy = -r + 1;
        let px = cx as i32 + dx; let py = cy as i32 + dy;
        if px >= 0 && py >= 0 && (px as usize) < fb::width() && (py as usize) < fb::height() {
            fb::pixel_rgb(px as usize, py as usize, lerp_color(base, 0xffffff, 60, 100));
        }
    }
}

// ─── Bureau ────────────────────────────────────────────────────────────────

/// Dessine le fond du bureau, la barre du haut et toutes les fenetres visibles.
// BOUCHAUD_GUI_SCENE_CULLING_V1
//
// `draw_desktop` dessinait la scene entiere en un bloc. Le compositeur ne
// pouvait donc rien eviter : meme pour un rectangle de curseur de 16x16, il
// payait la lecture de l'horloge RTC, deux formatages de chaine et trois
// rasterisations TrueType de la barre du haut.
//
// Les morceaux sont desormais separes et adressables un par un. C'est
// `gui::scene` qui decide lesquels appeler, a partir de leurs bornes.
//
// La fonction d'origine reste, pour les appelants qui veulent tout : elle
// n'est plus utilisee par la boucle de composition.

/// Filigrane « Bouchaud OS », en bas au centre.
/// Texte du filigrane du bureau.
const FILIGRANE: &str = "Bouchaud OS";

/// Corps du filigrane, en pixels (BOUCHAUD_ATELIER_MARQUE_V1).
const FILIGRANE_CORPS: f32 = crate::gui::atelier::jetons::CORPS_MARQUE;

/// Sous-titre de la marque : le nom de l'edition.
const SOUS_MARQUE: &str = "Atelier";

/// Hauteur reservee a la marque : titre, sous-titre, jambages et debord
/// d'antialiassage.
const FILIGRANE_HAUTEUR: usize = 84;

// BOUCHAUD_GUI_FILIGRANE_VECTORIEL_V1
//
// Le filigrane etait peint par `draw_text_rgb(.., scale = 2)`, c'est-a-dire la
// police BITMAP 8x8 du noyau, agrandie deux fois : des marches d'escalier a
// chaque diagonale, alors que le bureau dispose d'une DejaVu vectorielle
// antialiasee -- celle qui sert deja aux titres de fenetres et aux libelles.
//
// Le rectangle du calque ne peut plus etre une constante : la largeur d'un mot
// en police proportionnelle ne se devine pas. Il est MESURE, avec une marge
// pour l'antialiassage, et `draw_filigrane` part exactement du meme point.
fn filigrane_origine() -> (usize, usize) {
    let largeur = fb::text_width(FILIGRANE, FILIGRANE_CORPS, true);
    (
        (fb::width() / 2).saturating_sub(largeur / 2),
        // Au tiers haut du ciel, comme la maquette Atelier : la marque se pose
        // sur le paysage, elle ne flotte pas au-dessus du dock.
        fb::height() * 30 / 100,
    )
}

// BOUCHAUD_ATELIER_SANS_CROISSANT_V1 (10/11) : la marque est le NOM seul,
// sans le croissant -- ni au centre du bureau, ni dans la barre du haut.
pub(crate) fn draw_filigrane() {
    let (x, y) = filigrane_origine();
    let blanc = crate::gui::atelier::jetons::ENCRE_SUR_FOND;
    // Une ombre d'un pixel, tres diffuse, detache le blanc du ciel clair.
    fb::draw_text_prop(x + 1, y + 2, FILIGRANE, 0x8a87b8, FILIGRANE_CORPS, true);
    fb::draw_text_prop(x, y, FILIGRANE, blanc, FILIGRANE_CORPS, true);
    let corps = crate::gui::atelier::jetons::CORPS_SOUS_MARQUE;
    let largeur = fb::text_width(SOUS_MARQUE, corps, false);
    let sx = (fb::width() / 2).saturating_sub(largeur / 2);
    let sy = y + FILIGRANE_CORPS as usize + 10;
    fb::draw_text_prop(sx + 1, sy + 1, SOUS_MARQUE, 0x8a87b8, corps, false);
    fb::draw_text_prop(sx, sy, SOUS_MARQUE, blanc, corps, false);
}

/// Bornes du filigrane. Volontairement large : un calque qui deborde ses
/// bornes laisserait des trainees, l'inverse ne coute qu'un peu de travail.
pub(crate) fn filigrane_rect() -> (usize, usize, usize, usize) {
    let (x, y) = filigrane_origine();
    let largeur = fb::text_width(FILIGRANE, FILIGRANE_CORPS, true);
    // Marge : `draw_text_prop` pose les glyphes a partir de `x`, mais un `B`
    // peut deborder d'un pixel a gauche et l'antialiassage d'un autre.
    (x.saturating_sub(4), y.saturating_sub(4), largeur + 8, FILIGRANE_HAUTEUR + 4)
}

// BOUCHAUD_ATELIER2_WIDGET_V1
//
// Un widget de bureau : l'heure et la date, sur une plaque de verre floute.
// Il ne change qu'a la minute : il respecte la politique de repos du bureau
// (aucune recomposition tant que la minute ne change pas).

/// Deux cartes carrees cote a cote : leur cote, leur ecart, la marge au bord
/// et a la barre.
const WIDGET_H: usize = 164;
const WIDGET_ECART: i32 = 12;
const WIDGET_L: usize = 2 * WIDGET_H + WIDGET_ECART as usize;
const WIDGET_MARGE: usize = 24;
const MOIS_LONGS: [&str; 12] = ["JANVIER", "F\u{c9}VRIER", "MARS", "AVRIL", "MAI", "JUIN",
    "JUILLET", "AO\u{db}T", "SEPTEMBRE", "OCTOBRE", "NOVEMBRE", "D\u{c9}CEMBRE"];

/// Bornes du widget : peintre, calque et degats, une seule definition. Elles
/// majorent ce qu'il peint, ombre comprise.
pub(crate) fn widget_rect() -> (usize, usize, usize, usize) {
    if crate::gui::atelier::reglages::choix().widgets == [false; 3] { return (0, 0, 0, 0); }
    if crate::gui::visuels_widgets::prets() {
        use crate::gui::visuels_widgets::{HAUTEUR, LARGEUR};
        return (fb::width().saturating_sub(LARGEUR + WIDGET_MARGE), BAR_H + WIDGET_MARGE, LARGEUR, HAUTEUR);
    }
    let x = fb::width().saturating_sub(WIDGET_L + WIDGET_MARGE);
    (x.saturating_sub(10), BAR_H + WIDGET_MARGE - 2, WIDGET_L + 20, WIDGET_H + 20)
}

/// Une zone par widget, pour qu'ils arrivent l'un apres l'autre.
pub(crate) fn zones_widgets() -> alloc::vec::Vec<(i32, i32, i32, i32)> {
    let (x, y, l, h) = widget_rect();
    if l == 0 { return alloc::vec::Vec::new(); }
    if crate::gui::visuels_widgets::prets() {
        return crate::gui::visuels_widgets::cartes(x as i32, y as i32).iter().filter(|c| c.height != 0)
            .map(|c| (c.x, c.y, c.width as i32, c.height as i32)).collect();
    }
    let moitie = l as i32 / 2;
    alloc::vec![(x as i32, y as i32, moitie, h as i32), (x as i32 + moitie, y as i32, l as i32 - moitie, h as i32)]
}

/// BOUCHAUD_VISUELS_WIDGETS_V1 : les deux petits widgets du bureau BouchaudVisuels
/// (`shell/src/widgets.rs`) -- horloge a aiguilles et calendrier du mois, a
/// l'heure et a la date reelles de la machine.
pub(crate) fn draw_widget() {
    use crate::gui::atelier::matiere;
    use crate::gui::windowing::Rect;
    if widget_rect().2 == 0 { return; }
    if crate::gui::visuels_widgets::prets() {
        let (x, y, _, _) = widget_rect();
        crate::gui::visuels_widgets::dessine(x, y);
        return;
    }
    let dt = rtc::maintenant_lisse();
    let x = fb::width().saturating_sub(WIDGET_L + WIDGET_MARGE) as i32;
    let y = (BAR_H + WIDGET_MARGE) as i32;
    let cote = WIDGET_H as i32;
    // Sans le programme des widgets : l'horloge suit les deux autres cartes.
    let [controle, calendrier, machine] = crate::gui::atelier::reglages::choix().widgets;
    for (k, _) in [(0, controle || machine), (1, calendrier)].into_iter().filter(|(_, montree)| *montree) {
        let carte = Rect::new(x + k * (cote + WIDGET_ECART), y, cote as u32, cote as u32);
        matiere::ombre_douce(carte, 26, 8, crate::gui::atelier::reglages::palette().ombre_flottant);
        matiere::plaque_dock(carte, 26);
    }
    if controle || machine { draw_horloge(x, y, cote, &dt); }
    if calendrier { draw_calendrier(x, y, cote, &dt); }
}

/// Horloge : cadran sombre, douze chiffres, aiguilles.
fn draw_horloge(x: i32, y: i32, cote: i32, dt: &rtc::DateTime) {
    let (cx, cy) = (x + cote / 2, y + cote / 2);
    let r = cote / 2 - 10;
    disque_lisse(cx, cy, r, 0, 0x141416, 235);
    const CHIFFRES: [(&str, i32, i32); 12] = [
        ("12", 0, -1000), ("1", 500, -866), ("2", 866, -500), ("3", 1000, 0),
        ("4", 866, 500), ("5", 500, 866), ("6", 0, 1000), ("7", -500, 866),
        ("8", -866, 500), ("9", -1000, 0), ("10", -866, -500), ("11", -500, -866)];
    for (texte, ux, uy) in CHIFFRES {
        let rr = r - 13;
        let w = fb::text_width(texte, 14.0, true) as i32;
        fb::draw_text_prop((cx + ux * rr / 1000 - w / 2).max(0) as usize,
            (cy + uy * rr / 1000 - 8).max(0) as usize, texte, 0xffffff, 14.0, true);
    }
    // Direction d'une aiguille en soixantiemes de tour, en milliemes.
    let direction = |soixantieme: u32| -> (i32, i32) {
        const SINUS: [i32; 16] = [0, 105, 208, 309, 407, 500, 588, 669, 743, 809, 866, 914,
            951, 978, 995, 1000];
        let s = (soixantieme % 60) as usize;
        let sin = |a: usize| -> i32 {
            let a = a % 60;
            match a {
                0..=15 => SINUS[a],
                16..=30 => SINUS[30 - a],
                31..=45 => -SINUS[a - 30],
                _ => -SINUS[60 - a],
            }
        };
        (sin(s), -sin(s + 15))
    };
    let aiguille = |dir: (i32, i32), longueur: i32, rayon: i32, couleur: u32| {
        for pas in 0..=longueur {
            disque_lisse(cx + dir.0 * pas / 1000, cy + dir.1 * pas / 1000, rayon, 0, couleur, 255);
        }
    };
    let heures = (dt.hour as u32 % 12) * 5 + dt.minute as u32 / 12;
    aiguille(direction(heures), r * 52 / 100, 3, 0xffffff);
    aiguille(direction(dt.minute as u32), r * 78 / 100, 2, 0xffffff);
    disque_lisse(cx, cy, 4, 0, 0xff9f0a, 255);
}

/// Calendrier : mois et jour a l'accent, sur le verre de l'apparence.
fn draw_calendrier(x: i32, y: i32, cote: i32, dt: &rtc::DateTime) {
    let p = crate::gui::atelier::reglages::palette();
    let gx = x + cote + WIDGET_ECART;
    let mois = MOIS_LONGS[(dt.month.clamp(1, 12) - 1) as usize];
    fb::draw_text_prop((gx + 16) as usize, (y + 12) as usize, mois, p.accent, 13.0, true);
    let pas = (cote - 24) / 7;
    for (i, lettre) in ["L", "M", "M", "J", "V", "S", "D"].iter().enumerate() {
        let w = fb::text_width(lettre, 11.0, true) as i32;
        fb::draw_text_prop((gx + 12 + i as i32 * pas + (pas - w) / 2) as usize,
            (y + 34) as usize, lettre, p.encre_tenue, 11.0, true);
    }
    // `jour_semaine` : 0 = dimanche. La grille commence le lundi.
    let premier = (jour_semaine(dt.year, dt.month, 1) + 6) % 7;
    let longueur = match dt.month {
        4 | 6 | 9 | 11 => 30,
        2 => if dt.year % 4 == 0 && (dt.year % 100 != 0 || dt.year % 400 == 0) { 29 } else { 28 },
        _ => 31,
    };
    for jour in 1..=longueur {
        let case = premier as i32 + jour as i32 - 1;
        let (col, lig) = (case % 7, case / 7);
        let (jx, jy) = (gx + 12 + col * pas + pas / 2, y + 52 + lig * 18);
        if jour == dt.day as u32 {
            disque_lisse(jx, jy + 7, 9, 0, p.accent, 255);
        }
        let texte = format!("{}", jour);
        let w = fb::text_width(&texte, 11.0, true) as i32;
        let couleur = if jour == dt.day as u32 { p.sur_accent } else if col >= 5 { p.encre_douce } else { p.encre };
        fb::draw_text_prop((jx - w / 2).max(0) as usize, jy.max(0) as usize, &texte, couleur,
            11.0, true);
    }
}

/// BOUCHAUD_ATELIER2_REGLAGES_V1 : voile de luminosite, sur toute la decoupe.
pub(crate) fn draw_voile() {
    let opacite = crate::gui::atelier::reglages::opacite_voile();
    if opacite == 0 {
        return;
    }
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    for y in cy0..cy1 {
        fb::blend_rect_rgb(cx0, y, cx1 - cx0, 0x000000, opacite);
    }
}

/// Fond d'ecran seul.
pub(crate) fn draw_fond() {
    draw_wallpaper();
}

/// Les ilots d'etat. `centre_ouvert` et le pointeur decident du voile
/// pose sur le bouton du centre de controle.
pub(crate) fn draw_barre_haute(wins: &[Win], centre_ouvert: bool, menu_barre: bool, mx: i32, my: i32) {
    draw_ilots(wins, centre_ouvert, menu_barre, mx, my);
}

/// Une icone du bureau.
pub(crate) fn draw_icone(index: usize) {
    draw_icon_at(index);
}

// BOUCHAUD_GUI_EMPREINTE_ICONE_V1
//
// CE QUE L'ICONE PEINT, par opposition a son rectangle.
//
// `icon_rect` fait 56 x 60. Le libelle, lui, est centre sur cette largeur mais
// n'y est pas contraint : `lx = (r.x + (r.w - lw) / 2).max(0)`. Des que le
// texte est plus large que l'icone — et « Calculatrice » l'est a 10 pixels —
// `lx` passe A GAUCHE de `r.x` et le texte deborde des deux cotes.
//
// Le calque annoncait `r.w + 6` et `r.h + 6`, un debord vers la droite et le
// bas seulement. Deux consequences, toutes deux visibles : un degat clippe
// exactement sur ces bornes tronque le libelle, et deplacer une icone laisse
// derriere elle les moities de texte qui sortaient des bornes.
//
// Ce que le calque annonce doit MAJORER ce qu'il peint. Cette fonction est donc
// la seule reponse a « ou une icone met-elle des pixels ? » : le carre, son
// ombre portee de 3 pixels, et le libelle avec la sienne d'un pixel.

/// Empreinte reelle de l'icone `index`, libelle compris.
pub(crate) fn empreinte_icone(index: usize) -> crate::gui::protocole::Rect {
    let r = icon_rect(index);
    let (vx, vy) = image_icone(index);
    let cote = crate::gui::icones::TAILLE_BUREAU as i32;
    let (lx, ly, lw) = libelle_icone(index);

    // L'union de TROIS choses : la cellule, l'image, et le libelle avec son
    // ombre portee d'un pixel. Le libelle est centre sur la cellule mais n'y
    // est pas contraint -- « Calculatrice » est plus large qu'elle --, donc il
    // deborde des deux cotes, et c'est ce debord que le calque doit annoncer.
    let gauche = r.x.min(vx).min(lx);
    let haut = r.y.min(vy);
    let droite = (r.x + r.w).max(vx + cote).max(lx + lw + 2);
    let bas = (r.y + r.h).max(vy + cote).max(ly + HAUTEUR_LIBELLE);

    crate::gui::protocole::Rect::neuf(
        gauche,
        haut,
        (droite - gauche).max(0) as u32,
        (bas - haut).max(0) as u32,
    )
}

/// Une fenetre, focalisee ou non.
pub(crate) fn draw_fenetre(w: &Win, focused: bool) {
    draw_window(w, focused);
}

/// Indice de la fenetre focalisee, s'il y en a une.
pub(crate) fn indice_focus(wins: &[Win]) -> Option<usize> {
    wins.iter().rposition(|w| !w.min)
}

pub(crate) fn draw_desktop(wins: &[Win]) {
    draw_fond();
    draw_filigrane();
    draw_icons();
    draw_ilots(wins, false, false, -1, -1);

    let focus = indice_focus(wins);
    for (i, w) in wins.iter().enumerate() {
        if w.min { continue; }
        draw_window(w, Some(i) == focus);
    }
}

// BOUCHAUD_GUI_COQUILLE_V1
//
// Les deux barres partagent la meme matiere que les fenetres : la surface du
// theme, un degrade a peine perceptible, un filet de bordure du cote de
// l'ecran, et du texte en DejaVu -- plus de bitmap 8x8 colle au bord.
//
// Un seul endroit decrit cette matiere, pour que la barre du haut et celle du
// bas ne puissent pas se mettre a diverger : elles se ressemblent trop dans le
// code pour qu'on remarque la difference.

/// Corps du texte des barres, en pixels.
const CORPS_BARRE: f32 = 13.0;

/// Ligne du texte dans un ilot dont le haut est a `sommet`.
fn ligne_texte_barre(sommet: usize) -> usize {
    sommet + (crate::gui::atelier::ilots::HAUTEUR as usize - CORPS_BARRE as usize) / 2 - 1
}

/// Remplit un rectangle arrondi par SEGMENTS, ANTI-CRENELE.
///
/// BOUCHAUD_C12_CHROME_SANS_MARCHE_V1
///
/// Ce remplisseur dessine les fonds arrondis du chrome -- barre d'URL, boutons,
/// onglets, pastilles. Il utilisait `spans_rounded_rect`, dont les segments
/// sont binaires : chaque coin sortait en marche d'escalier, et c'est ce que
/// l'oeil lit comme « des pixels ».
///
/// `spans_rounded_rect_aa` rend les memes segments avec leur COUVERTURE. Les
/// lignes hors des bandes de coins sortent pleines et retombent sur
/// `fill_rect_rgb` : l'interieur ne paie donc rien de plus qu'avant. Seule la
/// frange des coins est melangee, et elle ne fait que quelques courses par
/// ligne.
fn pave_arrondi(rect: crate::gui::windowing::Rect, rayon: u32, couleur: u32) {
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let decoupe = crate::gui::windowing::Rect::new(cx0 as i32, cy0 as i32,
        cx1.saturating_sub(cx0) as u32, cy1.saturating_sub(cy0) as u32);
    crate::gui::graphics::spans_rounded_rect_aa(rect, rayon, decoupe,
        |x, y, largeur, couverture| {
            fb::blend_rect_rgb(x.max(0) as usize, y.max(0) as usize,
                largeur as usize, couleur, couverture)
        });
}

const JOURS: [&str; 7] = ["Dim.", "Lun.", "Mar.", "Mer.", "Jeu.", "Ven.", "Sam."];
const MOIS: [&str; 12] = ["janv.", "f\u{e9}vr.", "mars", "avr.", "mai", "juin", "juil.",
    "ao\u{fb}t", "sept.", "oct.", "nov.", "d\u{e9}c."];

/// Jour de la semaine (0 = dimanche), algorithme de Sakamoto.
fn jour_semaine(annee: u16, mois: u8, jour: u8) -> usize {
    const T: [u16; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mois = mois.clamp(1, 12) as usize;
    let a = if mois < 3 { annee.saturating_sub(1) } else { annee } as usize;
    (a + a / 4 - a / 100 + a / 400 + T[mois - 1] as usize + jour as usize) % 7
}

/// Le titre de l'application active, pour la barre du haut : le nom de
/// l'application (« Notes », « Ladybird »), pas le titre de sa fenetre, sauf si
/// le bureau ne la connait que par lui. Sans fenetre, le systeme lui-meme.
pub(crate) fn application_active(wins: &[Win]) -> &str {
    let Some(i) = indice_focus(wins) else { return "Bouchaud OS" };
    let w = &wins[i];
    if let Some(e) = window::epingle_de(w) {
        return window::epingles().nth(e).map_or("Application", |e| e.0);
    }
    match &w.app {
        App::Doom { .. } => "DOOM",
        _ if !w.title.is_empty() => &w.title,
        _ => "Application",
    }
}

// BOUCHAUD_ILOTS_V1
//
// La barre du haut a disparu : ce qu'elle disait vit dans des ilots de verre,
// a gauche de l'ilot des applications.
//   * Processeur et Memoire : une valeur et sa jauge ;
//   * Etat : le lien, le centre de controle, la date et l'heure ;
//   * Pastille : la marque (toutes les commandes), l'application active et le
//     menu de sa fenetre, la recherche.

/// Ce que les ilots de mesure peignent.
struct Occupation {
    /// Processeur, du plus ancien au plus recent, en pour cent.
    cpu: [u8; RELEVES],
    memoire: u8,
    /// Memoire occupee, en dixiemes de Go.
    dixiemes: u32,
}
const RELEVES: usize = 24;
static OCCUPATION: crate::kernel::sync::SpinLock<Occupation> =
    crate::kernel::sync::SpinLock::new(Occupation { cpu: [0; RELEVES], memoire: 0, dixiemes: 0 });

/// Relit l'occupation ; vrai si les ilots sont a repeindre. Une machine au
/// repos garde la meme courbe plate : elle n'est pas repeinte.
pub(crate) fn releve_occupation() -> bool {
    let (_, libres, total) = crate::kernel::vmm::frame_stats();
    let (libres, total) = (libres as u64, (total as u64).max(1));
    let pris = total.saturating_sub(libres);
    let cpu = timer::cpu_load_pct().min(100) as u8;
    let (memoire, dixiemes) = ((pris * 100 / total) as u8, (pris * 4096 / 100_000_000) as u32);
    let mut o = OCCUPATION.lock();
    let change = o.cpu.iter().any(|v| *v != cpu) || o.memoire != memoire || o.dixiemes != dixiemes;
    o.cpu.copy_within(1.., 0);
    o.cpu[RELEVES - 1] = cpu;
    o.memoire = memoire;
    o.dixiemes = dixiemes;
    change
}

const ANNEAU: i32 = 22;
const LARGEUR_PASTILLE: i32 = 216;

/// Ce que chaque ilot demande, dans l'ordre de `ilots::ILOTS`.
pub(crate) fn largeurs_ilots() -> [i32; 4] {
    let bords = 2 * crate::gui::atelier::ilots::REMBOURRAGE;
    let cent = fb::text_width("100 %", CORPS_BARRE, true) as i32;
    let voulu = crate::gui::atelier::reglages::choix();
    [voulu.processeur as i32 * (bords + 16 + 7 + cent + 8 + 2 * RELEVES as i32),
        voulu.memoire as i32 * (bords + ANNEAU + 7 + cent + 6 + fb::text_width("00,0 Go", CORPS_BARRE, false) as i32),
        largeur_grappe() as i32 + bords, LARGEUR_PASTILLE]
}

fn plaque_ilot(b: &window::Rect, survole: bool) {
    let p = crate::gui::atelier::reglages::palette();
    let r = crate::gui::windowing::Rect::new(b.x, b.y, b.w as u32, b.h as u32);
    crate::gui::atelier::matiere::plaque_dock(r, r.height / 2);
    if survole {
        crate::gui::atelier::matiere::pave(r, crate::gui::atelier::matiere::rayon_verre(r.height / 2),
            p.survol, p.survol_opacite);
    }
}

/// Un anneau rempli a `pourcent`, depuis le haut, dans le sens des aiguilles.
fn anneau(cx: i32, cy: i32, r: i32, epais: i32, pourcent: i32, couleur: u32, fond: u32) {
    for dy in -r..r {
        for dx in -r..r {
            let mut dedans = 0u32;
            for sous in 0..16 {
                let (x, y) = (dx * 8 + (sous % 4) * 2 + 1, dy * 8 + (sous / 4) * 2 + 1);
                let d2 = x * x + y * y;
                dedans += (d2 <= r * r * 64 && d2 >= (r - epais) * (r - epais) * 64) as u32;
            }
            if dedans == 0 { continue; }
            // Angle approche (a quelques degres), de 0 en haut a 400 au tour.
            let (x, y) = (2 * dx + 1, 2 * dy + 1);
            let s = x.abs() + y.abs();
            let tour = match (x > 0, y < 0) {
                (true, true) => 100 * x / s,
                (true, false) => 100 + 100 * y / s,
                (false, false) => 200 + 100 * -x / s,
                (false, true) => 300 + 100 * -y / s,
            };
            let (teinte, opacite) = if tour < 4 * pourcent { (couleur, 255) } else { (fond, 44) };
            fb::blend_rect_rgb((cx + dx).max(0) as usize, (cy + dy).max(0) as usize, 1, teinte,
                (opacite * dedans / 16) as u8);
        }
    }
}

fn dessine_processeur(b: &window::Rect, cpu: &[u8; RELEVES]) {
    let p = crate::gui::atelier::reglages::palette();
    plaque_ilot(b, false);
    let mut x = b.x + crate::gui::atelier::ilots::REMBOURRAGE;
    crate::gui::atelier::assets::pose_masque(crate::gui::atelier::assets::SYMBOLE_PROCESSEUR_16,
        x as usize, (b.y + b.h / 2 - 8) as usize, p.encre_douce, 0xff);
    x += 16 + 7;
    let ligne = ligne_texte_barre(b.y as usize);
    fb::draw_text_prop(x as usize, ligne, &format!("{} %", cpu[RELEVES - 1]), p.encre, CORPS_BARRE, true);
    // La courbe : une colonne de deux pixels par releve, 16 px de haut.
    let x0 = b.x + b.w - crate::gui::atelier::ilots::REMBOURRAGE - 2 * RELEVES as i32;
    let bas = b.y + b.h / 2 + 8;
    for (i, v) in cpu.iter().enumerate() {
        let h = *v as i32 * 14 / 100;
        for y in 0..=h {
            fb::blend_rect_rgb((x0 + 2 * i as i32) as usize, (bas - 1 - y) as usize, 2, p.accent,
                if y == h { 255 } else { 90 });
        }
    }
}

fn dessine_memoire(b: &window::Rect, pourcent: u8, dixiemes: u32) {
    let p = crate::gui::atelier::reglages::palette();
    plaque_ilot(b, false);
    let mut x = b.x + crate::gui::atelier::ilots::REMBOURRAGE - 2;
    anneau(x + ANNEAU / 2, b.y + b.h / 2, ANNEAU / 2, 3, pourcent as i32,
        if pourcent >= 90 { p.danger } else { p.accent }, p.encre);
    x += ANNEAU + 7;
    let ligne = ligne_texte_barre(b.y as usize);
    let valeur = format!("{} %", pourcent);
    fb::draw_text_prop(x as usize, ligne, &valeur, p.encre, CORPS_BARRE, true);
    let go = format!("{},{} Go", dixiemes / 10, dixiemes % 10);
    let w = fb::text_width(&go, CORPS_BARRE, false) as i32;
    fb::draw_text_prop((b.x + b.w - crate::gui::atelier::ilots::REMBOURRAGE - w) as usize, ligne, &go,
        p.encre_douce, CORPS_BARRE, false);
}

fn draw_ilots(wins: &[Win], centre_ouvert: bool, menu_barre: bool, mx: i32, my: i32) {
    // Smooth peint toute la rangee (`draw_taskbar`).
    if crate::gui::smooth::prete() { return; }
    use crate::gui::atelier::ilots::{Ilot, HAUTEUR, REMBOURRAGE};
    let p = crate::gui::atelier::reglages::palette();
    // Les ombres d'abord : aucune ne tombe sur l'ilot voisin.
    for i in crate::gui::atelier::ilots::ILOTS {
        let b = window::ilot(i);
        if b.w <= 0 { continue; }
        let r = crate::gui::windowing::Rect::new(b.x, b.y, b.w as u32, b.h as u32);
        crate::gui::atelier::matiere::ombre_verre(r, r.height / 2, i32::MIN);
    }
    let vu = |b: &window::Rect| b.w > 0 && fb::decoupe_touche(b.x.max(0) as usize, b.y.max(0) as usize,
        b.w as usize, b.h as usize);
    let (cpu, memoire, dixiemes) = { let o = OCCUPATION.lock(); (o.cpu, o.memoire, o.dixiemes) };
    let b = window::ilot(Ilot::Processeur);
    if vu(&b) { dessine_processeur(&b, &cpu); }
    let b = window::ilot(Ilot::Memoire);
    if vu(&b) { dessine_memoire(&b, memoire, dixiemes); }

    let e = window::ilot(Ilot::Etat);
    let ligne = ligne_texte_barre(e.y.max(0) as usize);
    let glyphe_y = (e.y + (HAUTEUR - GLYPHE_BARRE as i32) / 2).max(0) as usize;
    if vu(&e) {
        plaque_ilot(&e, centre_ouvert || e.hit(mx, my));
        // De la DROITE vers la gauche : chaque element prend sa largeur reelle.
        let mut droite = (e.x + e.w - REMBOURRAGE) as usize;
        let (date, heure) = texte_horloge();
        droite = droite.saturating_sub(fb::text_width(&heure, CORPS_BARRE, true));
        fb::draw_text_prop(droite, ligne, &heure, p.encre, CORPS_BARRE, true);
        if !date.is_empty() {
            droite = droite.saturating_sub(ECART_GLYPHE + fb::text_width(&date, CORPS_BARRE, false));
            fb::draw_text_prop(droite, ligne, &date, p.encre_douce, CORPS_BARRE, false);
        }
        droite = droite.saturating_sub(ECART_ELEMENTS + GLYPHE_BARRE);
        crate::gui::atelier::assets::pose_masque(crate::gui::atelier::assets::SYMBOLE_REGLAGES_16,
            droite, glyphe_y, p.encre, 0xff);
        droite = droite.saturating_sub(ECART_GLYPHE);
        dessine_reseau(droite, ligne, glyphe_y);
        if let Some(t) = texte_batterie() {
            let x = droite.saturating_sub(largeur_reseau() + largeur_batterie());
            let faible = crate::kernel::portable::batterie().is_some_and(|b| b.pourcent <= 15 && !b.secteur);
            fb::draw_text_prop(x, ligne, &t, if faible { p.danger } else { p.encre_douce }, CORPS_BARRE, false);
        }
    }

    let b = window::ilot(Ilot::Pastille);
    if !vu(&b) { return; }
    plaque_ilot(&b, false);
    let voile = |r: &window::Rect, allume: bool| if allume {
        crate::gui::atelier::matiere::pave(crate::gui::windowing::Rect::new(r.x, r.y, r.w as u32, r.h as u32),
            r.h as u32 / 2, p.survol, p.survol_opacite.saturating_mul(2));
    };
    let marque = bouton_marque();
    voile(&marque, menu_barre || marque.hit(mx, my));
    dessine_marque((marque.x + (marque.w - COTE_MARQUE as i32) / 2) as usize,
        (marque.y + (marque.h - COTE_MARQUE as i32) / 2) as usize);
    let r = bouton_recherche();
    voile(&r, window::recherche_ouverte() || r.hit(mx, my));
    crate::gui::atelier::assets::pose_masque(crate::gui::atelier::assets::SYMBOLE_RECHERCHE_16,
        (r.x + r.w / 2 - 8).max(0) as usize, (r.y + r.h / 2 - 8).max(0) as usize, p.encre, 0xff);
    if let Some(f) = bouton_menu_fenetre(wins) {
        voile(&f, window::menu_fenetre().is_some() || f.hit(mx, my));
    }
    let (x, place) = (marque.x + marque.w, r.x - marque.x - marque.w);
    // Diagnostic : le compteur de trames prend la place du nom.
    let nom = if crate::gui::atelier::reglages::diagnostic() {
        let s = crate::gui::frame_clock::snapshot();
        if s.active { format!("FPS:{:3}", s.fps_arrondi()) } else { String::from("FPS: --") }
    } else {
        String::from(tronque_a_la_largeur(application_active(wins), (place - 20).max(0) as usize, CORPS_BARRE, true))
    };
    let w = fb::text_width(&nom, CORPS_BARRE, true) as i32;
    fb::draw_text_prop((x + (place - w) / 2).max(0) as usize, ligne, &nom, p.encre, CORPS_BARRE, true);
}

/// Cote de la marque Atelier 2 dans la barre.
const COTE_MARQUE: usize = 18;

/// La marque peinte une fois par vibe-gfx, posee ensuite comme une image.
static mut MARQUE: Option<(u32, alloc::vec::Vec<u32>)> = None;

/// BOUCHAUD_ATELIER2_MARQUE_V1 : la marque d'Atelier 2 -- une tuile arrondie
/// a l'accent de l'apparence, traversee des deux ondes du fond. Dessinee par
/// le code (vibe-gfx), aucune image : l'identite et le fond parlent la meme
/// langue.
fn dessine_marque(x: usize, y: usize) {
    if !fb::decoupe_touche(x, y, COTE_MARQUE, COTE_MARQUE) {
        return;
    }
    let accent = crate::gui::atelier::reglages::palette().accent;
    // SAFETY : fil unique du gestionnaire de fenetres, comme `icones::CACHE`.
    let image = unsafe {
        let m = &mut *core::ptr::addr_of_mut!(MARQUE);
        if !matches!(m, Some((a, _)) if *a == accent) {
            *m = Some((accent, crate::gui::atelier::toile::marque(COTE_MARQUE, accent)));
        }
        match m { Some((_, px)) => &*px, None => return }
    };
    for l in 0..COTE_MARQUE {
        fb::blit_argb_span(x, y + l, &image[l * COTE_MARQUE..(l + 1) * COTE_MARQUE]);
    }
}

/// Le bouton de la marque (menu Applications). Peintre ET test de clic.
pub(crate) fn bouton_marque() -> window::Rect {
    let b = window::ilot(crate::gui::atelier::ilots::Ilot::Pastille);
    // La pastille de Smooth ne montre qu'une chose : elle ouvre la recherche.
    window::Rect { x: b.x + 4, y: b.y + 4, w: if crate::gui::smooth::prete() { 0 } else { 36 }, h: b.h - 8 }
}

/// Ecart entre deux elements de la partie droite de la barre, en pixels.
const ECART_ELEMENTS: usize = 14;
/// Cote des glyphes Lucide de la barre.
const GLYPHE_BARRE: usize = 16;
/// Ecart entre le libelle reseau et le glyphe du centre de controle.
const ECART_GLYPHE: usize = 10;
/// Ecart entre un glyphe et son libelle.
const ECART_LIBELLE: usize = 5;

/// Largeur de la grappe d'etat : indicateur reseau, ecart, glyphe du centre.
fn largeur_grappe() -> usize {
    largeur_batterie() + largeur_reseau() + ECART_GLYPHE + GLYPHE_BARRE + ECART_ELEMENTS + largeur_horloge()
}

/// La batterie d'un portable, en toutes lettres : la barre de secours n'en a pas
/// d'autre dessin. Un `+` dit qu'elle se charge.
fn texte_batterie() -> Option<String> {
    crate::kernel::portable::batterie().map(|b| format!("{} %{}", b.pourcent, if b.charge { " +" } else { "" }))
}

fn largeur_batterie() -> usize {
    texte_batterie().map_or(0, |t| fb::text_width(&t, CORPS_BARRE, false) + ECART_ELEMENTS)
}

/// BOUCHAUD_ATELIER3_HORLOGE_V1 : date et heure d'affichage, dans l'ilot d'etat.
/// BOUCHAUD_RTC_LISSE_V1 : CMOS relu au plus 1 fois/s.
fn texte_horloge() -> (String, String) {
    let dt = rtc::maintenant_lisse();
    let date = if !crate::gui::atelier::reglages::choix().date { String::new() } else {
        format!("{} {} {}", JOURS[jour_semaine(dt.year, dt.month, dt.day)], dt.day,
            MOIS[(dt.month.clamp(1, 12) - 1) as usize])
    };
    (date, format!("{:02}:{:02}", dt.hour, dt.minute))
}

fn largeur_horloge() -> usize {
    // L'heure a une largeur fixe : la rangee ne bouge pas a chaque minute.
    let date = match fb::text_width(&texte_horloge().0, CORPS_BARRE, false) { 0 => 0, l => l + ECART_GLYPHE };
    date + fb::text_width("00:00", CORPS_BARRE, true)
}

/// L'ilot d'etat, qui ouvre le centre de controle. Peintre ET test de clic.
pub(crate) fn bouton_centre() -> window::Rect {
    window::ilot(crate::gui::atelier::ilots::Ilot::Etat)
}

/// Ce que l'indicateur reseau doit montrer, a cet instant.
///
/// Separe du dessin parce que c'est la seule moitie qui se raisonne : trois
/// etats, et une regle pour chacun. Le dessin, lui, n'a pas d'opinion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EtatReseau {
    /// Aucune carte, ou une carte que personne ne pilote.
    SansCarte,
    /// Carte prete, mais rien au bout du cable -- ou pas de cable.
    Deconnecte,
    /// LE CABLE PORTE, MAIS IL N'Y A PAS D'ADRESSE.
    ///
    /// Sur la TRIGKEY, la barre affichait « Ethernet deconnecte » pendant que
    /// la fenetre Services montrait « rtl8168 Actif » avec des octets qui
    /// circulaient. Les deux disaient vrai : le lien est monte ET aucune
    /// adresse IPv4 n'a ete obtenue -- sur materiel reel on ne fabrique
    /// jamais les adresses SLIRP de QEMU.
    ///
    /// Un seul mot recouvrait deux situations qui n'appellent pas le meme
    /// geste : verifier un cable, ou chercher un serveur DHCP.
    SansAdresse,
    /// Lien monte et configuration obtenue.
    Connecte,
}

/// L'etat courant, lu une seule fois par trame.
pub fn etat_reseau() -> EtatReseau {
    if !crate::net::carte_presente() {
        EtatReseau::SansCarte
    } else if crate::net::connecte() {
        EtatReseau::Connecte
    } else if crate::net::qualite_lien().vitesse_mbps != 0
        || matches!(
            crate::net::etat_demarrage(),
            crate::net::Demarrage::SansConfiguration | crate::net::Demarrage::SansBail
        )
    {
        // Le lien porte ; c'est la configuration qui manque.
        EtatReseau::SansAdresse
    } else {
        EtatReseau::Deconnecte
    }
}

/// Le libelle qui accompagne l'icone.
///
/// Un reseau filaire n'a pas de SSID : son nom est celui que le serveur DHCP
/// annonce (option 15), a defaut son sous-reseau. Quand il n'y a rien a
/// nommer, l'etat se dit en toutes lettres plutot que par une chaine vide,
/// qui laisserait croire a un defaut d'affichage.
pub fn libelle_reseau(etat: EtatReseau) -> String {
    match etat {
        EtatReseau::SansCarte => String::from("Pas de carte"),
        EtatReseau::Deconnecte => String::from("Ethernet deconnecte"),
        EtatReseau::SansAdresse => String::from("Ethernet sans adresse IP"),
        EtatReseau::Connecte => {
            let nom = crate::net::nom_reseau();
            let qualite = crate::net::qualite_lien();
            let debit = debit_lisible(qualite.vitesse_mbps);
            let base = if nom.is_empty() { String::from("Ethernet") } else { nom };
            if debit.is_empty() {
                base
            } else if qualite.duplex_complet {
                format!("{} - {}", base, debit)
            } else {
                // L'ALTERNAT SE DIT, ET NE SE DEVINE PAS.
                //
                // Sur du cuivre moderne, un lien a l'alternat signale presque
                // toujours une negociation ratee d'un cote. Les collisions y
                // divisent le debit utile, et le chiffre de vitesse seul
                // laisserait croire a une liaison saine.
                format!("{} - {} alternat", base, debit)
            }
        }
    }
}

/// Le debit negocie, ecrit comme on l'ecrit. Vide quand on ne le connait pas.
///
/// Un zero signifierait « zero megabit », ce qui est faux : il signifie « ce
/// pilote ne sait pas le lire ». Une chaine vide ne raconte rien, et c'est
/// exactement ce qu'il faut dire.
fn debit_lisible(mbps: u32) -> String {
    match mbps {
        0 => String::new(),
        1000 => String::from("1 Gb/s"),
        2500 => String::from("2,5 Gb/s"),
        _ => format!("{} Mb/s", mbps),
    }
}

/// Couleur du glyphe et du libelle de l'indicateur, pour un etat donne.
///
/// UN LIEN MONTE N'EST PAS FORCEMENT UN LIEN SAIN. L'alternat, ou dix
/// megabits sur un port gigabit, sont des liens qui fonctionnent mal. Les
/// peindre comme un gigabit duplex integral ferait chercher la lenteur
/// ailleurs.
fn teintes_reseau(etat: EtatReseau) -> (u32, u32) {
    let p = crate::gui::atelier::reglages::palette();
    let degrade = matches!(etat, EtatReseau::Connecte) && {
        let q = crate::net::qualite_lien();
        !q.duplex_complet || (q.vitesse_mbps != 0 && q.vitesse_mbps < 100)
    };
    match etat {
        EtatReseau::Connecte if degrade => (crate::gui::theme::COLOR_WARNING, p.encre),
        // Sain : l'encre de la barre. Rien a signaler ne se colore pas.
        EtatReseau::Connecte => (p.encre, p.encre),
        EtatReseau::Deconnecte => (p.danger, p.encre_douce),
        // Le lien porte : ce n'est pas une panne, c'est une configuration
        // qui manque. L'orange appelle un serveur DHCP, le rouge un cable.
        EtatReseau::SansAdresse => (crate::gui::theme::COLOR_WARNING, p.encre),
        EtatReseau::SansCarte => (p.encre_tenue, p.encre_douce),
    }
}

/// Le glyphe Lucide de l'etat, a la taille demandee (16 barre, 18 centre).
///
/// L'ETAT SE LIT PAR LA FORME, PAS SEULEMENT PAR LA COULEUR : un ecran mal
/// regle, ou un daltonien, doivent voir la difference. L'increment 1 dessinait
/// une prise en rectangles et une barre oblique ; ce sont maintenant trois
/// glyphes distincts, rendus depuis Lucide (ISC) par la fabrique d'assets.
fn glyphe_reseau(etat: EtatReseau, grand: bool) -> &'static [u8] {
    use crate::gui::atelier::assets as a;
    if etat == EtatReseau::Connecte && crate::drivers::e1000::wifi_porte_le_trafic() {
        if grand { a::SYMBOLE_WIFI_18 } else { a::SYMBOLE_WIFI_16 }
    } else if etat != EtatReseau::Connecte {
        match (etat, grand) {
            (EtatReseau::SansAdresse, false) => a::SYMBOLE_ALERTE_16,
            (EtatReseau::SansAdresse, true) => a::SYMBOLE_ALERTE_18,
            (_, false) => a::SYMBOLE_DEBRANCHE_16,
            (_, true) => a::SYMBOLE_DEBRANCHE_18,
        }
    } else if grand {
        a::SYMBOLE_ETHERNET_18
    } else {
        a::SYMBOLE_ETHERNET_16
    }
}

/// Dessine le glyphe d'etat et son libelle, le libelle se terminant en `droite`.
///
/// # Pourquoi une prise et non des barres de signal
///
/// Des barres disent une FORCE de signal, que le cuivre n'a pas : un lien
/// Ethernet est monte ou ne l'est pas. Montrer trois barres sur cinq pour une
/// liaison gigabit parfaite serait une information fausse.
fn dessine_reseau(droite: usize, ligne: usize, glyphe_y: usize) {
    let etat = etat_reseau();
    let libelle = libelle_barre(etat);
    let (couleur, couleur_texte) = teintes_reseau(etat);
    let largeur_texte = fb::text_width(&libelle, CORPS_BARRE - 1.0, false);
    let x_texte = droite.saturating_sub(largeur_texte);
    let ecart = if libelle.is_empty() { 0 } else { ECART_LIBELLE };
    let x_glyphe = x_texte.saturating_sub(GLYPHE_BARRE + ecart);
    crate::gui::atelier::assets::pose_masque(glyphe_reseau(etat, false), x_glyphe,
        glyphe_y, couleur, 0xff);
    fb::draw_text_prop(x_texte, ligne, &libelle, couleur_texte, CORPS_BARRE - 1.0, false);
}

/// Largeur totale occupee par l'indicateur reseau, libelle compris.
///
/// Le compositeur en a besoin pour invalider la bonne bande : l'indicateur
/// change de largeur quand le nom du reseau change, et n'invalider que la
/// largeur courante laisserait la trainee de l'ancien nom a l'ecran.
pub fn largeur_reseau() -> usize {
    let libelle = libelle_barre(etat_reseau());
    if libelle.is_empty() {
        return GLYPHE_BARRE;
    }
    fb::text_width(&libelle, CORPS_BARRE - 1.0, false) + GLYPHE_BARRE + ECART_LIBELLE
}

/// BOUCHAUD_VISUELS_BARRE_DISCRETE_V1 : un lien qui marche se dit par son seul
/// glyphe (nom, adresse et debit sont dans le centre de controle) ; une panne
/// se dit en toutes lettres.
fn libelle_barre(etat: EtatReseau) -> String {
    if etat == EtatReseau::Connecte { String::new() } else { libelle_reseau(etat) }
}

// ─── Centre de controle ────────────────────────────────────────────────────
//
// BOUCHAUD_ATELIER_CENTRE_V1. Geometrie : `atelier::centre`. Tout ce qui est
// peint ici est soit LU au runtime (reseau, affichage, reglage), soit une
// action qui existe deja (alimentation). Rien n'est simule.

fn rect_de(b: crate::gui::atelier::dock::Boite) -> crate::gui::windowing::Rect {
    crate::gui::windowing::Rect::new(b.x, b.y, b.w.max(0) as u32, b.h.max(0) as u32)
}

fn ipv4_lisible(a: [u8; 4]) -> String {
    format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}

fn texte_centre(boite: crate::gui::atelier::dock::Boite, y: i32, texte: &str, couleur: u32, corps: f32) {
    let w = fb::text_width(texte, corps, true) as i32;
    fb::draw_text_prop((boite.x + (boite.w - w) / 2).max(0) as usize, y.max(0) as usize, texte,
        couleur, corps, true);
}

/// Une grande tuile des reglages rapides, telle que lue du systeme.
#[derive(PartialEq)]
struct TuileEtat { glyphe: &'static [u8], titre: &'static str, detail: String, allume: bool }

/// La tuile du reseau commande-t-elle le Wi-Fi ? Non quand le trafic passe par
/// un cable : elle dit alors l'etat du cable.
pub(crate) fn wifi_pilotable() -> bool {
    etat_reseau() != EtatReseau::Connecte || crate::drivers::e1000::wifi_porte_le_trafic()
}

fn tuiles_centre() -> [TuileEtat; 4] {
    use crate::drivers::{dcn_cadence, dcn_mode, hda, hda_choix::Genre, radio_pilotage as radio};
    use crate::gui::atelier::assets as a;
    let en_cours = radio::en_cours();
    let reseau = if wifi_pilotable() {
        let allume = radio::wifi_allume();
        let detail = match en_cours {
            15 => String::from("Connexion…"),
            16 => String::from("Arrêt…"),
            _ => radio::reseau().unwrap_or_else(|| String::from(if allume { "Non connecté" } else { "Désactivé" })),
        };
        TuileEtat { glyphe: a::SYMBOLE_WIFI_18, titre: "Wi-Fi", detail, allume }
    } else {
        TuileEtat { glyphe: a::SYMBOLE_ETHERNET_18, titre: "Ethernet",
            detail: ipv4_lisible(crate::net::our_ip()), allume: true }
    };
    let bluetooth = TuileEtat {
        glyphe: a::SYMBOLE_BLUETOOTH_18, titre: "Bluetooth", allume: radio::bluetooth_allume(),
        detail: match en_cours {
            6 => String::from("Démarrage…"),
            17 => String::from("Arrêt…"),
            // L'etat du pilote, jamais plus optimiste que le journal.
            _ => String::from(crate::drivers::bluetooth::pilote::etat_court()),
        },
    };
    let sorties = hda::sorties();
    let courante = sorties.actives.iter().find(|s| s.0 == sorties.courante).map(|s| s.1);
    let muet = crate::drivers::ac97::muet();
    let son = TuileEtat {
        glyphe: if muet { a::SYMBOLE_MUET_18 } else { a::SYMBOLE_SON_18 }, titre: "Son",
        allume: courante.is_some() && !muet,
        detail: String::from(match courante {
            Some(Genre::Casque) => "Casque",
            Some(Genre::Ligne) => "Jack analogique",
            Some(Genre::HautParleur) => "Haut-parleurs",
            Some(Genre::Numerique) => "Audio numérique",
            _ => "Aucune sortie",
        }),
    };
    let essai = dcn_mode::a_confirmer();
    let ecran = TuileEtat {
        glyphe: a::SYMBOLE_ECRAN_18, titre: "Écran", allume: essai.is_some(),
        detail: match (essai, dcn_cadence::frequence_mhz_mesuree()) {
            (Some(s), _) => format!("Garder ? {} s", s),
            (None, Some(mhz)) => format!("{} Hz", (mhz + 500) / 1000),
            _ => format!("{} × {}", fb::width(), fb::height()),
        },
    };
    [reseau, bluetooth, son, ecran]
}

static CENTRE_PEINT: crate::kernel::sync::SpinLock<Option<[TuileEtat; 4]>> = crate::kernel::sync::SpinLock::new(None);

/// L'etat montre par le panneau a-t-il change depuis la derniere lecture ?
pub(crate) fn centre_a_change() -> bool {
    let neuf = Some(tuiles_centre());
    let mut peint = CENTRE_PEINT.lock();
    let change = *peint != neuf;
    *peint = neuf;
    change
}

/// Peint les reglages rapides (BOUCHAUD_ILOTS_V1). Le survol vient de
/// `centre::action_sous`, la meme fonction que le clic et l'invalidation.
pub(crate) fn draw_centre(mx: i32, my: i32) {
    use crate::gui::atelier::{animations::Mode, assets as a, centre as c, matiere, reglages, theme::Apparence};
    use crate::gui::windowing::Rect;
    let p = reglages::palette();
    let (l, b) = window::ancre_centre();
    let survol = c::action_sous(l, b, mx, my);
    let petit = CORPS_BARRE - 1.0;
    let vu = |b: crate::gui::atelier::dock::Boite| fb::decoupe_touche(b.x.max(0) as usize, b.y.max(0) as usize,
        b.w as usize, b.h as usize);
    let glyphe = |g: &'static [u8], cx: i32, cy: i32, couleur: u32| a::pose_masque(g,
        (cx - 9).max(0) as usize, (cy - 9).max(0) as usize, couleur, 0xff);
    let sur_accent = p.sur_accent;
    matiere::plaque_verre(rect_de(c::cadre(l, b)), c::RAYON, p.verre_panneau);

    // Quatre grandes tuiles : le rond allume, le reste ouvre le detail.
    use c::Action as A;
    const COMMANDES: [(A, A); 4] = [(A::Wifi, A::WifiPage), (A::Bluetooth, A::BluetoothPage),
        (A::Sortie, A::Sortie), (A::Cadence, A::Cadence)];
    for (rang, (t, (rond, page))) in tuiles_centre().iter().zip(COMMANDES).enumerate() {
        let z = c::tuile(l, b, rang as i32);
        if !vu(z) { continue; }
        let (couleur, opacite) = if t.allume { (p.accent, 72) } else { (p.encre, 20) };
        let dessus = survol == Some(rond) || survol == Some(page);
        matiere::pave(rect_de(z), 18, couleur, opacite + if dessus { 16 } else { 0 });
        let (cx, cy) = (z.x + 29, z.y + z.h / 2);
        disque_lisse(cx, cy, 18, 0, if t.allume { p.accent } else { p.encre }, if t.allume { 255 } else { 36 });
        if rond != page && survol == Some(rond) { disque_lisse(cx, cy, 18, 0, 0xffffff, 40); }
        glyphe(t.glyphe, cx, cy, if t.allume { sur_accent } else { p.encre });
        let place = (z.w - 58 - 22) as usize;
        fb::draw_text_prop((z.x + 55) as usize, (z.y + 14) as usize, t.titre, p.encre, CORPS_BARRE, true);
        let detail = tronque_a_la_largeur(&t.detail, place, petit, false);
        fb::draw_text_prop((z.x + 55) as usize, (z.y + 32) as usize, &detail, p.encre_douce, petit, false);
        a::pose_masque(a::SYMBOLE_SUIVANT_16, (z.x + z.w - 23) as usize, (cy - 8) as usize, p.encre_douce, 0xff);
    }

    // Deux curseurs epais : la barre pleine EST la valeur.
    let muet = crate::drivers::ac97::muet();
    for (action, g, valeur) in [
        (A::LuminositePiste, a::SYMBOLE_SOLEIL_18, ((reglages::luminosite() as u32).saturating_sub(20) * 100 / 80) as u8),
        (A::VolumePiste, if muet { a::SYMBOLE_MUET_18 } else { a::SYMBOLE_SON_18 },
            if muet { 0 } else { crate::drivers::ac97::volume() }),
    ] {
        let z = c::boite_action(l, b, action);
        if !vu(z) { continue; }
        let rayon = z.h as u32 / 2;
        matiere::pave(rect_de(z), rayon, p.encre, if survol == Some(action) { 48 } else { 36 });
        let w = c::x_poignee(z, valeur) + c::POIGNEE - z.x;
        matiere::pave(Rect::new(z.x, z.y, w as u32, z.h as u32), rayon, p.accent, 255);
        glyphe(g, z.x + c::POIGNEE, z.y + z.h / 2, sur_accent);
    }

    // Huit petites tuiles.
    let mouvement = reglages::animations();
    let sombre = reglages::apparence() == Apparence::Sombre;
    for action in c::PETITES {
        let z = c::boite_action(l, b, action);
        if !vu(z) { continue; }
        let (g, libelle, allume) = match action {
            A::VolumeMuet => (a::SYMBOLE_MUET_18, "Muet", muet),
            A::Apparence => (if sombre { a::SYMBOLE_LUNE_18 } else { a::SYMBOLE_SOLEIL_18 },
                if sombre { "Sombre" } else { "Clair" }, sombre),
            A::Animations => (a::SYMBOLE_MOUVEMENT_18, match mouvement {
                Mode::Normal => "Animations", Mode::Reduit => "Réduites", Mode::Aucun => "Sans anim.",
            }, mouvement == Mode::Normal),
            A::TesterSon => (a::SYMBOLE_MUSIQUE_18, "Test son", false),
            A::Fonds => (a::SYMBOLE_IMAGE_18, "Fonds", false),
            A::Energie => (a::SYMBOLE_ENERGIE_18, "Énergie", false),
            A::VerifierMisesAJour => (a::SYMBOLE_VERIFIER_18, "Vérifier", false),
            _ => (a::SYMBOLE_DIAGNOSTIC_18, "Images/s", reglages::diagnostic()),
        };
        matiere::pave(rect_de(z), 16, if allume { p.accent } else { p.encre }, if allume { 255 } else { 20 });
        if survol == Some(action) { matiere::pave(rect_de(z), 16, 0xffffff, 30); }
        let encre = if allume { sur_accent } else { p.encre };
        glyphe(g, z.x + z.w / 2, z.y + 22, encre);
        let w = fb::text_width(libelle, petit - 0.5, false) as i32;
        fb::draw_text_prop((z.x + (z.w - w) / 2) as usize, (z.y + 40) as usize, libelle, encre, petit - 0.5, false);
    }

    // Le pied : l'etat du systeme, puis Reglages, veille, redemarrer, eteindre.
    let pied = c::pied(l, b);
    if !vu(pied) { return; }
    let r = releve_version();
    pastille_etat(r.etat, pied.x + 2, pied.y + 10);
    let place = (pied.w - c::PIED.len() as i32 * (c::PIED_H + 4) - 34) as usize;
    let court: String = r.commit.chars().take(7).collect();
    let lignes = [
        String::from(r.etat.libelle()),
        match (&r.derniere_verification, &r.resultat_verification) {
            (_, Some(res)) => crate::gui::atelier::version::resultat_humain(res),
            (Some(d), None) => format!("Vérifié le {}", d),
            _ if court.is_empty() => String::from("Jamais vérifié"),
            _ => format!("{} · jamais vérifié", court),
        },
    ];
    for (k, t) in lignes.iter().enumerate() {
        let t = tronque_a_la_largeur(t, place, petit - 0.5, k == 0);
        fb::draw_text_prop((pied.x + 27) as usize, (pied.y + 3 + 16 * k as i32) as usize, &t,
            if k == 0 { p.encre } else { p.encre_douce }, petit - 0.5, k == 0);
    }
    for (action, g) in [(A::Reglages, a::SYMBOLE_REGLAGES_18), (A::Veille, a::SYMBOLE_LUNE_18), (A::Redemarrer, a::SYMBOLE_REDEMARRER_18),
        (A::Eteindre, a::SYMBOLE_ETEINDRE_18)]
    {
        let z = c::boite_action(l, b, action);
        if survol == Some(action) {
            let danger = action == A::Eteindre;
            matiere::pave(rect_de(z), c::PIED_H as u32 / 2, if danger { p.danger } else { p.encre },
                if danger { 200 } else { 36 });
        }
        glyphe(g, z.x + z.w / 2, z.y + z.h / 2, p.encre);
    }
}

#[allow(dead_code)]
fn sys_stats_str() -> String {
    let total_cpu = timer::cpu_load_pct();
    let online = smp::schedulable_cpus().max(1).min(smp::MAX_CPUS);
    let reported = crate::platform::pc::hardware_facts::reported_cpus().max(online);
    let (heap_used, _heap_free, _heap_pool) = crate::kernel::heap::stats();
    let usable_ram = crate::platform::pc::hardware_facts::usable_ram_bytes()
        .min(usize::MAX as u64) as usize;
    let fs = ramfs::fs();
    let nodes = fs.used_nodes();
    drop(fs);
    let usb = if crate::platform::pc::hardware_facts::xhci_active() {
        format!(
            "USB:{}p K{} M{}",
            crate::platform::pc::hardware_facts::xhci_connected_ports(),
            crate::drivers::xhci_active::hid_keyboards(),
            crate::drivers::xhci_active::hid_mice(),
        )
    } else if crate::platform::pc::hardware_facts::xhci_present() {
        String::from("xHCI:probe")
    } else {
        String::from("xHCI:none")
    };
    format!(
        "CPU:{total_cpu:3}% cores:{online}/{reported}  Heap:{}/RAM:{}  RAMFS:{}nodes  {}",
        human_bytes(heap_used), human_bytes(usable_ram), nodes, usb
    )
}

#[allow(dead_code)]
fn human_bytes(n: usize) -> String {
    if n >= 1_073_741_824 { format!("{}Go", n / 1_073_741_824) }
    else if n >= 1_048_576 { format!("{}Mo", n / 1_048_576) }
    else if n >= 1_024    { format!("{}Ko", n / 1_024) }
    else                  { format!("{}o", n) }
}

fn draw_wallpaper() {
    // BOUCHAUD_ATELIER_FOND_V1 : le paysage d'aube Atelier, calcule une fois
    // a la resolution courante puis recopie sous la decoupe.
    crate::gui::atelier::fond::dessine();
}

// ─── Icônes ────────────────────────────────────────────────────────────────
//
// BOUCHAUD_ATELIER_ASSETS_V1 : les icones sont des ASSETS -- tuiles Atelier
// (degrade + glyphe Lucide) rendues par `tools/assets/fabrique-atelier.py` a
// chaque taille posee. `gui::icones` choisit le PNG, le decode une fois et le
// recopie ; rien n'est dessine ici.

/// Corps du libelle d'une icone de bureau.
const CORPS_LIBELLE: f32 = 12.0;

/// Hauteur reservee au libelle sous l'icone.
const HAUTEUR_LIBELLE: i32 = 18;

fn draw_icons() {
    for i in 0..ICONS.len() {
        draw_icon_at(i);
    }
}

/// L'image d'une fenetre : une tuile du systeme, ou le logo de l'editeur.
enum Icone {
    Tuile(usize),
    Officielle(&'static [u8]),
}

impl Icone {
    fn dessine(&self, x: usize, y: usize, cote: usize) {
        match *self {
            Icone::Tuile(i) => crate::gui::icones::dessine(i, x, y, cote),
            Icone::Officielle(png) => crate::gui::icones::dessine_externe(png, x, y, cote),
        }
    }
}

/// Une seule traduction pour le dock et la barre de titre.
/// L'image d'une fenetre pour la barre de Smooth : un nom de tuile, ou le
/// chemin du fichier qui la porte.
pub(crate) fn image_fenetre(w: &Win) -> &str {
    let icone = icone_fenetre(w);
    if let Some(Icone::Tuile(i)) = icone { return crate::gui::icones::NOMS[i]; }
    let App::Application { client } = &w.app else { return "" };
    match crate::gui::bibliotheque::image(&client.image) {
        "" if icone.is_some() => "/usr/share/logos/rustrover.png",
        // Un chemin porte le nom d'un fichier de la personne : un caractere de
        // controle y couperait la ligne envoyee a la barre.
        i if i.chars().any(char::is_control) => "",
        i => i,
    }
}

fn icone_fenetre(w: &Win) -> Option<Icone> {
    if let App::Application { client } = &w.app {
        if client.image == crate::gui::client::CHEMIN_NAVIGATEUR {
            return Some(Icone::Tuile(0));
        }
        #[cfg(volume_rr)]
        if client.image == crate::gui::window_manager::CHEMIN_XBRIDGE && w.title == "RustRover" {
            return crate::gui::icones::logo_officiel("rustrover").map(Icone::Officielle);
        }
    }
    let App::Application { client } = &w.app else { return crate::gui::icones::pour_app(&w.app).map(Icone::Tuile) };
    crate::gui::icones::pour_app(&w.app).map(Icone::Tuile).or_else(|| {
        crate::gui::bibliotheque::liste().iter().find(|a| a.exec == client.image)?.icone.as_deref().map(Icone::Officielle)
    })
}

/// Origine de l'image d'une icone, dans son rectangle.
fn image_icone(index: usize) -> (i32, i32) {
    let r = icon_rect(index);
    (r.x + (r.w - crate::gui::icones::TAILLE_BUREAU as i32) / 2, r.y)
}

/// Origine du libelle d'une icone, et sa largeur.
fn libelle_icone(index: usize) -> (i32, i32, i32) {
    let (label, _kind) = ICONS[index];
    let r = icon_rect(index);
    let largeur = fb::text_width(label, CORPS_LIBELLE, false) as i32;
    let x = r.x + (r.w - largeur) / 2;
    let y = r.y + crate::gui::icones::TAILLE_BUREAU as i32 + 6;
    (x, y, largeur)
}

/// Une seule icone. Extrait de `draw_icons` pour que `gui::scene` puisse en
/// ecarter une qui ne touche pas le rectangle en cours.
fn draw_icon_at(i: usize) {
    let (label, kind) = ICONS[i];
    let (vx, vy) = image_icone(i);
    // i est la position de la cellule sur le bureau, PAS l'indice du PNG.
    // DOOM est a la position 8 mais sa tuile Atelier est a l'indice 11.
    // Utiliser la meme correspondance kind -> tuile que le dock et le menu.
    if let Some(icone) = crate::gui::icones::pour_kind(kind) {
        crate::gui::icones::dessine(icone, vx.max(0) as usize, vy.max(0) as usize,
            crate::gui::icones::TAILLE_BUREAU);
    }

    // Libelle : une ombre portee d'un pixel le detache du fond d'ecran, dont la
    // clarte varie du haut au bas de l'ecran.
    let (lx, ly, _) = libelle_icone(i);
    let (lx, ly) = (lx.max(0) as usize, ly.max(0) as usize);
    fb::draw_text_prop(lx + 1, ly + 1, label, 0x050a12, CORPS_LIBELLE, false);
    fb::draw_text_prop(lx, ly, label, crate::gui::theme::COLOR_TEXT_PRIMARY,
        CORPS_LIBELLE, false);
}


// ─── Fenêtres ──────────────────────────────────────────────────────────────

// BOUCHAUD_GUI_EMPREINTE_OMBRE_V1
/// Debordement de l'ombre portee du menu Demarrer, en pixels.
///
/// Simple relais de `disposition::DEBORD_OMBRE`, qui est LA definition : trois
/// endroits doivent s'accorder -- ce que `draw_menu` peint, les bornes que
/// `plan_de_scene` declare, et le rectangle que le compositeur invalide. Les
/// deux derniers avaient diverge du premier, et la bande d'ombre restait a
/// l'ecran : des rectangles sombres abandonnes sur le bureau.
///
/// `draw_window` n'utilise plus ce chemin : sa forme et son debord viennent de
/// `WindowRenderGeometry`, et `window::verifie_constantes` refuse de compiler
/// si `SHADOW_EXTENT` s'ecarte de cette valeur.
pub(crate) const DEBORD_OMBRE: i32 = crate::gui::disposition::DEBORD_OMBRE as i32;

fn draw_window(w: &Win, focused: bool) {
    // Le client couvre tout l'ecran : ni titre, ni filet, ni ombre a peindre.
    if w.plein_ecran() {
        // Avant sa premiere trame a cette taille : du noir, pas le bureau.
        if w.app.client().is_some_and(|c| c.composable().0 < fb::width() || c.composable().1 < fb::height()) {
            fb::fill_rect_rgb(0, 0, fb::width(), fb::height(), 0);
        }
        return apps::draw_app(w);
    }
    let x = w.x.max(0) as usize;
    let y = w.y.max(0) as usize;
    let ww = w.w as usize;

    let clip_bounds = fb::clip_rect();
    let damage = crate::gui::windowing::Rect::new(clip_bounds.0 as i32, clip_bounds.1 as i32,
        clip_bounds.2.saturating_sub(clip_bounds.0) as u32,
        clip_bounds.3.saturating_sub(clip_bounds.1) as u32);
    let outer = w.rect();
    let geometry = crate::gui::windowing::window_render_geometry(outer,
        TITLE_H as u32, window::rayon(w),
        crate::gui::windowing::manager::SHADOW_EXTENT);
    // BOUCHAUD_GUI_RASTER_SEGMENTS_V1 : par SEGMENTS, pas par pixels. Une
    // fenetre maximisee coutait huit millions d'iterations et autant de
    // `fetch_add` atomiques par trame ; elle en coute maintenant ~700.
    // BOUCHAUD_C13_PAS_DEUX_FOIS_LE_MEME_PIXEL_V1
    //
    // La promesse : ce rectangle sera repeint OPAQUE avant la fin de la trame.
    // Elle n'est tenable que pour un client ring 3 -- `compose_client` recopie
    // sa surface ligne par ligne, sans transparence, et son ecran d'attente
    // remplit la zone entiere. Une application native peint ce qu'elle veut :
    // elle garde son fond.
    //
    // Le rectangle est borne par la surface REELLE du client, pas par la zone :
    // si un jour la surface est plus petite que la fenetre, la difference doit
    // continuer de recevoir un fond, sinon elle montrerait le bureau.
    let opaque = match &w.app {
        App::Navigateur { client } | App::Doom { client } | App::Application { client } => {
            let zone = crate::gui::window::zone_utile(w);
            // `composable`, et non la surface allouee : depuis que celle-ci est
            // dimensionnee pour une fenetre MAXIMISEE, elle est plus grande que
            // la zone dans le cas ordinaire, et promettre de peindre ce que le
            // client n'a pas dessine laisserait une bande de fond sale.
            let (peinte_l, peinte_h) = client.composable();
            let largeur = (zone.largeur.max(0) as usize).min(peinte_l) as u32;
            // Les coins bas gardent un fond : `arrondit_le_bas` y remet le cadre.
            let hauteur = ((zone.hauteur.max(0) as usize).min(peinte_h) as u32)
                .min(zone.hauteur.max(0) as u32 - (window::rayon(w)).min(zone.hauteur.max(0) as u32));
            (largeur > 0 && hauteur > 0)
                .then(|| crate::gui::windowing::Rect::new(zone.x, zone.y, largeur, hauteur))
        }
    };
    // BOUCHAUD_ATELIER_FENETRE_V1 : ombre douce melangee (plus de cadre gris
    // opaque), surface claire, filet de bordure. Memes bornes que
    // `paint_window_shape_spans` : le plan de scene n'a rien a apprendre.
    // Le corps a la couleur du contenu, qui laisse deux pixels tout autour.
    let corps = crate::gui::atelier::reglages::palette().contenu;
    crate::gui::atelier::matiere::fenetre(geometry.outer, window::rayon(w),
        crate::gui::windowing::manager::SHADOW_EXTENT, focused, corps, opaque);
    let coins = CoinsBas::garde(geometry.outer, window::rayon(w), damage);

    // BOUCHAUD_ATELIER2_FENETRE_V1 : barre de titre epuree, a la matiere de
    // l'apparence ; l'icone et le titre forment un groupe CENTRE dans la place
    // laissee par les boutons.
    let p = crate::gui::atelier::reglages::palette();
    let title_h = TITLE_H as usize;
    let title_color = if focused { p.titre_actif } else { p.titre_inactif };
    let title = crate::gui::windowing::titlebar_rect(outer,
        crate::gui::windowing::WINDOW_CHROME);
    // Les coins HAUTS de la barre de titre sont le bord le plus regarde d'une
    // fenetre : c'est la que la marche d'escalier se voyait le mieux.
    // Elle descend sous sa zone, qui la coupe : ses coins bas restent droits.
    let arrondie = crate::gui::windowing::Rect::new(title.x, title.y, title.width,
        title.height + window::rayon(w));
    let haut = crate::gui::windowing::Rect::new(damage.x, damage.y, damage.width,
        (title.bottom() - damage.y).clamp(0, damage.height as i32) as u32);
    crate::gui::graphics::spans_rounded_rect_aa(arrondie, window::rayon(w),
        haut, |px, py, largeur, couverture| {
            fb::blend_rect_rgb(px.max(0) as usize, py.max(0) as usize,
                largeur as usize, title_color, couverture)
        });
    fb::fill_rect_rgb(x + 1, y + title_h - 1, ww.saturating_sub(2), 1, p.separateur);

    // Titre fenetre en TTF, tronque a la place REELLE : du bord gauche
    // jusqu'au premier bouton de la barre de titre. Le compte de caracteres
    // precedent -- `ww / 8 - 6` -- ignorait la largeur des lettres, et un
    // titre etroit comme « Fichiers » laissait un vide pendant qu'un titre
    // large passait sous les boutons.
    let petite = crate::gui::icones::TAILLE_PETITE;
    let icone = icone_fenetre(w);
    let avec_icone = if icone.is_some() { petite + 8 } else { 0 };
    // Les pastilles occupent la gauche : le titre vit entre la derniere et le
    // bord droit.
    let dernier = crate::gui::windowing::maximize_button_rect(outer,
        crate::gui::windowing::WINDOW_CHROME);
    let gauche = dernier.right().max(0) as usize + 8;
    let fin = (x + ww).saturating_sub(12);
    let place = fin.saturating_sub(gauche + avec_icone);
    let title_clipped = tronque_a_largeur(&w.title, place, 12.0);
    let largeur_titre = fb::text_width(title_clipped, 12.0, focused);
    // Centre sur la fenetre si le groupe y tient, sinon cale a gauche.
    let groupe = avec_icone + largeur_titre;
    let centre = (x + ww / 2).saturating_sub(groupe / 2);
    let debut = centre.max(gauche).min(fin.saturating_sub(groupe).max(gauche));
    let mut origine_titre = debut;
    // L'icone de l'application dans sa barre de titre, comme dans le dock :
    // c'est ce qui permet de reconnaitre une fenetre au coin de l'oeil.
    if let Some(icone) = icone {
        icone.dessine(debut, y + (title_h - petite) / 2, petite);
        origine_titre = debut + avec_icone;
    }
    let encre_titre = if focused { p.encre } else { p.encre_douce };
    fb::draw_text_prop(origine_titre, y + (title_h - 12) / 2, title_clipped,
        encre_titre, crate::gui::atelier::jetons::CORPS_TITRE, focused);
    // BOUCHAUD_P19_BROWSER_LOADING_SINGLE_OWNER_V1
    // La duree noyau reste dans la barre de titre PENDANT le demarrage
    // uniquement. La navigation appartient exclusivement au chrome Ladybird.
    if matches!(&w.app, App::Navigateur { client }
        if client.etat == crate::gui::client::Etat::Demarrage) {
        dessine_duree_chargement(w, origine_titre, fb::text_width(title_clipped, 12.0, false),
            fin, y + (title_h - 11) / 2);
    }

    let mouse = crate::gui::mouse::pos();
    let hovered = crate::gui::windowing::hit_test(outer,
        crate::gui::windowing::Point { x: mouse.0 as i32, y: mouse.1 as i32 },
        crate::gui::windowing::WINDOW_CHROME, w.flags.resizable);
    draw_window_controls(outer, hovered, focused);

    // Contenu de l'application
    apps::draw_app(w);
    coins.rend();
}

/// Les deux coins bas d'une fenetre, pris avant son contenu et rendus apres.
///
/// Le contenu est rectangulaire -- la surface d'un client se recopie par lignes
/// entieres -- et couvrait l'arrondi du cadre. On remet ce qu'il y avait hors
/// de l'arrondi, melange sur la frange.
struct CoinsBas {
    /// `(x, y, couleur d'avant, part du contenu)`.
    pixels: alloc::vec::Vec<(usize, usize, u32, u8)>,
}

impl CoinsBas {
    fn garde(cadre: crate::gui::windowing::Rect, rayon: u32, clip: crate::gui::windowing::Rect) -> Self {
        let r = rayon as i32;
        let mut coins = CoinsBas { pixels: alloc::vec::Vec::new() };
        let (l, h) = (cadre.width as i32, cadre.height as i32);
        if r == 0 || l < 2 * r || h < 2 * r || clip.bottom() <= cadre.bottom() - r {
            return coins;
        }
        for dy in h - r..h {
            for dx in (0..r).chain(l - r..l) {
                let (x, y) = (cadre.x + dx, cadre.y + dy);
                if x < clip.x.max(0) || y < clip.y.max(0) || x >= clip.right() || y >= clip.bottom() {
                    continue;
                }
                // Le contenu s'arrete un pixel avant le cadre, filet compris.
                let part = crate::gui::graphics::couverture_pixel(dx - 1, dy - 1, l - 2, h - 2, r - 1);
                if part < 255 {
                    coins.pixels.push((x as usize, y as usize, fb::get_pixel_rgb(x as usize, y as usize), part));
                }
            }
        }
        coins
    }

    fn rend(self) {
        for (x, y, avant, part) in self.pixels {
            fb::blend_rect_rgb(x, y, 1, avant, 255 - part);
        }
    }
}

/// Un disque (ou un anneau si `creux > 0`) de rayon `r`, centre sur un coin de
/// pixel, lisse par 16 echantillons par pixel. En entiers : unite = 1/8 px.
fn disque_lisse(cx: i32, cy: i32, r: i32, creux: i32, couleur: u32, opacite: u32) {
    for dy in -r..r {
        for dx in -r..r {
            let mut dedans = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let (x, y) = (dx * 8 + sx * 2 + 1, dy * 8 + sy * 2 + 1);
                    let d2 = x * x + y * y;
                    if d2 <= r * r * 64 && d2 >= creux * creux * 64 {
                        dedans += 1;
                    }
                }
            }
            if dedans > 0 {
                fb::blend_rect_rgb((cx + dx).max(0) as usize, (cy + dy).max(0) as usize, 1,
                    couleur, (opacite * dedans / 16) as u8);
            }
        }
    }
}

fn draw_window_controls(outer: crate::gui::windowing::Rect,
    hover: crate::gui::windowing::HitRegion, focused: bool) {
    use crate::gui::windowing::{close_button_rect, maximize_button_rect,
        minimize_button_rect, HitRegion, WINDOW_CHROME};
    use crate::gui::atelier::theme as t;
    let buttons = [
        (close_button_rect(outer, WINDOW_CHROME), HitRegion::Close, t::FEU_ROUGE),
        (minimize_button_rect(outer, WINDOW_CHROME), HitRegion::Minimize, t::FEU_JAUNE),
        (maximize_button_rect(outer, WINDOW_CHROME), HitRegion::Maximize, t::FEU_VERT)];
    // BOUCHAUD_VISUELS_FEUX_V1 : portage de `janelas/src/mj1.rs` (theme Tahoe) --
    // disque de 14 px, cerclage noir a 12 %, symbole noir a 55 % au survol,
    // fleches diagonales pour l'agrandissement. Fenetre inactive en apparence
    // sombre : blanc a 22 % ; claire : noir a 18 %.
    let sombre = crate::gui::atelier::reglages::apparence()
        == crate::gui::atelier::theme::Apparence::Sombre;
    for (rect, region, vive) in buttons {
        let survole = hover == region;
        let cx = rect.x + rect.width as i32 / 2;
        let cy = rect.y + rect.height as i32 / 2;
        let (teinte, a) = if focused || survole { (vive, 255) }
            else if sombre { (0xffffff, 56) } else { (0x000000, 46) };
        disque_lisse(cx, cy, 7, 0, teinte, a);
        disque_lisse(cx, cy, 7, 6, 0x000000, 31);
        if !survole {
            continue;
        }
        let mut point = |dx: i32, dy: i32| {
            fb::blend_rect_rgb((cx + dx).max(0) as usize, (cy + dy).max(0) as usize, 1, 0x000000, 140)
        };
        match region {
            HitRegion::Minimize => for dx in -3..=3 { point(dx, 0) },
            // Les deux triangles de `mj1.rs` : en haut a gauche et en bas a
            // droite, separes par la diagonale.
            HitRegion::Maximize => for dy in -3..=3i32 {
                for dx in -3..=3i32 {
                    if (dx + dy).abs() >= 2 { point(dx, dy) }
                }
            },
            _ => for o in -3..=3 {
                point(o, o);
                if o != 0 { point(o, -o) }
            },
        }
    }
}

// ─── Clients ring 3 ────────────────────────────────────────────────────────

/// Compose la surface d'un client dans sa fenetre, ou son ecran de demarrage.
///
/// Le gestionnaire de fenetres redessine tout le bureau a chaque trame : la
/// zone utile est recopiee sous la DECOUPE de la trame : le rectangle de degat
/// decide s'il faut recomposer, et la decoupe decide de combien. Sans elle, une
/// fenetre de navigateur coutait 664 400 pixels a chaque trame, y compris quand
/// seul le curseur avait bouge.
/// Pixels de clients recopies par le PROCESSEUR dans le bureau (le chemin
/// que le compositeur GPU supprime) : la preuve chiffree du delestage.
static PIXELS_CLIENT_CPU: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub(crate) fn pixels_client_copies_par_le_processeur() -> u64 {
    PIXELS_CLIENT_CPU.load(core::sync::atomic::Ordering::Relaxed)
}

// Un SEUL site de lecture de la face (P10+.3c).
pub(crate) fn copie_face_client(
    client: &crate::gui::client::Client, y: usize, zy: i32,
    colonne: usize, destination: &mut [u32],
) {
    // `zy` est negatif quand le haut de la fenetre sort de l'ecran.
    let Ok(ligne) = usize::try_from(y as i32 - zy) else { return };
    let pris = destination.len();
    client.surface.copie_ligne_de(client.face(), ligne, colonne, pris, destination);
    client.note_lecture(destination);
}

pub(crate) fn compose_client(w: &Win, client: &crate::gui::client::Client) {
    use crate::gui::client::Etat;
    let zone = crate::gui::window::zone_utile(w);
    if zone.largeur == 0 || zone.hauteur == 0 {
        return;
    }
    let maintenant = crate::kernel::timer::monotonic_ms();
    if client.etat == Etat::Demarrage {
        dessine_demarrage(&zone, &client.titre, &client.jauge, maintenant);
        return;
    }

    // La meme borne que la promesse d'opacite de `draw_window` : les deux
    // doivent decrire le MEME rectangle, sinon l'un peint un fond que l'autre
    // recouvre, ou pire, laisse a decouvert ce que personne ne peint.
    let (peinte_l, peinte_h) = client.composable();
    let hauteur = (zone.hauteur as usize).min(peinte_h) as i32;
    let largeur = (zone.largeur as usize).min(peinte_l) as i32;

    // BOUCHAUD_GUI_CLIP_V1
    //
    // Cette recopie ne passe pas par les primitives de dessin : elle ecrit des
    // lignes entieres par `copy_from_slice`, ce qui est justement ce qui la
    // rend rapide. Elle doit donc appliquer la decoupe elle-meme.
    //
    // Ce qu'elle coutait sans : 1100x604, soit 664 400 pixels a CHAQUE trame,
    // pour une fenetre de navigateur -- davantage que le fond d'ecran. Et cela
    // meme quand la seule chose qui avait bouge etait le curseur.
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let x_debut = zone.x.max(cx0 as i32);
    let x_fin = (zone.x + largeur).min(cx1 as i32);
    let y_debut = zone.y.max(cy0 as i32);
    let y_fin = (zone.y + hauteur).min(cy1 as i32);
    if x_fin <= x_debut || y_fin <= y_debut {
        return;
    }
    // BOUCHAUD_GPU_COMPOSITION_V2 : les morceaux que le GPU pose a cette
    // trame ne sont PAS recopies par le processeur. Il ne reste que ce qui
    // est sous un calque superieur (ombre, dock, curseur...), au pixel.
    use crate::drivers::composition_gpu::{soustrait, R, MORCEAUX_MAX};
    let decoupe = R::neuf(x_debut, y_debut, x_fin - x_debut, y_fin - y_debut);
    let mut morceaux = [R::default(); MORCEAUX_MAX * 2];
    let n = match crate::gui::composition::morceaux_gpu(w.id.get()) {
        Some((gpu, ng)) => match soustrait(decoupe, &gpu[..ng], &mut morceaux) {
            Some(n) => n,
            None => { morceaux[0] = decoupe; 1 }
        },
        None => { morceaux[0] = decoupe; 1 }
    };
    let mut copies = 0u64;
    for m in &morceaux[..n] {
        let (mx0, my0) = (m.x as usize, m.y as usize);
        let (largeur_m, hauteur_m) = (m.l as usize, m.h as usize);
        // Colonne de depart DANS la surface : la decoupe peut couper a gauche.
        let colonne = (m.x - zone.x) as usize;
        for y in my0..my0 + hauteur_m {
            let destination = fb::ligne_mut(mx0, y, largeur_m);
            if destination.is_empty() {
                continue;
            }
            // La FACE uniquement.
            copie_face_client(client, y, zone.y, colonne, destination);
        }
        copies += (largeur_m * hauteur_m) as u64;
    }
    fb::note_pixels_dessines(copies);
    PIXELS_CLIENT_CPU.fetch_add(copies, core::sync::atomic::Ordering::Relaxed);

    // BOUCHAUD_P19_BROWSER_LOADING_SINGLE_OWNER_V1
    // Ne JAMAIS superposer une jauge OS aux pixels de WebContent :
    // BouchaudChrome.h possede l'indicateur unique sous la barre URL.
    // Les mesures Jauge sont conservees dans le client pour la telemetrie.
}

// ─── Jauge de chargement ───────────────────────────────────────────────────
//
// BOUCHAUD_C13_JAUGE_DE_CHARGEMENT_V1
//
// « Au bout de combien de temps la page charge-t-elle ? » n'avait aucune
// reponse a l'ecran : ni barre, ni chiffre, ni meme un signe que quelque chose
// se passait. La seule facon de le savoir etait de chronometrer l'ecran a la
// main.
//
// Deux traits, dessines par ce module :
//
//   * une barre de trois pixels en haut de la zone utile, qui avance ;
//   * la duree, en clair, dans la barre de titre (voir `draw_window`).
//
// La machine a etats qui decide de tout cela est `gui::jauge`, pure et testee
// sur l'hote. Ici il n'y a que du dessin.

/// Hauteur de la barre, en pixels.
pub(crate) const JAUGE_H: usize = 3;

// BOUCHAUD_P19_BROWSER_LOADING_SINGLE_OWNER_V1 : l ancienne jauge
// graphique d application est retiree. Seule la jauge de DEMARRAGE demeure.

/// La duree de chargement, en clair, a droite du titre de la fenetre.
///
/// Rendue dans la barre de titre et non sur la page : un indicateur qui
/// recouvre le contenu pendant qu'on essaie de le lire est un defaut, pas une
/// fonctionnalite.
fn dessine_duree_chargement(w: &Win, origine: usize, apres_titre: usize,
    premier_bouton: usize, ligne: usize) {
    let App::Navigateur { client } = &w.app else { return };
    if !client.jauge.visible() {
        return;
    }
    let maintenant = crate::kernel::timer::monotonic_ms();
    let duree = crate::gui::jauge::formate_duree(client.jauge.duree_affichee_ms(maintenant));
    let texte = duree.as_str();
    let debut = (origine + apres_titre).max(origine) + 10;
    // On n'ecrit RIEN plutot que d'ecrire sous les boutons : un debord interdit
    // tout culling par rectangle, et la duree passerait sous la croix.
    if debut + fb::text_width(texte, 11.0, false) + 6 > premier_bouton {
        return;
    }
    let couleur = if client.jauge.phase() == crate::gui::jauge::Phase::Termine {
        crate::gui::theme::COLOR_SUCCESS
    } else {
        crate::gui::theme::COLOR_TEXT_SECONDARY
    };
    fb::draw_text_prop(debut, ligne, texte, couleur, 11.0, false);
}

/// Ecran d'attente dessine **dans la fenetre** du client.
///
/// BOUCHAUD_GUI_CLIENT_GENERIQUE_V1 : le MEME ecran pour toute application
/// ring 3 (Ladybird, DOOM, tout client futur) : le nom de l'application et un
/// chronometre, rien d'autre. Il ne parle plus « de Qt, Python et du
/// renderer » : c'etait l'ecran du navigateur, et DOOM l'affichait. La
/// fenetre existe des le double clic, la barre des taches et l'horloge
/// continuent, et la premiere trame du client remplace ce dessin.
fn dessine_demarrage(zone: &crate::gui::protocole::Rect, titre: &str,
    jauge: &crate::gui::jauge::Jauge, maintenant: u64) {
    let zx = zone.x.max(0) as usize;
    let zy = zone.y.max(0) as usize;
    let zl = zone.largeur as usize;
    let zh = zone.hauteur as usize;

    fb::fill_rect_rgb(zx, zy, zl, zh, 0x000B_1220);

    let largeur = 420usize.min(zl);
    let hauteur = 120usize.min(zh);
    let x = zx + (zl - largeur) / 2;
    let y = zy + (zh - hauteur) / 2;

    fb::draw_text_prop(x, y, titre, 0x00F3_F6FC, 24.0, true);

    // Le chronometre du demarrage : il CHIFFRE la lenteur au lieu de la
    // cacher, et donne le nombre qu'une optimisation devra faire baisser.
    if largeur > 80 && hauteur > 70 {
        let rail_y = y + 48;
        fb::fill_rect_rgb(x, rail_y, largeur, 3, 0x001E_2E4A);
        let remplie = (largeur * jauge.progression(maintenant) as usize / 100).max(2);
        fb::fill_rect_rgb(x, rail_y, remplie.min(largeur), 3, 0x003D_8BFF);
        let ecoule = crate::gui::jauge::formate_duree(jauge.duree_affichee_ms(maintenant));
        fb::draw_text_prop(x, y + 64, ecoule.as_str(), 0x00B8_C4D9, 14.0, false);
    }
}

// ─── Barre des tâches ──────────────────────────────────────────────────────

/// Dessine la barre des taches.
/// Plus long prefixe de `s` dont le rendu tient dans `largeur` pixels.
///
/// `window::clip` compte des CARACTERES, ce qui n'a pas de sens pour une police
/// proportionnelle : sept caracteres font quarante pixels ou soixante selon le
/// mot. Les libelles debordaient donc de leur bouton -- et un debord interdit
/// tout culling par rectangle, puisque le voisin ecarte emporte les pixels
/// qu'il posait chez l'autre.
fn tronque_a_largeur(s: &str, largeur: usize, px: f32) -> &str {
    if fb::text_width(s, px, false) <= largeur {
        return s;
    }
    let mut fin = 0;
    for (indice, _) in s.char_indices().skip(1) {
        if fb::text_width(&s[..indice], px, false) > largeur {
            break;
        }
        fin = indice;
    }
    &s[..fin]
}

// BOUCHAUD_ATELIER2_DOCK_V1
//
// Le dock d'Atelier 2 : une pastille de verre centree, qui porte la cellule
// Applications, les applications EPINGLEES (lancables meme fermees) et, apres
// un separateur, les fenetres des applications non epinglees. La geometrie --
// agrandissement au survol compris -- est `window::agencement_dock`, la meme
// pour le peintre, l'infobulle, le clic et les degats.
//
// Les etats se lisent sans texte : un point sous une application ouverte, un
// trait d'accent sous celle qui a le focus, un point tenu pour une fenetre
// rangee ; une application lancee depuis le dock rebondit
// (`effets::levee_rebond`).

/// Pictogramme du lanceur dans sa cellule.
fn tuile_applications(ic: crate::gui::atelier::dock::Boite, _ouvert: bool) {
    crate::gui::icones::dessine(crate::gui::icones::LANCEUR, ic.x.max(0) as usize,
        ic.y.max(0) as usize, ic.w as usize);
}

/// Pastille a l'initiale, pour une application sans image : une cellule vide
/// ne se distinguerait pas d'un trou.
fn tuile_initiale(ic: crate::gui::atelier::dock::Boite, titre: &str) {
    let p = crate::gui::atelier::reglages::palette();
    let r = crate::gui::windowing::Rect::new(ic.x, ic.y, ic.w as u32, ic.h as u32);
    crate::gui::atelier::matiere::pave(r, (ic.w * 26 / 100) as u32, p.accent, 255);
    let initiale: String = titre.chars().take(1).collect();
    let corps = ic.w as f32 * 0.45;
    let lw = fb::text_width(&initiale, corps, true) as i32;
    fb::draw_text_prop((ic.x + (ic.w - lw) / 2).max(0) as usize,
        (ic.y + (ic.h - corps as i32) / 2 - 1).max(0) as usize, &initiale, 0xffffff, corps, true);
}

/// La fenetre designee par la cellule « autre » `i` du dock.
pub(crate) fn fenetre_autre(wins: &[Win], i: usize) -> Option<usize> {
    window::fenetres_autres(wins).nth(i)
}

/// La fenetre la plus haute de l'application epinglee `k`, s'il y en a une.
pub(crate) fn fenetre_epinglee(wins: &[Win], k: usize) -> Option<usize> {
    wins.iter().rposition(|w| window::epingle_de(w) == Some(k))
}

/// La cellule du dock sous le pointeur. LA definition du clic et du survol.
pub(crate) fn cible_dock(wins: &[Win], mx: i32, my: i32) -> Option<crate::gui::atelier::dock::Cible> {
    if !window::dock_visible() || my < fb::height() as i32 - crate::gui::atelier::dock::HAUTEUR_ZONE as i32 {
        return None;
    }
    window::agencement_dock(wins, mx, my).cible_sous(mx, my)
}

/// Libelle de l'infobulle d'une cible.
fn libelle_cible(wins: &[Win], cible: crate::gui::atelier::dock::Cible) -> String {
    use crate::gui::atelier::dock::Cible;
    match cible {
        Cible::Applications => String::from("Applications"),
        Cible::Epingle(k) => String::from(window::epingles().nth(k).map_or("", |e| e.0)),
        Cible::Fenetre(i) => match fenetre_autre(wins, i).and_then(|i| wins.get(i)) {
            Some(w) => {
                let titre: String = w.title.chars().take(40).collect();
                if w.min { format!("{} (r\u{e9}duite)", titre) } else { titre }
            }
            None => String::new(),
        },
    }
}

/// L'infobulle du dock sous le pointeur : sa cible et sa boite. Une seule
/// definition pour le plan de scene, l'invalidation et le peintre.
pub(crate) fn infobulle_dock(wins: &[Win], mx: i32, my: i32)
    -> Option<(crate::gui::atelier::dock::Cible, crate::gui::atelier::dock::Boite)>
{
    use crate::gui::atelier::dock;
    let (l, h) = (fb::width() as u32, fb::height() as u32);
    if !window::dock_visible() || my < h as i32 - dock::HAUTEUR_ZONE as i32 {
        return None;
    }
    let a = window::agencement_dock(wins, mx, my);
    let cible = a.cible_sous(mx, my)?;
    let r = dock::rang(a.contenu, cible)?;
    let texte = fb::text_width(&libelle_cible(wins, cible), CORPS_INFOBULLE, false) as i32;
    Some((cible, dock::infobulle(&a, l, h, r, texte)))
}

const CORPS_INFOBULLE: f32 = 12.0;

/// Peint l'infobulle du dock (calque `Element::Infobulle`).
pub(crate) fn draw_infobulle(wins: &[Win], mx: i32, my: i32) {
    use crate::gui::atelier::{matiere, mouvement::PLEIN};
    let p = crate::gui::atelier::reglages::palette();
    let Some((cible, b)) = infobulle_dock(wins, mx, my) else { return };
    let progression = crate::gui::atelier::effets::survol(cible);
    let fond = (p.infobulle_opacite as u32 * progression / PLEIN) as u8;
    if fond == 0 {
        return;
    }
    let r = crate::gui::windowing::Rect::new(b.x, b.y, b.w as u32, b.h as u32);
    matiere::pave(r, 8, p.infobulle, fond);
    let texte = libelle_cible(wins, cible);
    // Texte opaque : la police n'a pas d'opacite propre. Il n'apparait qu'a
    // mi-fondu, quand le fond est assez dense pour le porter.
    if progression * 2 >= PLEIN {
        fb::draw_text_prop((b.x + crate::gui::atelier::dock::INFOBULLE_REMBOURRAGE) as usize,
            (b.y + 5) as usize, &texte, p.infobulle_encre, CORPS_INFOBULLE, false);
    }
}

/// BOUCHAUD_RENDU_SUIVI_V1 : l'etat que `draw_taskbar` va peindre -- geometrie
/// agrandie, rebonds, fenetres ouvertes ou rangees -- et son rectangle.
pub(crate) fn etat_dock(wins: &[Win], menu_open: bool, mx: i32, my: i32)
    -> (u64, crate::gui::atelier::dock::Boite) {
    use crate::gui::atelier::dock::Cible;
    use crate::gui::degats::mele;
    let h = fb::height() as u32;
    let a = window::agencement_dock(wins, mx, my);
    let mut e = mele(0xcbf2_9ce4_8422_2325, menu_open as i64);
    for v in a.traits() {
        e = mele(e, v as i64);
    }
    for r in 0..a.n {
        match crate::gui::atelier::dock::cible_de_rang(a.contenu, r) {
            Cible::Applications => {}
            Cible::Epingle(k) => {
                e = mele(e, crate::gui::atelier::effets::levee_rebond(k) as i64);
                for w in wins.iter().filter(|w| window::epingle_de(w) == Some(k)) {
                    e = mele(e, 1 + w.min as i64);
                }
            }
            Cible::Fenetre(i) => {
                if let Some(w) = fenetre_autre(wins, i).map(|i| &wins[i]) {
                    e = mele(mele(e, w.id.get() as i64), w.min as i64);
                }
            }
        }
    }
    (e, a.empreinte(h))
}

pub(crate) fn draw_taskbar(wins: &[Win], menu_open: bool, mx: i32, my: i32) {
    if crate::gui::smooth::prete() { return crate::gui::smooth::dessine(); }
    use crate::gui::atelier::{dock, dock::Cible, matiere};
    let p = crate::gui::atelier::reglages::palette();
    let h = fb::height() as u32;
    let a = window::agencement_dock(wins, mx, my);
    // BOUCHAUD_ATELIER_VERSION_V1 : l'indicateur, sauf s'il chevaucherait le
    // dock (beaucoup de fenetres sur un petit ecran : le dock a la priorite).
    let e = a.empreinte(h);
    // BOUCHAUD_GFX_CULLING_AMONT_V1 : un degat dans la bande qui ne touche pas
    // le dock (ses cotes) n'a rien a peindre ici -- le fond l'a deja fait.
    if !fb::decoupe_touche(e.x.max(0) as usize, e.y.max(0) as usize, e.w.max(0) as usize,
        e.h.max(0) as usize) {
        return;
    }
    let plaque = crate::gui::windowing::Rect::new(a.cadre.x, a.cadre.y,
        a.cadre.w as u32, a.cadre.h as u32);
    // Son ombre s'arrete a la pastille : elle ne la salit pas.
    let pastille = window::ilot(crate::gui::atelier::ilots::Ilot::Pastille);
    matiere::ombre_verre(plaque, dock::RAYON, pastille.x + pastille.w);
    matiere::plaque_dock(plaque, dock::RAYON);

    // Separateur : un filet vertical court, centre.
    if let Some(sx) = a.separateur {
        for y in a.cadre.y + 14..a.cadre.y + a.cadre.h - 14 {
            fb::blend_rect_rgb(sx.max(0) as usize, y.max(0) as usize, 1, p.encre, 0x38);
        }
    }

    let focus = indice_focus(wins).filter(|&i| !wins[i].min);
    for r in 0..a.n {
        let cible = dock::cible_de_rang(a.contenu, r);
        let levee = match cible {
            Cible::Epingle(k) => crate::gui::atelier::effets::levee_rebond(k),
            _ => 0,
        };
        let ic = a.icone(r, levee, h);
        // Les tuiles portent leur marge dans l'image. Tailles
        // quantifiees a 4 px : l'agrandissement reste lisse et le cache
        // d'icones reduites reste petit.
        let cote = ((ic.w + 2) / 4) * 4;
        let ic = dock::Boite { x: ic.x + (ic.w - cote) / 2, y: ic.y + (ic.h - cote),
            w: cote, h: cote };
        let c = a.cellule(r);
        let haut = ic.y.min(c.y);
        if !fb::decoupe_touche(c.x.max(0) as usize, haut.max(0) as usize, c.w.max(0) as usize,
            (a.cadre.y + a.cadre.h - haut).max(0) as usize) {
            continue;
        }
        // (fenetres de la cellule, l'une a-t-elle le focus, toutes rangees ?)
        let (ouvertes, active, rangees) = match cible {
            Cible::Applications => {
                tuile_applications(ic, menu_open);
                (0, false, false)
            }
            Cible::Epingle(k) => {
                if let Some(icone) = window::epingles().nth(k).and_then(|e| crate::gui::icones::pour_kind(e.1)) {
                    crate::gui::icones::dessine(icone, ic.x.max(0) as usize, ic.y.max(0) as usize,
                        ic.w as usize);
                }
                let mut n = 0;
                let mut toutes_rangees = true;
                for w in wins.iter().filter(|w| window::epingle_de(w) == Some(k)) {
                    n += 1;
                    toutes_rangees &= w.min;
                }
                (n, focus.is_some_and(|f| window::epingle_de(&wins[f]) == Some(k)), toutes_rangees)
            }
            Cible::Fenetre(i) => {
                let Some(wi) = fenetre_autre(wins, i) else { continue };
                let w = &wins[wi];
                let (x, y, cote) = (ic.x.max(0) as usize, ic.y.max(0) as usize, ic.w as usize);
                match icone_fenetre(w) {
                    Some(icone) => icone.dessine(x, y, cote),
                    None => tuile_initiale(ic, &w.title),
                }
                (1, focus == Some(wi), w.min)
            }
        };
        if ouvertes > 0 {
            // Un trait sous l'icone : long et d'accent pour l'active, pale
            // quand toutes ses fenetres sont rangees.
            let b = a.indicateur(r, if active { dock::TRAIT_ACTIF } else { dock::POINT });
            matiere::pave(rect_de(b), 1, if active { p.accent } else { p.indicateur },
                if rangees { 0x60 } else { 0xd0 });
        }
    }
}

// ─── Menu Applications ─────────────────────────────────────────────────────

/// La carte des applications (BOUCHAUD_ILOTS_V1) : la recherche, la grille, les
/// reglages et l'arret. Geometrie : `atelier::lanceur`, la meme que le clic.
fn draw_lanceur(mx: i32, my: i32) {
    use crate::gui::atelier::{lanceur, matiere};
    let p = crate::gui::atelier::reglages::palette();
    let carte = window::carte_lanceur();
    matiere::plaque_verre(rect_de(carte), lanceur::RAYON, p.verre_panneau);
    let champ = lanceur::champ(carte);
    matiere::pave(rect_de(champ), 14, p.encre, if champ.contient(mx, my) { 36 } else { 22 });
    crate::gui::atelier::assets::pose_masque(crate::gui::atelier::assets::SYMBOLE_RECHERCHE_18,
        (champ.x + 14) as usize, (champ.y + champ.h / 2 - 9) as usize, p.encre_douce, 0xff);
    fb::draw_text_prop((champ.x + 44) as usize, (champ.y + 15) as usize,
        "Rechercher une application ou un fichier", p.encre_douce, 14.0, false);
    fb::draw_text_prop((champ.x + 6) as usize, (champ.y + champ.h + 14) as usize, "Applications",
        p.encre_douce, 13.0, true);
    let integrees = window::applications();
    let installees = crate::gui::bibliotheque::liste();
    let survol = window::ligne_menu_survolee(mx, my);
    let cote = lanceur::ICONE;
    for i in 0..integrees + installees.len() {
        let c = lanceur::cellule(carte, i);
        if survol == Some(i) {
            matiere::pave(crate::gui::windowing::Rect::new(c.x + 4, c.y, (c.w - 8) as u32,
                (c.h - 6) as u32), 16, p.encre, 26);
        }
        let (x, y) = ((c.x + (c.w - cote) / 2).max(0) as usize, (c.y + 8).max(0) as usize);
        let nom: &str = if i < integrees {
            let (nom, kind) = &MENU[i];
            if let Some(icone) = crate::gui::icones::pour_kind(*kind) {
                crate::gui::icones::dessine(icone, x, y, cote as usize);
            }
            nom
        } else {
            let app = &installees[i - integrees];
            icone_installee(app, x, y, cote as usize);
            &app.nom
        };
        let nom = tronque_a_la_largeur(nom, (c.w - 8) as usize, 12.0, false);
        let w = fb::text_width(&nom, 12.0, false) as i32;
        fb::draw_text_prop((c.x + (c.w - w) / 2).max(0) as usize, (c.y + cote + 14) as usize,
            &nom, p.encre, 12.0, false);
    }
    for (i, nom) in lanceur::BOUTONS.iter().enumerate() {
        let b = lanceur::bouton(carte, i);
        matiere::pave(rect_de(b), 12, p.encre, if b.contient(mx, my) { 44 } else { 22 });
        texte_centre(b, b.y + 9, nom, p.encre, 13.0);
    }
}

/// Une loupe : un anneau et son manche.
fn loupe(cx: i32, cy: i32, r: i32, couleur: u32) {
    disque_lisse(cx, cy, r, r - 2, couleur, 255);
    for pas in 0..r {
        let d = r * 7 / 10 + pas;
        disque_lisse(cx + d, cy + d, 1, 0, couleur, 255);
    }
}

/// BOUCHAUD_VISUELS_RECHERCHE_V1 : la barre Spotlight et ses resultats.
fn draw_recherche(mx: i32, my: i32) {
    use crate::gui::atelier::{matiere, recherche as r};
    let p = crate::gui::atelier::reglages::palette();
    let Some(etat) = crate::gui::recherche::etat() else { return };
    let (l, h) = (fb::width() as i32, fb::height() as i32);
    let cadre = r::panneau(l, h, etat.lignes());
    matiere::plaque_verre(rect_de(cadre), (r::BARRE / 2) as u32, p.verre_panneau);
    loupe(cadre.x + 30, cadre.y + r::BARRE / 2 - 2, 9, p.encre_douce);
    let (texte, couleur) = if etat.requete.est_vide() {
        ("Recherche Spotlight", p.encre_tenue)
    } else {
        (etat.requete.texte(), p.encre)
    };
    fb::draw_text_prop((cadre.x + 54) as usize, (cadre.y + 15) as usize, texte, couleur, 22.0, false);
    if !etat.requete.est_vide() {
        let w = fb::text_width(etat.requete.avant(), 22.0, false) as i32;
        matiere::pave(crate::gui::windowing::Rect::new(cadre.x + 56 + w, cadre.y + 15, 2, 26), 1,
            p.accent, 0xff);
    }
    if etat.resultats.is_empty() && etat.lignes() != 0 {
        let c = r::ligne(l, h, 0);
        fb::draw_text_prop((c.x + 14) as usize, (c.y + 11) as usize,
            "Aucune application ni aucun fichier de ce nom", p.encre_tenue, 15.0, false);
    }
    let survol = window::ligne_menu_survolee(mx, my);
    for (i, e) in etat.resultats.iter().enumerate() {
        let c = r::ligne(l, h, i);
        let choisi = i == etat.choix;
        if choisi || survol == Some(i) {
            matiere::pave(rect_de(c), 12, p.accent, if choisi { 0xff } else { 0x60 });
        }
        let encre = if choisi { p.sur_accent } else { p.encre };
        let (icone, genre) = match &e.quoi {
            crate::gui::recherche::Quoi::Application(crate::gui::window::KIND_VEILLE) => {
                use crate::gui::atelier::assets as a;
                a::pose_masque(a::SYMBOLE_LUNE_18, (c.x + 15) as usize, (c.y + 11) as usize, encre, 0xff);
                (None, "Action")
            }
            crate::gui::recherche::Quoi::Application(kind) =>
                (crate::gui::icones::pour_kind(*kind), "Application"),
            crate::gui::recherche::Quoi::Reglage(..) =>
                (crate::gui::icones::pour_kind(crate::gui::window::KIND_SERVICES), "Réglage"),
            crate::gui::recherche::Quoi::Installee(exec) => {
                if let Some(app) = crate::gui::bibliotheque::liste().iter().find(|a| a.exec == *exec) {
                    icone_installee(app, (c.x + 10) as usize, (c.y + 6) as usize, 28);
                }
                (None, "Application")
            }
            quoi @ (crate::gui::recherche::Quoi::Dossier(_) | crate::gui::recherche::Quoi::Fichier(_)) => {
                let dossier = matches!(quoi, crate::gui::recherche::Quoi::Dossier(_));
                crate::gui::icones::dessine_fichier(&e.nom, dossier, (c.x + 12) as usize, (c.y + 8) as usize, 24);
                (None, if dossier { "Dossier" } else { "Fichier" })
            }
        };
        if let Some(icone) = icone {
            crate::gui::icones::dessine(icone, (c.x + 10) as usize, (c.y + 6) as usize, 28);
        }
        fb::draw_text_prop((c.x + 50) as usize, (c.y + 11) as usize,
            &tronque_a_la_largeur(&e.nom, (c.w - 170).max(0) as usize, 15.0, false), encre, 15.0, false);
        let w = fb::text_width(genre, 12.0, false) as i32;
        fb::draw_text_prop((c.x + c.w - w - 14) as usize, (c.y + 13) as usize, genre,
            if choisi { p.sur_accent } else { p.encre_tenue }, 12.0, false);
    }
}

/// L'icone officielle du paquet. Sans elle, l'initiale, comme dans la barre :
/// jamais d'icone inventee. La Bibliotheque, application du systeme,
/// partage celle de Logiciels.
fn icone_installee(app: &crate::gui::bibliotheque::Installee, x: usize, y: usize, cote: usize) {
    if let Some(png) = &app.icone {
        crate::gui::icones::dessine_externe(png, x, y, cote);
    } else if app.exec == crate::gui::bibliotheque::CHEMIN_BIBLIOTHEQUE {
        if let Some(icone) = crate::gui::icones::pour_kind(window::KIND_LOGICIELS) {
            crate::gui::icones::dessine(icone, x, y, cote);
        }
    } else {
        let c = cote as i32;
        tuile_initiale(crate::gui::atelier::dock::Boite { x: x as i32, y: y as i32, w: c, h: c }, &app.nom);
    }
}

/// L'icone de ce programme, si le lanceur la connait.
pub(crate) fn icone_programme(exec: &str, x: usize, y: usize, cote: usize) {
    if let Some(app) = crate::gui::bibliotheque::liste().iter().find(|a| a.exec == exec) { icone_installee(app, x, y, cote); }
}

/// Le bouton loupe, au bout de la pastille.
pub(crate) fn bouton_recherche() -> window::Rect {
    let b = window::ilot(crate::gui::atelier::ilots::Ilot::Pastille);
    if crate::gui::smooth::prete() { return b; }
    window::Rect { x: b.x + b.w - 40, y: b.y + 4, w: 36, h: b.h - 8 }
}

/// Le nom de l'application active ouvre le menu de sa fenetre. Absent
/// quand aucune fenetre n'a le focus : il n'aurait rien a commander.
pub(crate) fn bouton_menu_fenetre(wins: &[Win]) -> Option<window::Rect> {
    indice_focus(wins)?;
    // Dans la barre de Smooth, il s'ouvre d'un clic droit sur l'application.
    if crate::gui::smooth::prete() { return None; }
    let (m, r) = (bouton_marque(), bouton_recherche());
    Some(window::Rect { x: m.x + m.w, y: m.y, w: r.x - m.x - m.w, h: m.h })
}

fn draw_menu_fenetre(x: i32, agrandie: bool, mx: i32, my: i32) {
    use crate::gui::atelier::{matiere, menu_fenetre as m};
    let p = crate::gui::atelier::reglages::palette();
    matiere::plaque_verre(rect_de(m::panneau(x, window::haut_menu_fenetre())), 10, p.verre_panneau);
    let survol = window::ligne_menu_survolee(mx, my);
    for (i, &action) in m::ACTIONS.iter().enumerate() {
        let c = m::ligne(x, window::haut_menu_fenetre(), i);
        let choisi = survol == Some(i);
        if choisi {
            matiere::pave(rect_de(c), 6, p.accent, 0xff);
        }
        fb::draw_text_prop((c.x + 10) as usize, (c.y + 7) as usize, m::libelle(action, agrandie),
            if choisi { p.sur_accent } else { p.encre }, 14.0, false);
    }
}

pub(crate) fn draw_menu(mx: i32, my: i32) {
    use crate::gui::atelier::{jetons as j, matiere};
    if let Some((x, agrandie)) = window::menu_fenetre() {
        draw_menu_fenetre(x, agrandie, mx, my);
        return;
    }
    if window::recherche_ouverte() {
        draw_recherche(mx, my);
        return;
    }
    if window::lanceur() {
        draw_lanceur(mx, my);
        return;
    }
    let p = crate::gui::atelier::reglages::palette();
    let mr = menu_rect();
    let mxi = mr.x as usize;
    let myi = mr.y as usize;
    let mw = mr.w as usize;

    let cadre = crate::gui::windowing::Rect::new(mr.x, mr.y, mw as u32, mr.h as u32);
    matiere::plaque_verre(cadre, crate::gui::atelier::centre::RAYON, p.verre_panneau);

    // BOUCHAUD_GUI_HOVER_CONTRAT_V1
    //
    // Le survol n'est plus calcule ici. `window::ligne_menu_survolee` est la
    // seule definition, et c'est elle que le gestionnaire de fenetres consulte
    // pour invalider l'ancienne et la nouvelle ligne. Recalculer localement,
    // meme a l'identique, rouvrirait la porte a l'ecart qui laissait une ligne
    // en surbrillance derriere le pointeur.
    let hover_row: Option<usize> = window::ligne_menu_survolee(mx, my);

    // LE SEPARATEUR SE DESIGNE PAR SON LIBELLE, PAS PAR SA POSITION.
    //
    // Il valait `MENU.len() - 1`, avec le commentaire « index de Quitter ».
    // C'etait vrai quand Quitter fermait la liste ; l'ajout de Redemarrer et
    // Eteindre l'a fait designer la derniere entree, et le trait a glisse d'un
    // cran sans que rien ne le dise.
    //
    // La table le dit deja d'elle-meme : « le `kind` est explicite et non
    // deduit de la position ». Le separateur suit la meme regle.
    let sep_idx = MENU
        .iter()
        .position(|(libelle, _)| *libelle == "Quitter")
        .unwrap_or(MENU.len());
    let bande = crate::gui::disposition::BANDE_ACCENT as usize;

    for (i, (item, _kind)) in MENU.iter().enumerate() {
        let iy = myi + MENU_HEADER_H as usize + i * MENU_ITEM_H as usize;

        // Separateur avant Quitter.
        if i == sep_idx {
            fb::blend_rect_rgb(mxi + bande + 6, iy, mw - bande * 2 - 12, p.filet, 0x30);
        }

        // Fond survole : un pave d'accent, comme une selection.
        let survole = hover_row == Some(i);
        if survole {
            let ligne = crate::gui::windowing::Rect::new(
                mr.x + bande as i32, iy as i32 + 2,
                (mw - bande * 2) as u32, MENU_ITEM_H as u32 - 4);
            let teinte = if i >= sep_idx { p.danger } else { p.accent };
            matiere::pave(ligne, j::RAYON_PASTILLE, teinte, 0xff);
        }

        // L'icone de l'application, la meme que sur le bureau et dans le dock.
        // Les entrees d'alimentation portent le symbole du centre de controle.
        let petite = crate::gui::icones::TAILLE_PETITE;
        let image_x = mxi + bande + 8;
        let image_y = iy + (MENU_ITEM_H as usize - petite) / 2;
        match crate::gui::icones::pour_kind(*_kind) {
            Some(icone) => crate::gui::icones::dessine(icone, image_x, image_y, petite),
            None => {
                let teinte = if survole { 0xffffff }
                    else if i == sep_idx { p.danger } else { p.encre_tenue };
                use crate::gui::atelier::assets as a;
                let symbole = match *_kind {
                    window::KIND_ETEINDRE => a::SYMBOLE_ETEINDRE_18,
                    window::KIND_REDEMARRER => a::SYMBOLE_REDEMARRER_18,
                    window::KIND_VEILLE => a::SYMBOLE_LUNE_18,
                    _ => a::SYMBOLE_QUITTER_18,
                };
                a::pose_masque(symbole, image_x, image_y, teinte, 0xff);
            }
        }

        // Texte de l'entree.
        let couleur = if survole {
            0xffffff
        } else if i == sep_idx {
            p.danger
        } else {
            p.encre
        };
        fb::draw_text_prop(
            mxi + bande + 8 + crate::gui::icones::TAILLE_PETITE + 10,
            iy + (MENU_ITEM_H as usize - 12) / 2,
            item,
            couleur,
            12.0,
            survole,
        );
    }
}

// ─── Curseur souris ────────────────────────────────────────────────────────

/// Dessine le curseur souris avec couleur adaptee au fond.
pub(crate) fn draw_cursor(mx: usize, my: usize) {
    const CUR: [u16; 12] = [
        0b0000000000000001,
        0b0000000000000011,
        0b0000000000000111,
        0b0000000000001111,
        0b0000000000011111,
        0b0000000000111111,
        0b0000000001111111,
        0b0000000000001111,
        0b0000000000011011,
        0b0000000000110001,
        0b0000000001100000,
        0b0000000001000000,
    ];
    let px = mx.min(fb::width().saturating_sub(1));
    let py = my.min(fb::height().saturating_sub(1));
    let bg = fb::get_pixel_rgb(px, py);
    let lum = ((bg >> 16 & 0xff) * 299 + (bg >> 8 & 0xff) * 587 + (bg & 0xff) * 114) / 1000;
    let (fill, outline) = if lum > 140 { (0x000000u32, 0xffffffu32) } else { (0xffffffu32, 0x000000u32) };

    // Outline
    for (row, &bits) in CUR.iter().enumerate() {
        for col in 0..12usize {
            if bits & (1 << col) != 0 {
                for (ddy, ddx) in [(-1i32,0i32),(1,0),(0,-1),(0,1)].iter() {
                    let nx = col as i32 + ddx;
                    let ny = row as i32 + ddy;
                    if nx >= 0 && ny >= 0 && (nx as usize) < 12 {
                        let nr = ny as usize;
                        if nr < CUR.len() && CUR[nr] & (1 << nx) == 0 {
                            let px2 = mx + col;
                            let py2 = my + row;
                            if px2 < fb::width() && py2 < fb::height() {
                                fb::pixel_rgb(px2, py2, outline);
                            }
                        }
                    }
                }
            }
        }
    }
    // Fill
    for (row, &bits) in CUR.iter().enumerate() {
        for col in 0..12usize {
            if bits & (1 << col) != 0 && mx + col < fb::width() && my + row < fb::height() {
                fb::pixel_rgb(mx + col, my + row, fill);
            }
        }
    }
}

// ─── Version et mises a jour (BOUCHAUD_ATELIER_VERSION_V1) ─────────────────
//
// L'interpretation est pure (`atelier::version`, testee). Ici : lire les
// sources existantes (image demarree, passage A/B, etat de l'agent OTA), en
// cache, au plus une fois toutes les `PERIODE_RELEVE_VERSION_MS`, depuis le
// tic d'horloge du bureau -- aucune lecture par trame, aucun reseau, aucune
// boucle en plus.

const PERIODE_RELEVE_VERSION_MS: u64 = 5_000;

struct CacheVersion {
    releve_ms: u64,
    releve: Option<crate::gui::atelier::version::Releve>,
    invalide: bool,
}

static VERSION: crate::kernel::sync::SpinLock<CacheVersion> =
    crate::kernel::sync::SpinLock::new(CacheVersion { releve_ms: 0, releve: None, invalide: true });

fn lit_texte(chemin: &str) -> String {
    let noeud = ramfs::fs().resolve(chemin, 0);
    noeud.and_then(crate::fs::backing::contenu)
        .map(|o| String::from_utf8_lossy(&o).into_owned())
        .unwrap_or_default()
}

fn releve_version_frais() -> crate::gui::atelier::version::Releve {
    use crate::gui::atelier::version as v;
    let version = lit_texte("/etc/bouchaud/version");
    let etat = crate::kernel::update::ota::etat_texte();
    let historique = crate::kernel::update::ota::historique_texte();
    let passage = crate::kernel::update::passage();
    let (slot, raison) = match passage {
        Some(p) => (
            Some(if crate::kernel::update::en_recovery() { 'R' }
                 else if p.slot == bouchaud_update_core::Slot::A { 'A' } else { 'B' }),
            String::from(p.raison.texte()),
        ),
        None => (None, String::new()),
    };
    let d = rtc::now_utc();
    let iso = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", d.year, d.month, d.day, d.hour, d.minute, d.second);
    v::interprete(&v::Sources {
        version: &version,
        ota_etat: &etat,
        ota_historique: &historique,
        slot,
        raison: &raison,
        sante: crate::kernel::update::sante_confirmee(),
        maintenant_s: v::secondes_iso(&iso).unwrap_or(0),
        commit_noyau: crate::kernel::blackbox::BUILD_COMMIT,
    })
}

/// Le releve courant (cache).
pub(crate) fn releve_version() -> crate::gui::atelier::version::Releve {
    if let Some(r) = VERSION.lock().releve.clone() {
        return r;
    }
    let r = releve_version_frais();
    VERSION.lock().releve = Some(r.clone());
    r
}

/// Appele au tic d'horloge : relit au plus toutes les 5 s (ou tout de suite
/// apres `invalide_version`) ; `true` si ce qui s'affiche a change.
pub(crate) fn version_a_change(maintenant_ms: u64) -> bool {
    {
        let c = VERSION.lock();
        if !c.invalide && c.releve.is_some()
            && maintenant_ms.wrapping_sub(c.releve_ms) < PERIODE_RELEVE_VERSION_MS {
            return false;
        }
    }
    let neuf = releve_version_frais();
    let mut c = VERSION.lock();
    c.releve_ms = maintenant_ms;
    c.invalide = false;
    let change = c.releve.as_ref() != Some(&neuf);
    c.releve = Some(neuf);
    change
}

/// Force la relecture au prochain tic (apres « Verifier »).
pub(crate) fn invalide_version() {
    VERSION.lock().invalide = true;
}

/// Largeur et hauteur de l'indicateur, en bas a droite.
const INDICATEUR_L: i32 = 220;
const INDICATEUR_H: i32 = 40;

/// La boite de l'indicateur : peintre ET test de clic.
pub(crate) fn indicateur_version() -> window::Rect {
    let (l, h) = (fb::width() as i32, fb::height() as i32);
    let zone = crate::gui::disposition::HAUTEUR_ZONE_DOCK as i32;
    window::Rect {
        x: (l - INDICATEUR_L - 12).max(0),
        y: h - zone + (zone - INDICATEUR_H) / 2,
        w: INDICATEUR_L,
        h: INDICATEUR_H,
    }
}

/// Un trait de 2 px de `(x0, y0)` a `(x1, y1)` (marques de la pastille).
fn trait_marque(x0: i32, y0: i32, x1: i32, y1: i32, couleur: u32) {
    let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
    for k in 0..=n {
        let x = x0 + (x1 - x0) * k / n;
        let y = y0 + (y1 - y0) * k / n;
        fb::blend_rect_rgb(x.max(0) as usize, y.max(0) as usize, 2, couleur, 0xff);
        fb::blend_rect_rgb(x.max(0) as usize, (y + 1).max(0) as usize, 2, couleur, 0xff);
    }
}

/// La pastille d'etat : couleur ET forme (coche, croix, fleche, « ! », « ? »).
fn pastille_etat(etat: crate::gui::atelier::version::Etat, x: i32, y: i32) {
    use crate::gui::atelier::version::Etat;
    const D: i32 = 16;
    crate::gui::atelier::matiere::pave(crate::gui::windowing::Rect::new(x, y, D as u32, D as u32),
        (D / 2) as u32, etat.couleur(), 0xff);
    let blanc = 0xffffff;
    match etat {
        Etat::AJour => { trait_marque(x + 4, y + 8, x + 7, y + 11, blanc); trait_marque(x + 7, y + 11, x + 12, y + 4, blanc); }
        Etat::Disponible => { trait_marque(x + 4, y + 4, x + 11, y + 11, blanc); trait_marque(x + 11, y + 4, x + 4, y + 11, blanc); }
        Etat::EnCours => { trait_marque(x + 7, y + 3, x + 7, y + 11, blanc); trait_marque(x + 4, y + 8, x + 7, y + 11, blanc); trait_marque(x + 10, y + 8, x + 7, y + 11, blanc); }
        Etat::Degrade | Etat::Inconnu => {
            let s = if etat == Etat::Degrade { "!" } else { "?" };
            let lw = fb::text_width(s, 12.0, true) as i32;
            fb::draw_text_prop((x + (D - lw) / 2).max(0) as usize, (y + 1).max(0) as usize, s, blanc, 12.0, true);
        }
    }
}

/// Peint l'indicateur compact (appele par `draw_taskbar`, avant sa propre
/// decoupe : la zone de l'indicateur n'est pas celle du dock).
fn dessine_indicateur_version() {
    use crate::gui::atelier::{jetons as j, matiere};
    let i = indicateur_version();
    if !fb::decoupe_touche(i.x.max(0) as usize, i.y.max(0) as usize, i.w as usize, i.h as usize) {
        return;
    }
    let r = releve_version();
    matiere::plaque_verre(crate::gui::windowing::Rect::new(i.x, i.y, i.w as u32, i.h as u32),
        j::RAYON_CELLULE, j::VERRE_DOCK);
    pastille_etat(r.etat, i.x + 10, i.y + (i.h - 16) / 2);
    let petit = j::CORPS_BARRE - 1.0;
    let (ligne1, ligne2) = r.lignes_badge(crate::VERSION, crate::PROFIL);
    let largeur = (i.w - 40).max(0) as usize;
    let ligne1 = tronque_a_la_largeur(&ligne1, largeur, petit - 1.0, true);
    let ligne2 = tronque_a_la_largeur(&ligne2, largeur, petit - 1.0, false);
    fb::draw_text_prop((i.x + 34) as usize, (i.y + 5) as usize, &ligne1, j::ENCRE, petit - 1.0, true);
    fb::draw_text_prop((i.x + 34) as usize, (i.y + 21) as usize, &ligne2, j::ENCRE_DOUCE,
        petit - 1.0, false);
}


/// Coupe `texte` pour qu'il tienne dans `largeur` pixels, avec « … ».
pub(crate) fn tronque_a_la_largeur(texte: &str, largeur: usize, corps: f32, gras: bool) -> String {
    if fb::text_width(texte, corps, gras) <= largeur {
        return String::from(texte);
    }
    let mut t: String = String::from(texte);
    while !t.is_empty() {
        t.pop();
        let essai = format!("{}\u{2026}", t.trim_end());
        if fb::text_width(&essai, corps, gras) <= largeur {
            return essai;
        }
    }
    String::new()
}
