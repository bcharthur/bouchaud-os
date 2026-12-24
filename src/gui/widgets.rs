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
    if crate::gui::visuels_widgets::prets() {
        return crate::gui::visuels_widgets::CARTES.iter()
            .map(|c| (x as i32 + c.0, y as i32 + c.1, c.2 as i32, c.3 as i32)).collect();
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
    if crate::gui::visuels_widgets::prets() {
        let (x, y, _, _) = widget_rect();
        crate::gui::visuels_widgets::dessine(x, y);
        return;
    }
    let dt = rtc::maintenant_lisse();
    let x = fb::width().saturating_sub(WIDGET_L + WIDGET_MARGE) as i32;
    let y = (BAR_H + WIDGET_MARGE) as i32;
    let cote = WIDGET_H as i32;
    for k in 0..2 {
        let carte = Rect::new(x + k * (cote + WIDGET_ECART), y, cote as u32, cote as u32);
        matiere::plaque_dock(carte, 26);
    }
    // Horloge : cadran sombre, douze chiffres, aiguilles.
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

    // Calendrier : mois en rouge, grille, jour entoure.
    let gx = x + cote + WIDGET_ECART;
    let mois = MOIS_LONGS[(dt.month.clamp(1, 12) - 1) as usize];
    fb::draw_text_prop((gx + 16) as usize, (y + 12) as usize, mois, 0xff6961, 13.0, true);
    let pas = (cote - 24) / 7;
    for (i, lettre) in ["L", "M", "M", "J", "V", "S", "D"].iter().enumerate() {
        let w = fb::text_width(lettre, 11.0, true) as i32;
        fb::draw_text_prop((gx + 12 + i as i32 * pas + (pas - w) / 2) as usize,
            (y + 34) as usize, lettre, 0xc8ccf0, 11.0, true);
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
            disque_lisse(jx, jy + 7, 9, 0, 0xff453a, 255);
        }
        let texte = format!("{}", jour);
        let w = fb::text_width(&texte, 11.0, true) as i32;
        let couleur = if col >= 5 && jour != dt.day as u32 { 0xb4b8e0 } else { 0xffffff };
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

/// Barre superieure seule. `centre_ouvert` et le pointeur decident du voile
/// pose sur le bouton du centre de controle.
pub(crate) fn draw_barre_haute(wins: &[Win], centre_ouvert: bool, menu_barre: bool, mx: i32, my: i32) {
    draw_topbar(centre_ouvert, bouton_centre().hit(mx, my), wins, menu_barre,
        bouton_marque().hit(mx, my));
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
    draw_topbar(false, false, wins, false, false);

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

/// Ligne de base du texte dans une barre de `BAR_H` pixels.
fn ligne_texte_barre(sommet: usize) -> usize {
    sommet + (BAR_H - CORPS_BARRE as usize) / 2 - 1
}

/// Fond commun aux deux barres : degrade vertical plus filet de separation.
///
/// `filet_en_bas` distingue la barre du haut -- dont la bordure regarde le
/// bureau, donc vers le bas -- de celle du bas.
fn fond_de_barre(sommet: usize, filet_en_bas: bool) {
    for ligne in 0..BAR_H {
        let couleur = lerp_color(
            crate::gui::theme::COLOR_SURFACE_ELEVATED,
            crate::gui::theme::COLOR_SURFACE,
            if filet_en_bas { ligne } else { BAR_H - 1 - ligne },
            BAR_H,
        );
        fb::fill_rect_rgb(0, sommet + ligne, fb::width(), 1, couleur);
    }
    let filet = if filet_en_bas { sommet + BAR_H - 1 } else { sommet };
    fb::fill_rect_rgb(0, filet, fb::width(), 1, crate::gui::theme::COLOR_BORDER);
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

// BOUCHAUD_ATELIER_BARRE_HAUTE_V2
//
// Une barre de verre, pas un tableau de bord. A gauche la marque, au centre la
// date et l'heure, a droite UN bouton : l'etat du lien et le glyphe du centre
// de controle, qui l'ouvre.
//
// Ce qui n'y est plus, et pourquoi :
//   * les menus « Fichiers, Edition, Affichage, Aller, Aide » de l'increment 1
//     etaient INERTES -- aucune commande derriere. Une commande visuelle qui
//     ne fait rien est retiree, pas decoree ;
//   * le compteur de trames ne s'affiche qu'en mode diagnostic
//     (`atelier::reglages`, bascule dans le centre ou `BO_ATELIER_DIAGNOSTIC=1`).
//     Il reste dans la mise en page unique, et dans chaque ligne du journal ;
//   * Wi-Fi, son, notifications et recherche n'ont ni pilote ni service : la
//     barre ne montre pas d'icone pour eux. Le centre le dit en toutes lettres.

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
/// l'application (« Notes », « Ladybird »), pas le titre de sa fenetre. Sans
/// fenetre, le systeme lui-meme.
pub(crate) fn application_active(wins: &[Win]) -> &'static str {
    let Some(i) = indice_focus(wins) else { return "Bouchaud OS" };
    let w = &wins[i];
    if let Some(e) = window::epingle_de(w) {
        return window::EPINGLES[e].0;
    }
    match &w.app {
        App::Rustpad { .. } => "Rustpad",
        App::Insights => "Insights",
        App::Doom { .. } => "DOOM",
        _ => "Application",
    }
}

/// Le titre de la fenetre active, borne : ce que la barre peut montrer en plus
/// du nom de l'application (un document, une page).
fn titre_fenetre_active(wins: &[Win]) -> Option<&str> {
    let w = &wins[indice_focus(wins)?];
    let nom = application_active(wins);
    (w.title.as_str() != nom && !w.title.is_empty()).then_some(w.title.as_str())
}

// BOUCHAUD_ATELIER2_BARRE_HAUTE_V1
//
// Une barre de verre fine, a la maniere d'un bureau moderne, mais aux couleurs
// de Bouchaud :
//   * a gauche, la MARQUE (les ondes du fond, dans une tuile d'accent) -- elle
//     ouvre le menu Applications --, puis le nom de l'application active en
//     gras et, plus discret, le titre de sa fenetre ;
//   * a droite, remplie de la DROITE vers la gauche : le bouton du centre de
//     controle (etat du lien + glyphe), puis la date et l'heure, puis le
//     compteur de trames en mode diagnostic.
// Le son et la batterie n'ont ni pilote ni service : aucune icone pour eux
// (le centre le dit). Une commande visuelle qui ne fait rien n'est pas peinte.
fn draw_topbar(centre_ouvert: bool, survol_bouton: bool, wins: &[Win], menu_barre: bool,
    survol_marque: bool) {
    use crate::gui::atelier::jetons as j;
    let p = crate::gui::atelier::reglages::palette_barre();
    crate::gui::atelier::matiere::barre_visuels(fb::width(), BAR_H);
    let corps = j::CORPS_BARRE;
    let ligne = ligne_texte_barre(0);

    // La marque, bouton du menu Applications.
    let marque = bouton_marque();
    if menu_barre || survol_marque {
        crate::gui::atelier::matiere::capsule_visuels(marque.x, marque.w, BAR_H);
    }
    dessine_marque((marque.x + (marque.w - COTE_MARQUE as i32) / 2) as usize,
        (BAR_H - COTE_MARQUE) / 2);

    // L'application active, en gras ; le titre de sa fenetre, en retrait.
    let mut x = (marque.x + marque.w) as usize + 8;
    let nom = application_active(wins);
    fb::draw_text_prop(x, ligne, nom, p.encre, corps, true);
    x += fb::text_width(nom, corps, true) + 14;
    if let Some(b) = bouton_menu_fenetre(wins) {
        if window::menu_fenetre().is_some() {
            crate::gui::atelier::matiere::capsule_visuels(b.x, b.w, BAR_H);
        }
        fb::draw_text_prop((b.x + 8) as usize, ligne, "Fenêtre", p.encre, corps, false);
        x = (b.x + b.w) as usize + 12;
    }

    // Zone d'etat, remplie de la DROITE vers la gauche
    // (BOUCHAUD_GUI_BARRE_HAUTE_UNE_SEULE_MISE_EN_PAGE_V1) : chaque element
    // prend sa largeur reelle et le suivant commence ou il s'arrete.
    let bouton = bouton_centre();
    if centre_ouvert || survol_bouton {
        crate::gui::atelier::matiere::capsule_visuels(bouton.x, bouton.w, BAR_H);
    }
    let mut droite = (bouton.x + bouton.w) as usize - crate::gui::atelier::centre::BOUTON_REMBOURRAGE as usize;
    let horloge = texte_horloge();
    droite = droite.saturating_sub(largeur_horloge());
    fb::draw_text_prop(droite, ligne, &horloge, p.encre, corps, false);
    droite = droite.saturating_sub(ECART_ELEMENTS + GLYPHE_BARRE);
    crate::gui::atelier::assets::pose_masque(crate::gui::atelier::assets::SYMBOLE_REGLAGES_16,
        droite, (BAR_H - GLYPHE_BARRE) / 2, p.encre, 0xff);
    droite = droite.saturating_sub(ECART_GLYPHE);
    dessine_reseau(droite, ligne);
    let r = bouton_recherche();
    if window::recherche_ouverte() {
        crate::gui::atelier::matiere::capsule_visuels(r.x, r.w, BAR_H);
    }
    loupe(r.x + r.w / 2 - 2, BAR_H as i32 / 2 - 2, 6, p.encre);
    droite = r.x.max(0) as usize;
    droite = droite.saturating_sub(ECART_ELEMENTS);

    // Le compteur de trames : une MESURE, montree a qui la demande (mode
    // diagnostic). Toujours dans la meme mise en page, jamais par-dessus.
    if crate::gui::atelier::reglages::diagnostic() {
        let snapshot = crate::gui::frame_clock::snapshot();
        let fps = if snapshot.active {
            format!("FPS:{:3}", snapshot.fps_arrondi())
        } else {
            format!("FPS: --")
        };
        let corps_fps = corps - 1.0;
        let largeur = fb::text_width(&fps, corps_fps, false);
        droite = droite.saturating_sub(ECART_ELEMENTS + largeur);
        fb::draw_text_prop(droite, ligne + 1, &fps, p.encre_tenue, corps_fps, false);
    }

    // Le titre de la fenetre, s'il reste de la place entre le nom et l'etat.
    if let Some(titre) = titre_fenetre_active(wins) {
        let place = droite.saturating_sub(x + 24);
        if place > 40 {
            let t = tronque_a_largeur(titre, place, corps - 1.0);
            fb::draw_text_prop(x, ligne + 1, t, p.encre_douce, corps - 1.0, false);
        }
    }
}

/// Cote de la marque Atelier 2 dans la barre.
const COTE_MARQUE: usize = 18;

/// La marque peinte une fois par vibe-gfx, posee ensuite comme une image.
static mut MARQUE: Option<(crate::gui::atelier::theme::Apparence, alloc::vec::Vec<u32>)> = None;

/// BOUCHAUD_ATELIER2_MARQUE_V1 : la marque d'Atelier 2 -- une tuile arrondie
/// a l'accent de l'apparence, traversee des deux ondes du fond. Dessinee par
/// le code (vibe-gfx), aucune image : l'identite et le fond parlent la meme
/// langue.
fn dessine_marque(x: usize, y: usize) {
    if !fb::decoupe_touche(x, y, COTE_MARQUE, COTE_MARQUE) {
        return;
    }
    let apparence = crate::gui::atelier::reglages::apparence();
    // SAFETY : fil unique du gestionnaire de fenetres, comme `icones::CACHE`.
    let image = unsafe {
        let m = &mut *core::ptr::addr_of_mut!(MARQUE);
        if !matches!(m, Some((a, _)) if *a == apparence) {
            *m = Some((apparence, crate::gui::atelier::toile::marque(COTE_MARQUE,
                crate::gui::atelier::reglages::palette().accent)));
        }
        match m { Some((_, px)) => &*px, None => return }
    };
    for l in 0..COTE_MARQUE {
        fb::blit_argb_span(x, y + l, &image[l * COTE_MARQUE..(l + 1) * COTE_MARQUE]);
    }
}

/// Le bouton de la marque (menu Applications). Peintre ET test de clic.
pub(crate) fn bouton_marque() -> window::Rect {
    window::Rect { x: 6, y: 3, w: 30, h: BAR_H as i32 - 6 }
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
    largeur_reseau() + ECART_GLYPHE + GLYPHE_BARRE + ECART_ELEMENTS + largeur_horloge()
}

/// BOUCHAUD_ATELIER3_HORLOGE_V1 : date et heure d'affichage. Elles terminent
/// la barre, tout a droite, dans le bouton du centre de controle.
/// BOUCHAUD_RTC_LISSE_V1 : CMOS relu au plus 1 fois/s.
fn texte_horloge() -> alloc::string::String {
    let dt = rtc::maintenant_lisse();
    format!("{} {} {}  {:02}:{:02}", JOURS[jour_semaine(dt.year, dt.month, dt.day)], dt.day,
        MOIS[(dt.month.clamp(1, 12) - 1) as usize], dt.hour, dt.minute)
}

fn largeur_horloge() -> usize {
    fb::text_width(&texte_horloge(), crate::gui::atelier::jetons::CORPS_BARRE, false)
}

/// Le bouton de la barre qui ouvre le centre de controle. Peintre ET test de
/// clic : une seule definition (`atelier::centre::bouton_barre`).
pub(crate) fn bouton_centre() -> window::Rect {
    let b = crate::gui::atelier::centre::bouton_barre(fb::width() as u32, BAR_H as u32,
        largeur_grappe() as u32);
    window::Rect { x: b.x, y: b.y, w: b.w as i32, h: b.h as i32 }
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
    let p = crate::gui::atelier::reglages::palette_barre();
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
    if etat != EtatReseau::Connecte {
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
fn dessine_reseau(droite: usize, ligne: usize) {
    let etat = etat_reseau();
    let libelle = libelle_barre(etat);
    let (couleur, couleur_texte) = teintes_reseau(etat);
    let largeur_texte = fb::text_width(&libelle, CORPS_BARRE - 1.0, false);
    let x_texte = droite.saturating_sub(largeur_texte);
    let ecart = if libelle.is_empty() { 0 } else { ECART_LIBELLE };
    let x_glyphe = x_texte.saturating_sub(GLYPHE_BARRE + ecart);
    crate::gui::atelier::assets::pose_masque(glyphe_reseau(etat, false), x_glyphe,
        (BAR_H - GLYPHE_BARRE) / 2, couleur, 0xff);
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

/// Une tuile de verre du centre : flou du bureau, voile, lisere.
fn tuile_verre(boite: crate::gui::atelier::dock::Boite, survolee: bool) {
    use crate::gui::atelier::{centre as c, matiere};
    let p = crate::gui::atelier::reglages::palette();
    let rayon = (boite.h.min(boite.w) as u32 / 2).min(c::RAYON + 10);
    let rayon = if boite.h > c::RANGEE { c::RAYON } else { rayon };
    matiere::plaque_dock(rect_de(boite), rayon);
    matiere::pave(rect_de(boite), rayon, p.verre, 0x50);
    if survolee {
        matiere::pave(rect_de(boite), rayon, 0xffffff, 0x20);
    }
}

fn texte_centre(boite: crate::gui::atelier::dock::Boite, y: i32, texte: &str, couleur: u32, corps: f32) {
    let w = fb::text_width(texte, corps, true) as i32;
    fb::draw_text_prop((boite.x + (boite.w - w) / 2).max(0) as usize, y.max(0) as usize, texte,
        couleur, corps, true);
}

/// Peint le centre de controle (BOUCHAUD_VISUELS_CENTRE_V1). Le survol vient de
/// `centre::action_sous`, la meme fonction que le clic et l'invalidation.
pub(crate) fn draw_centre(mx: i32, my: i32) {
    use crate::gui::atelier::{assets as a, centre as c, jetons as j, matiere};
    use crate::gui::windowing::Rect;
    let p = crate::gui::atelier::reglages::palette();
    let l = fb::width() as u32;
    let b = BAR_H as u32;
    let survol = c::action_sous(l, b, mx, my);
    let corps = j::CORPS_BARRE;
    let petit = CORPS_BARRE - 1.0;

    // Pilule : un rond d'etat a gauche, un titre et une ligne dessous.
    let pilule = |bloc: c::Bloc, allume: bool, titre: &str, detail: &str| {
        let t = c::bloc(l, b, bloc);
        tuile_verre(t, false);
        disque_lisse(t.x + 30, t.y + t.h / 2, 21, 0,
            if allume { 0xffffff } else { 0x8e8e93 }, if allume { 255 } else { 150 });
        fb::draw_text_prop((t.x + 58) as usize, (t.y + 15) as usize, titre, p.encre, corps, true);
        let detail = tronque_a_la_largeur(detail, (t.w - 66).max(0) as usize, petit - 1.0, false);
        fb::draw_text_prop((t.x + 58) as usize, (t.y + 35) as usize, &detail, p.encre_douce,
            petit - 1.0, false);
        t
    };

    // Reseau : le chemin reel du trafic.
    let etat = etat_reseau();
    let connecte = matches!(etat, EtatReseau::Connecte);
    let radio = connecte && crate::drivers::e1000::wifi_porte_le_trafic();
    let detail = match etat {
        EtatReseau::Connecte => ipv4_lisible(crate::net::our_ip()),
        EtatReseau::SansAdresse => String::from("Sans adresse"),
        EtatReseau::Deconnecte => String::from("D\u{e9}connect\u{e9}"),
        EtatReseau::SansCarte => String::from("Pas de carte"),
    };
    let t = pilule(c::Bloc::Reseau, connecte, if radio { "Wi-Fi" } else { "Ethernet" }, &detail);
    a::pose_masque(glyphe_reseau(etat, true), (t.x + 21) as usize, (t.y + t.h / 2 - 9) as usize,
        if connecte { p.accent } else { 0xffffff }, 0xff);

    // Bluetooth : l'etat du pilote, jamais plus optimiste que le journal.
    let bt = alloc::format!("{}", crate::drivers::bluetooth::pilote::etat_court());
    let allume = !bt.starts_with("non");
    let t = pilule(c::Bloc::SansFil, allume, "Bluetooth", &bt);
    let w = fb::text_width("BT", petit, true) as i32;
    fb::draw_text_prop((t.x + 30 - w / 2) as usize, (t.y + t.h / 2 - 8) as usize, "BT",
        if allume { p.accent } else { 0xffffff }, petit, true);

    dessine_bloc_systeme(l, b, survol);

    // Apparence : un rond par theme, le courant en blanc plein.
    {
        use crate::gui::atelier::theme::Apparence;
        let courante = crate::gui::atelier::reglages::apparence();
        for (action, libelle, apparence) in [
            (c::Action::ApparenceClaire, "Clair", Apparence::Claire),
            (c::Action::ApparenceSombre, "Sombre", Apparence::Sombre),
        ] {
            let s = c::boite_action(l, b, action);
            let choisi = courante == apparence;
            tuile_verre(s, survol == Some(action));
            if choisi {
                disque_lisse(s.x + s.w / 2, s.y + s.h / 2, s.w / 2 - 2, 0, 0xffffff, 255);
            }
            let encre = if choisi { 0x1c1c1e } else { p.encre };
            disque_lisse(s.x + s.w / 2, s.y + 23, 9,
                if apparence == Apparence::Claire { 6 } else { 0 }, encre, 255);
            texte_centre(s, s.y + 37, libelle, encre, petit - 2.0);
        }
    }

    // Mouvement des fenetres : trois segments dans une pilule.
    let m = c::bloc(l, b, c::Bloc::Animations);
    tuile_verre(m, false);
    texte_centre(m, m.y + 10, "Animations", p.encre, petit);
    let courant = crate::gui::atelier::reglages::animations();
    for (action, libelle, mode) in [
        (c::Action::AnimationsNormales, "Oui", crate::gui::atelier::animations::Mode::Normal),
        (c::Action::AnimationsReduites, "Peu", crate::gui::atelier::animations::Mode::Reduit),
        (c::Action::AnimationsAucune, "Non", crate::gui::atelier::animations::Mode::Aucun),
    ] {
        let s = c::boite_action(l, b, action);
        let choisi = courant == mode;
        if choisi {
            matiere::pave(rect_de(s), 13, 0xffffff, 0xff);
        } else if survol == Some(action) {
            matiere::pave(rect_de(s), 13, 0xffffff, 0x28);
        }
        texte_centre(s, s.y + 6, libelle, if choisi { 0x1c1c1e } else { p.encre }, petit - 1.0);
    }

    // Les ronds du bas : compteur de trames, puis l'alimentation.
    let actif = crate::gui::atelier::reglages::diagnostic();
    for action in [c::Action::Diagnostic, c::Action::Redemarrer, c::Action::Eteindre,
        c::Action::QuitterBureau]
    {
        let s = c::boite_action(l, b, action);
        let survole = survol == Some(action);
        let allume = action == c::Action::Diagnostic && actif;
        tuile_verre(s, survole);
        if allume {
            disque_lisse(s.x + s.w / 2, s.y + s.h / 2, s.w / 2 - 2, 0, 0xffffff, 255);
        }
        if survole && action == c::Action::Eteindre {
            disque_lisse(s.x + s.w / 2, s.y + s.h / 2, s.w / 2 - 2, 0, p.danger, 190);
        }
        let (glyphe, libelle) = match action {
            c::Action::Diagnostic => (a::SYMBOLE_DIAGNOSTIC_18, "FPS"),
            c::Action::Redemarrer => (a::SYMBOLE_REDEMARRER_18, "Relancer"),
            c::Action::Eteindre => (a::SYMBOLE_ETEINDRE_18, "\u{c9}teindre"),
            _ => (a::SYMBOLE_QUITTER_18, "Quitter"),
        };
        let encre = if allume { p.accent } else { p.encre };
        a::pose_masque(glyphe, (s.x + s.w / 2 - 9) as usize, (s.y + 15) as usize, encre, 0xff);
        texte_centre(s, s.y + 37, libelle, encre, petit - 3.0);
    }

    // Les deux grands curseurs, reglages reels.
    let curseur = |bloc: c::Bloc, piste: c::Action, valeur: u8, titre: &str| {
        let t = c::bloc(l, b, bloc);
        tuile_verre(t, false);
        fb::draw_text_prop((t.x + 18) as usize, (t.y + 11) as usize, titre, p.encre, corps, true);
        let z = c::boite_action(l, b, piste);
        let rail = Rect::new(z.x + c::POIGNEE, z.y + z.h / 2 - 3,
            (z.w - 2 * c::POIGNEE).max(0) as u32, 6);
        matiere::pave(rail, 3, 0x000000, 0x70);
        let px = c::x_poignee(z, valeur);
        matiere::pave(Rect::new(rail.x, rail.y, (px - rail.x).max(0) as u32, 6), 3, 0xffffff, 0xff);
        matiere::pave(Rect::new(px - 8, z.y + z.h / 2 - 8, 16, 16), 8, 0xffffff, 0xff);
        t
    };
    let t = curseur(c::Bloc::Luminosite, c::Action::LuminositePiste,
        ((crate::gui::atelier::reglages::luminosite() as u32 - 20) * 100 / 80) as u8, "Affichage");
    a::pose_masque(a::SYMBOLE_ECRAN_18, (t.x + 18) as usize, (t.y + 35) as usize, p.encre, 0xff);
    let test = c::boite_action(l, b, c::Action::TesterSon);
    tuile_verre(test, survol == Some(c::Action::TesterSon));
    texte_centre(test, test.y + test.h / 2 - 8, crate::drivers::son_test::libelle(), p.encre, corps);
    let muet = crate::drivers::ac97::muet();
    curseur(c::Bloc::Volume, c::Action::VolumePiste,
        if muet { 0 } else { crate::drivers::ac97::volume() }, "Son");
    let s = c::boite_action(l, b, c::Action::VolumeMuet);
    if muet || survol == Some(c::Action::VolumeMuet) {
        matiere::pave(rect_de(s), 9, if muet { p.danger } else { 0xffffff },
            if muet { 0xd0 } else { 0x28 });
    }
    texte_centre(s, s.y + 6, if muet { "\u{d7}" } else { "\u{266a}" }, p.encre, corps + 2.0);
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
    crate::gui::icones::pour_app(&w.app).map(Icone::Tuile)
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
        _ => None,
    };
    // BOUCHAUD_ATELIER_FENETRE_V1 : ombre douce melangee (plus de cadre gris
    // opaque), surface claire, filet de bordure. Memes bornes que
    // `paint_window_shape_spans` : le plan de scene n'a rien a apprendre.
    // Le terminal reste sombre dans les deux apparences ; ailleurs, le corps a
    // la couleur du contenu, qui laisse deux pixels tout autour.
    let corps = if matches!(&w.app, App::Terminal { .. }) { crate::gui::theme::COLOR_SURFACE }
        else { crate::gui::atelier::reglages::palette().contenu };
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
    client: &crate::gui::client::Client, y: usize, zy: usize,
    colonne: usize, destination: &mut [u32],
) {
    let pris = destination.len();
    client.surface.copie_ligne_de(client.face(), y - zy, colonne, pris, destination);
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
    let hauteur = (zone.hauteur as usize).min(peinte_h);
    let largeur = (zone.largeur as usize).min(peinte_l);
    let (zx, zy) = (zone.x.max(0) as usize, zone.y.max(0) as usize);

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
    let x_debut = zx.max(cx0);
    let x_fin = (zx + largeur).min(cx1);
    let y_debut = zy.max(cy0);
    let y_fin = (zy + hauteur).min(cy1);
    if x_fin <= x_debut || y_fin <= y_debut {
        return;
    }
    // BOUCHAUD_GPU_COMPOSITION_V2 : les morceaux que le GPU pose a cette
    // trame ne sont PAS recopies par le processeur. Il ne reste que ce qui
    // est sous un calque superieur (ombre, dock, curseur...), au pixel.
    use crate::drivers::composition_gpu::{soustrait, R, MORCEAUX_MAX};
    let decoupe = R::neuf(x_debut as i32, y_debut as i32, (x_fin - x_debut) as i32, (y_fin - y_debut) as i32);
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
        let colonne = mx0 - zx;
        for y in my0..my0 + hauteur_m {
            let destination = fb::ligne_mut(mx0, y, largeur_m);
            if destination.is_empty() {
                continue;
            }
            // La FACE uniquement.
            copie_face_client(client, y, zy, colonne, destination);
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
        Cible::Epingle(k) => String::from(window::EPINGLES.get(k).map_or("", |e| e.0)),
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
    use crate::gui::atelier::{dock, dock::Cible, jetons as j, matiere};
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
    matiere::plaque_dock(plaque, dock::RAYON);

    // Separateur : un filet vertical court, centre.
    if let Some(sx) = a.separateur {
        let marge = dock::CELLULE / 4;
        for y in (a.cadre.y + dock::REMBOURRAGE + marge)..(a.cadre.y + a.cadre.h - dock::REMBOURRAGE - marge) {
            fb::blend_rect_rgb(sx.max(0) as usize, y.max(0) as usize, 1, p.filet, 0x40);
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
                if let Some(icone) = crate::gui::icones::pour_kind(window::EPINGLES[k].1) {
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
            // Un point rond sous l'icone, comme dans BouchaudVisuels ; plus pale quand
            // toutes les fenetres sont rangees.
            let _ = active;
            let (largeur, couleur, opacite) = if rangees { (4, p.indicateur, 0x70) }
                else { (4, p.indicateur, 0xd8) };
            let point = a.indicateur(r, largeur);
            matiere::pave(crate::gui::windowing::Rect::new(point.x, point.y, point.w as u32,
                point.h as u32), 2, couleur, opacite);
        }
    }
}

// ─── Menu Applications ─────────────────────────────────────────────────────

/// Dessine le menu Applications avec le survol selon la position souris.
///
/// BOUCHAUD_ATELIER2_MENU_V1 : un panneau de VERRE aux couleurs de
/// l'apparence, comme le dock et le centre ; ombre douce sur les quatre cotes
/// (le calque le declare transparent, bornes `disposition::empreinte_fenetre_peinte`).
/// BOUCHAUD_VISUELS_LANCEUR_V1 : le bureau floute, puis la grille des
/// applications.
fn draw_lanceur(mx: i32, my: i32) {
    use crate::gui::atelier::{lanceur, matiere};
    let zone = window::zone_lanceur();
    crate::gui::atelier::fond::dessine_floute(zone.y as usize, fb::height());
    let integrees = window::applications();
    let installees = crate::gui::bibliotheque::liste();
    let n = integrees + installees.len();
    let survol = window::ligne_menu_survolee(mx, my);
    let cote = lanceur::icone(zone);
    for i in 0..n {
        let c = lanceur::cellule(zone, n, i);
        if survol == Some(i) {
            matiere::pave(crate::gui::windowing::Rect::new(c.x + 6, c.y, (c.w - 12) as u32,
                (c.h - 6) as u32), 22, 0xffffff, 0x2a);
        }
        let x = c.x + (c.w - cote) / 2;
        let nom: &str = if i < integrees {
            let (nom, kind) = &MENU[i];
            if let Some(icone) = crate::gui::icones::pour_kind(*kind) {
                crate::gui::icones::dessine(icone, x.max(0) as usize, (c.y + 8).max(0) as usize,
                    cote as usize);
            }
            nom
        } else {
            // L'icone officielle du paquet. Sans elle, la case d'une application
            // tierce reste sans image : jamais d'icone inventee. La Bibliotheque,
            // application du systeme, partage celle de Logiciels.
            let app = &installees[i - integrees];
            let (px, py) = (x.max(0) as usize, (c.y + 8).max(0) as usize);
            if let Some(png) = &app.icone {
                crate::gui::icones::dessine_externe(png, px, py, cote as usize);
            } else if app.exec == crate::gui::bibliotheque::CHEMIN_BIBLIOTHEQUE {
                if let Some(icone) = crate::gui::icones::pour_kind(window::KIND_LOGICIELS) {
                    crate::gui::icones::dessine(icone, px, py, cote as usize);
                }
            }
            &app.nom
        };
        let w = fb::text_width(nom, 14.0, false) as i32;
        fb::draw_text_prop((c.x + (c.w - w) / 2).max(0) as usize, (c.y + cote + 20) as usize,
            nom, 0xffffff, 14.0, false);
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
    let n = etat.resultats.len();
    let cadre = r::panneau(l, h, n);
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
    let survol = window::ligne_menu_survolee(mx, my);
    for (i, e) in etat.resultats.iter().enumerate() {
        let c = r::ligne(l, h, i);
        let choisi = i == etat.choix;
        if choisi || survol == Some(i) {
            matiere::pave(rect_de(c), 12, p.accent, if choisi { 0xff } else { 0x60 });
        }
        let encre = if choisi { 0xffffff } else { p.encre };
        let (icone, genre) = match &e.quoi {
            crate::gui::recherche::Quoi::Application(kind) =>
                (crate::gui::icones::pour_kind(*kind), "Application"),
            crate::gui::recherche::Quoi::Dossier(_) => (Some(3), "Dossier"),
            crate::gui::recherche::Quoi::Fichier(_) => (Some(4), "Fichier"),
        };
        if let Some(icone) = icone {
            crate::gui::icones::dessine(icone, (c.x + 10) as usize, (c.y + 6) as usize, 28);
        }
        fb::draw_text_prop((c.x + 50) as usize, (c.y + 11) as usize,
            &tronque_a_la_largeur(&e.nom, (c.w - 170).max(0) as usize, 15.0, false), encre, 15.0, false);
        let w = fb::text_width(genre, 12.0, false) as i32;
        fb::draw_text_prop((c.x + c.w - w - 14) as usize, (c.y + 13) as usize, genre,
            if choisi { 0xffffff } else { p.encre_tenue }, 12.0, false);
    }
}

/// Le bouton loupe de la barre, juste avant le centre de controle.
pub(crate) fn bouton_recherche() -> window::Rect {
    let c = bouton_centre();
    window::Rect { x: c.x - 34, y: c.y, w: 30, h: c.h }
}

/// Le titre « Fenetre » de la barre, apres le nom de l'application. Absent
/// quand aucune fenetre n'a le focus : il n'aurait rien a commander.
pub(crate) fn bouton_menu_fenetre(wins: &[Win]) -> Option<window::Rect> {
    indice_focus(wins)?;
    let corps = crate::gui::atelier::jetons::CORPS_BARRE;
    let marque = bouton_marque();
    let x = marque.x + marque.w + 8
        + fb::text_width(application_active(wins), corps, true) as i32 + 6;
    let w = fb::text_width("Fenêtre", corps, false) as i32 + 16;
    Some(window::Rect { x, y: 3, w, h: BAR_H as i32 - 6 })
}

fn draw_menu_fenetre(x: i32, agrandie: bool, mx: i32, my: i32) {
    use crate::gui::atelier::{matiere, menu_fenetre as m};
    let p = crate::gui::atelier::reglages::palette();
    matiere::plaque_verre(rect_de(m::panneau(x, BAR_H as i32)), 10, p.verre_panneau);
    let survol = window::ligne_menu_survolee(mx, my);
    for (i, &action) in m::ACTIONS.iter().enumerate() {
        let c = m::ligne(x, BAR_H as i32, i);
        let choisi = survol == Some(i);
        if choisi {
            matiere::pave(rect_de(c), 6, p.accent, 0xff);
        }
        fb::draw_text_prop((c.x + 10) as usize, (c.y + 7) as usize, m::libelle(action, agrandie),
            if choisi { 0xffffff } else { p.encre }, 14.0, false);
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
    let fs = ramfs::fs();
    fs.resolve(chemin, 0)
        .map(|i| String::from_utf8_lossy(&fs.nodes[i].content).into_owned())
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

/// Le bloc « Systeme et mises a jour » du centre (le panneau detaille).
fn dessine_bloc_systeme(l: u32, b: u32, survol: Option<crate::gui::atelier::centre::Action>) {
    use crate::gui::atelier::{centre as c, jetons as j, matiere, version as v};
    let p = crate::gui::atelier::reglages::palette();
    let r = releve_version();
    let s = c::bloc(l, b, c::Bloc::Systeme);
    tuile_verre(s, false);
    pastille_etat(r.etat, s.x + 14, s.y + 13);
    let corps = j::CORPS_BARRE;
    let petit = corps - 1.0;
    fb::draw_text_prop((s.x + 38) as usize, (s.y + 12) as usize, "Syst\u{e8}me", p.encre, corps, true);
    let court: String = r.commit.chars().take(7).collect();
    let slot = match r.slot { Some(c) => format!("slot {}", c), None => String::from("sans A/B") };
    let lignes = [
        String::from(r.etat.libelle()),
        format!("{} \u{b7} {}", if court.is_empty() { String::from("?") } else { court }, slot),
        if r.sante { String::from("Sant\u{e9} confirm\u{e9}e") }
        else if r.slot.is_some() { String::from("Sant\u{e9} \u{e0} confirmer") }
        else { format!("Canal {}", v::canal_humain(&r.canal)) },
        match (&r.derniere_verification, &r.resultat_verification) {
            (_, Some(res)) => String::from(v::resultat_humain(res)),
            (Some(d), None) => format!("V\u{e9}rifi\u{e9} le {}", d),
            _ => String::from("Jamais v\u{e9}rifi\u{e9}"),
        },
    ];
    // Largeur utile de la carte : jamais de texte hors de la tuile.
    let largeur = (s.w - 24).max(0) as usize;
    let corps_ligne = petit - 1.0;
    for (k, t) in lignes.iter().enumerate() {
        let t = tronque_a_la_largeur(t, largeur, corps_ligne, false);
        fb::draw_text_prop((s.x + 14) as usize, (s.y + 36 + 15 * k as i32) as usize, &t,
            if k == 0 { p.encre } else { p.encre_douce }, corps_ligne, false);
    }
    // Verifier : demande non bloquante a l'agent OTA.
    let bouton = c::boite_action(l, b, c::Action::VerifierMisesAJour);
    matiere::pave(rect_de(bouton), 13, 0xffffff,
        if survol == Some(c::Action::VerifierMisesAJour) { 0x50 } else { 0x28 });
    texte_centre(bouton, bouton.y + 6, "V\u{e9}rifier", p.encre, petit - 1.0);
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
