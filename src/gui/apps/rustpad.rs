//! Application Rustpad — éditeur de code Rust + interpréteur embarqué.
//!
//! Permet d'écrire et d'exécuter des programmes Rust directement dans l'OS
//! sans compilateur externe, grâce à l'interpréteur `lang::mini_rust`.
//!
//! Contrôles :
//!   - Taper du texte  : édite la ligne courante
//!   - Entrée          : valide la ligne
//!   - Backspace       : efface le dernier caractère
//!   - Tab             : exécute le programme (Run ▶)
//!   - Haut/Bas        : fait défiler l'affichage
//!   - Ctrl (touche C) : efface le code (reset)

use crate::gui::atelier::{composants as c, reglages, theme::Apparence};
use crate::gui::framebuffer as fb;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

// ─── Couleurs ─────────────────────────────────────────────────────────────────

/// Teintes de la coloration syntaxique, lisibles sur le fond de l'apparence.
struct Syntaxe { mot_cle: u32, chaine: u32, commentaire: u32, macro_: u32, nombre: u32, defaut: u32 }

const SYNTAXE_SOMBRE: Syntaxe = Syntaxe { mot_cle: 0xff7ab2, chaine: 0xff8170, commentaire: 0x7f8c98,
    macro_: 0xd0a8ff, nombre: 0xd9c97c, defaut: 0xf5f5f7 };
const SYNTAXE_CLAIRE: Syntaxe = Syntaxe { mot_cle: 0xad3da4, chaine: 0xd12f1b, commentaire: 0x707f8c,
    macro_: 0x703daa, nombre: 0x272ad8, defaut: 0x1d1d1f };

fn syntaxe() -> &'static Syntaxe {
    if reglages::apparence() == Apparence::Sombre { &SYNTAXE_SOMBRE } else { &SYNTAXE_CLAIRE }
}

// ─── Programme Hello World par défaut ────────────────────────────────────────

pub(crate) const DEFAULT_CODE: &str = "\
fn main() {
    println!(\"Bonjour depuis Bouchaud OS !\");

    let n = 7;
    for i in 0..n {
        println!(\"  i = {}\", i);
    }

    let msg = saluer(\"Monde\");
    println!(\"{}\", msg);
}

fn saluer(nom: &str) -> String {
    format!(\"Bonjour, {} !\", nom)
}
";

// ─── État de l'application ────────────────────────────────────────────────────

pub(crate) struct RustpadState {
    pub code_lines: Vec<String>,   // lignes de code source
    pub cur_line:   String,        // ligne en cours de saisie
    pub output:     Vec<String>,   // sortie d'exécution
    pub has_error:  bool,          // dernière exécution en erreur
    pub scroll:     i32,           // défilement vertical (lignes)
    pub mode:       RustpadMode,
}

#[derive(PartialEq)]
pub(crate) enum RustpadMode {
    Edit,    // mode édition du code
    Output,  // affichage de la sortie
}

impl RustpadState {
    pub fn new() -> Self {
        let code_lines: Vec<String> = DEFAULT_CODE.lines().map(|l| l.to_string()).collect();
        RustpadState {
            code_lines,
            cur_line: String::new(),
            output:   Vec::new(),
            has_error: false,
            scroll:   0,
            mode:     RustpadMode::Edit,
        }
    }

    pub fn full_source(&self) -> String {
        let mut s = String::new();
        for line in &self.code_lines { s.push_str(line); s.push('\n'); }
        if !self.cur_line.is_empty() { s.push_str(&self.cur_line); }
        s
    }

    pub fn run_code(&mut self) {
        let src = self.full_source();
        let (stdout, err) = crate::lang::mini_rust::run(&src);
        self.output.clear();
        for line in stdout.lines() { self.output.push(line.to_string()); }
        if let Some(e) = err {
            self.output.push(format!("Erreur : {}", e));
            self.has_error = true;
        } else {
            self.has_error = false;
            if self.output.is_empty() { self.output.push("(aucune sortie)".into()); }
        }
        self.mode = RustpadMode::Output;
        self.scroll = 0;
    }

    pub fn reset(&mut self) {
        let code_lines: Vec<String> = DEFAULT_CODE.lines().map(|l| l.to_string()).collect();
        self.code_lines = code_lines;
        self.cur_line = String::new();
        self.output.clear();
        self.has_error = false;
        self.scroll = 0;
        self.mode = RustpadMode::Edit;
    }
}

// ─── Rendu ────────────────────────────────────────────────────────────────────

/// Boutons de la barre : (abscisse, largeur), communs au dessin et au clic.
const EXECUTER: (usize, usize) = (10, 104);
const EFFACER: (usize, usize) = (122, 104);

pub(crate) fn draw(st: &RustpadState, bx: usize, by: usize, bw: usize, bh: usize) {
    if bw < 20 || bh < c::BARRE_H + 20 { return; }
    let edition = st.mode == RustpadMode::Edit;
    c::barre(bx, by, bw, c::BARRE_H, false);
    let y = by + (c::BARRE_H - c::BOUTON_H) / 2;
    c::bouton(bx + EXECUTER.0, y, EXECUTER.1, c::BOUTON_H,
        if edition { "Exécuter" } else { "Modifier" }, c::Style::Principal);
    c::bouton(bx + EFFACER.0, y, EFFACER.1, c::BOUTON_H, "Exemple", c::Style::Normal);
    c::texte_droite(bx + bw - 14, y + 6,
        if edition { "Tab : exécuter" } else { "Entrée : revenir au code" },
        reglages::palette().encre_tenue, false);

    let (cy, ch) = (by + c::BARRE_H, bh - c::BARRE_H);
    if edition { draw_editor(st, bx, cy, bw, ch); } else { draw_output(st, bx, cy, bw, ch); }
}

/// Clic dans la fenetre, en coordonnees de la zone utile.
pub(crate) fn clic(st: &mut RustpadState, x: i32, y: i32) {
    if x < 0 || y < 0 || y as usize >= c::BARRE_H { return; }
    let dans = |b: (usize, usize)| (b.0..b.0 + b.1).contains(&(x as usize));
    if dans(EXECUTER) {
        if st.mode == RustpadMode::Edit { st.run_code(); }
        else { st.mode = RustpadMode::Edit; st.scroll = 0; }
    } else if dans(EFFACER) {
        st.reset();
    }
}

fn draw_editor(st: &RustpadState, bx: usize, by: usize, bw: usize, bh: usize) {
    let p = reglages::palette();
    fb::fill_rect_rgb(bx, by, bw, bh, p.contenu);
    let (by, bh) = (by + 6, bh.saturating_sub(6));

    let char_h = 17usize;
    let line_num_w = 46usize;
    let code_x = bx + line_num_w;
    let code_w = bw.saturating_sub(line_num_w);
    let cols = (code_w / 7).max(1);

    let visible_lines = bh / char_h;
    let scroll = st.scroll.max(0) as usize;

    let total_lines = st.code_lines.len() + 1; // +1 pour cur_line
    let _ = total_lines;

    for row in 0..visible_lines {
        let line_idx = scroll + row;
        let yy = by + row * char_h;

        // Numéro de ligne
        if line_idx < 9999 {
            let num_str = fmt_line_num(line_idx + 1);
            fb::draw_text_prop(bx + 4, yy, &num_str, p.encre_tenue, 13.0, false);
        }

        // Contenu
        let line = if line_idx < st.code_lines.len() {
            &st.code_lines[line_idx]
        } else if line_idx == st.code_lines.len() {
            &st.cur_line
        } else {
            break;
        };

        // Coloration syntaxique simple
        draw_highlighted_line(line, code_x, yy, cols);

        // Curseur sur la dernière ligne
        if line_idx == st.code_lines.len() {
            let visible = crate::gui::window::clip(line, cols.saturating_sub(1));
            let cx = code_x + fb::text_width(visible, 13.0, false);
            fb::fill_rect_rgb(cx, yy + 1, 2, 14, p.accent);
        }
    }
}

fn draw_output(st: &RustpadState, bx: usize, by: usize, bw: usize, bh: usize) {
    let p = reglages::palette();
    fb::fill_rect_rgb(bx, by, bw, bh, p.contenu);

    let char_h = 17usize;
    let cols = (bw / 7).max(1);
    let visible = bh / char_h;
    let scroll = st.scroll.max(0) as usize;

    // En-tête
    c::texte(bx + 14, by + 8, "Sortie du programme", p.encre_douce, true);
    let content_y = by + char_h + 14;
    let visible = visible.saturating_sub(2);

    for row in 0..visible {
        let idx = scroll + row;
        if idx >= st.output.len() { break; }
        let yy = content_y + row * char_h;
        let line = &st.output[idx];
        let col = if st.has_error && line.starts_with("Erreur") { p.danger } else { p.encre };
        fb::draw_text_prop(bx + 14, yy, crate::gui::window::clip(line, cols), col, 13.0, false);
    }
}

// ─── Coloration syntaxique ────────────────────────────────────────────────────

fn draw_highlighted_line(line: &str, x: usize, y: usize, cols: usize) {
    let b = line.as_bytes();
    let n = b.len().min(cols * 4); // limite large pour éviter OOB
    let mut i = 0usize;
    let mut cx = x;

    while i < n && (cx - x) / 7 < cols {
        // Commentaire //
        if i + 1 < b.len() && b[i] == b'/' && b[i+1] == b'/' {
            let rest = &line[i..];
            let trunc = rest.len().min((cols - (cx - x) / 7) * 4);
            fb::draw_text_prop(cx, y, &rest[..trunc.min(rest.len())], syntaxe().commentaire, 13.0, false);
            break;
        }
        // Chaîne littérale
        if b[i] == b'"' {
            let start = i; i += 1;
            while i < b.len() && (b[i] != b'"' || (i > 0 && b[i-1] == b'\\')) { i += 1; }
            if i < b.len() { i += 1; }
            let s = &line[start..i.min(line.len())];
            let trunc = s.len().min((cols - (cx - x) / 7) * 4);
            cx = fb::draw_text_prop(cx, y, &s[..trunc.min(s.len())], syntaxe().chaine, 13.0, false);
            continue;
        }
        // Identifiant / mot-clé / macro
        if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
            let is_macro = i < b.len() && b[i] == b'!';
            if is_macro { i += 1; }
            let word = &line[start..i.min(line.len())];
            let color = if is_macro { syntaxe().macro_ }
                else { keyword_color(if is_macro { &word[..word.len()-1] } else { word }) };
            let trunc = word.len().min((cols - (cx - x) / 7) * 4);
            cx = fb::draw_text_prop(cx, y, &word[..trunc.min(word.len())], color, 13.0, false);
            continue;
        }
        // Nombre
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') { i += 1; }
            let word = &line[start..i.min(line.len())];
            let trunc = word.len().min((cols - (cx - x) / 7) * 4);
            cx = fb::draw_text_prop(cx, y, &word[..trunc.min(word.len())], syntaxe().nombre, 13.0, false);
            continue;
        }
        // Caractère quelconque
        let ch = b[i] as char;
        let mut tmp = [0u8; 4];
        let s = ch.encode_utf8(&mut tmp);
        cx = fb::draw_text_prop(cx, y, s, syntaxe().defaut, 13.0, false);
        i += 1;
    }
}

fn keyword_color(word: &str) -> u32 {
    match word {
        "fn" | "let" | "mut" | "if" | "else" | "while" | "for" | "in" | "return" |
        "break" | "continue" | "loop" | "pub" | "use" | "struct" | "impl" | "mod" |
        "match" | "enum" | "type" | "trait" | "where" | "self" | "Self" |
        "const" | "static" | "async" | "await" | "move" | "ref" | "dyn" | "as" => syntaxe().mot_cle,
        "true" | "false" => syntaxe().nombre,
        _ => syntaxe().defaut,
    }
}

fn fmt_line_num(n: usize) -> String {
    if n < 10   { alloc::format!("  {}", n) }
    else if n < 100 { alloc::format!(" {}", n) }
    else            { alloc::format!("{}", n) }
}

// ─── Interaction clavier ──────────────────────────────────────────────────────

/// Gère une touche clavier dans le Rustpad. Renvoie `true` si l'app doit fermer.
pub(crate) fn on_key(st: &mut RustpadState, k: crate::gui::event::Key) -> bool {
    use crate::gui::event::Key;
    match (&st.mode, k) {
        // ── Mode sortie ──────────────────────────────────────────────────────
        (RustpadMode::Output, Key::Enter) | (RustpadMode::Output, Key::Tab) => {
            st.mode = RustpadMode::Edit;
            st.scroll = 0;
        }
        (RustpadMode::Output, Key::Up)   => { st.scroll = (st.scroll - 1).max(0); }
        (RustpadMode::Output, Key::Down) => { st.scroll += 1; }

        // ── Mode édition ─────────────────────────────────────────────────────
        (RustpadMode::Edit, Key::Tab) => { st.run_code(); }
        (RustpadMode::Edit, Key::Enter) => {
            let line = core::mem::take(&mut st.cur_line);
            st.code_lines.push(line);
            // Auto-indentation : reprend l'indentation de la ligne précédente
            if let Some(prev) = st.code_lines.iter().rev().nth(1) {
                let indent: String = prev.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                // Ajoute un niveau si la ligne se termine par {
                if prev.trim_end().ends_with('{') {
                    st.cur_line = indent + "    ";
                } else {
                    st.cur_line = indent;
                }
            }
            // Ajuste le scroll pour voir la ligne courante
            let total = st.code_lines.len() + 1;
            st.scroll = (total as i32 - 20).max(0);
        }
        (RustpadMode::Edit, Key::Backspace) => {
            if st.cur_line.pop().is_none() {
                // Fusionne avec la ligne précédente
                if let Some(prev) = st.code_lines.pop() {
                    st.cur_line = prev;
                }
                let total = st.code_lines.len() as i32;
                st.scroll = (total - 20).max(0);
            }
        }
        (RustpadMode::Edit, Key::Up)   => { st.scroll = (st.scroll - 1).max(0); }
        (RustpadMode::Edit, Key::Down) => { st.scroll += 1; }
        (RustpadMode::Edit, Key::Char(c)) => {
            if c == b'c' || c == b'C' {
                // Ctrl simulé par 'C' en majuscule (Shift+c) — reset
                // En pratique, l'utilisateur peut écrire 'C' normalement.
                // On fait le reset uniquement si la ligne courante est vide (pas en train d'écrire).
                if st.cur_line.is_empty() && st.code_lines.is_empty() {
                    st.reset();
                } else {
                    if st.cur_line.len() < 512 { st.cur_line.push(c as char); }
                }
            } else {
                if st.cur_line.len() < 512 { st.cur_line.push(c as char); }
            }
        }
        _ => {}
    }
    false
}

/// Défilement molette.
pub(crate) fn on_wheel(st: &mut RustpadState, delta: i32) {
    st.scroll = (st.scroll - delta).max(0);
}
