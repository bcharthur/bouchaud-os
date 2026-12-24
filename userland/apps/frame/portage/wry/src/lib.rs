// SPDX-License-Identifier: GPL-3.0-only
//! La fenetre de frame-rust, affichee par Nautile.
//!
//! ENTREE : les requetes de la page, sur 127.0.0.1, avec la cle de la session.
//! SORTIE : les fichiers de l'interface, et les scripts que frame-rust veut
//! executer (`evaluate_script`), que la page vient chercher.
//! Les gestionnaires de frame-rust ne tournent que sur son fil principal, par
//! `pompe` : ils ne sont pas faits pour plusieurs fils.

pub use http;
use http::{Request, Response, StatusCode, header};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const PONT: &str = include_str!("pont.js");
const TEMOIN: &str = "bo_fonds";
/// Un message de la page ne depasse jamais quelques kilo-octets.
const CORPS_MAX: usize = 4 << 20;
const ENTETES_MAX: u64 = 64 << 10;
/// La page redemande des scripts sans cesse ; ce silence veut dire fermee.
const SILENCE: Duration = Duration::from_secs(5);
const PREMIERE_VISITE: Duration = Duration::from_secs(90);
const ATTENTE: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub struct Error(String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

// --- L'interface de `wry` que frame-rust emploie -----------------------------

pub mod dpi {
    pub struct PhysicalPosition<T>(pub T, pub T);
    impl<T> PhysicalPosition<T> { pub fn new(x: T, y: T) -> Self { Self(x, y) } }
    pub struct PhysicalSize<T>(pub T, pub T);
    impl<T> PhysicalSize<T> { pub fn new(l: T, h: T) -> Self { Self(l, h) } }
    /// La taille est celle de la fenetre de Nautile : rien a en faire ici.
    pub struct Mesure;
    impl<T> From<PhysicalPosition<T>> for Mesure { fn from(_: PhysicalPosition<T>) -> Self { Self } }
    impl<T> From<PhysicalSize<T>> for Mesure { fn from(_: PhysicalSize<T>) -> Self { Self } }
}

pub struct Rect { pub position: dpi::Mesure, pub size: dpi::Mesure }
pub enum Theme { Dark }
pub struct WebContext;
impl WebContext { pub fn new(_dossier: Option<PathBuf>) -> Self { Self } }

pub enum DragDropEvent {
    Enter { paths: Vec<PathBuf> },
    Drop { paths: Vec<PathBuf> },
    Leave,
    Over,
}

pub struct RequestAsyncResponder(SyncSender<Response<Cow<'static, [u8]>>>);
impl RequestAsyncResponder {
    pub fn respond<T: Into<Cow<'static, [u8]>>>(self, r: Response<T>) { let _ = self.0.send(r.map(Into::into)); }
}

type Ipc = Box<dyn Fn(Request<String>)>;
type Fichiers = Box<dyn Fn(&str, Request<Vec<u8>>, RequestAsyncResponder)>;

#[derive(Default)]
struct Gestes { ipc: Option<Ipc>, fichiers: Option<Fichiers>, url: String }

thread_local! { static GESTES: RefCell<Gestes> = RefCell::default(); }

pub struct WebViewBuilder<'a>(Gestes, std::marker::PhantomData<&'a ()>);

impl<'a> WebViewBuilder<'a> {
    pub fn new_with_web_context(_: &'a mut WebContext) -> Self { Self(Gestes::default(), std::marker::PhantomData) }
    pub fn with_bounds(self, _: Rect) -> Self { self }
    pub fn with_background_color(self, _: (u8, u8, u8, u8)) -> Self { self }
    pub fn with_devtools(self, _: bool) -> Self { self }
    pub fn with_clipboard(self, _: bool) -> Self { self }
    pub fn with_navigation_handler(self, _: impl Fn(String) -> bool + 'static) -> Self { self }
    pub fn with_drag_drop_handler(self, _: impl Fn(DragDropEvent) -> bool + 'static) -> Self { self }
    pub fn with_url(mut self, url: impl Into<String>) -> Self { self.0.url = url.into(); self }
    pub fn with_ipc_handler(mut self, f: impl Fn(Request<String>) + 'static) -> Self { self.0.ipc = Some(Box::new(f)); self }
    pub fn with_asynchronous_custom_protocol(mut self, _: String, f: impl Fn(&str, Request<Vec<u8>>, RequestAsyncResponder) + 'static) -> Self {
        self.0.fichiers = Some(Box::new(f));
        self
    }
    /// Ouvre la session : la page peut se connecter.
    pub fn build(self) -> Result<WebView> {
        serveur()?;
        GESTES.with(|g| *g.borrow_mut() = self.0);
        let mut e = etat();
        e.scripts.clear();
        e.ouverte = Some(Instant::now());
        e.vue = None;
        Ok(WebView(()))
    }
}

pub struct WebView(());

impl WebView {
    pub fn evaluate_script(&self, script: &str) -> Result<()> {
        let mut e = etat();
        // Une page qui ne lit plus ne doit pas remplir la memoire.
        if e.scripts.len() >= 512 { e.scripts.pop_front(); }
        e.scripts.push_back(script.to_string());
        drop(e);
        partage().signal.notify_all();
        Ok(())
    }
    pub fn set_visible(&self, _: bool) -> Result<()> { Ok(()) }
    pub fn set_bounds(&self, _: Rect) -> Result<()> { Ok(()) }
}

impl Drop for WebView {
    fn drop(&mut self) {
        let mut e = etat();
        e.ouverte = None;
        e.travaux.clear();
        drop(e);
        GESTES.with(|g| *g.borrow_mut() = Gestes::default());
        partage().signal.notify_all();
    }
}

// --- Le fil principal de frame-rust ------------------------------------------

enum Travail { Message(String), Fichier(Request<Vec<u8>>, RequestAsyncResponder) }

#[derive(Default)]
struct Etat {
    travaux: VecDeque<Travail>,
    scripts: VecDeque<String>,
    ouverte: Option<Instant>,
    /// Derniere fois que la page attendait des scripts ; `en_ligne` : elle attend.
    vue: Option<Instant>,
    en_ligne: u32,
    reveil: bool,
    choix: Option<Option<PathBuf>>,
}

struct Partage { etat: Mutex<Etat>, signal: Condvar }

fn partage() -> &'static Partage {
    static P: OnceLock<Partage> = OnceLock::new();
    P.get_or_init(|| Partage { etat: Mutex::default(), signal: Condvar::new() })
}

fn etat() -> MutexGuard<'static, Etat> { partage().etat.lock().unwrap_or_else(|e| e.into_inner()) }

/// Traite les demandes arrivees. Sur le fil principal seulement.
pub fn pompe() {
    // Fermee, la page attend que frame-rust la rouvre.
    if GESTES.with(|g| g.borrow().fichiers.is_none()) { return; }
    let travaux = std::mem::take(&mut etat().travaux);
    GESTES.with(|g| {
        let g = g.borrow();
        for t in travaux {
            match t {
                Travail::Message(m) => if let (Some(f), Ok(r)) = (&g.ipc, Request::builder().uri(&g.url).body(m)) { f(r) },
                Travail::Fichier(r, reponse) => if let Some(f) = &g.fichiers { f("", r, reponse) },
            }
        }
    });
}

/// Dort jusqu'a une demande, un `reveille`, ou `ms`.
pub fn attends(ms: u32) {
    let fin = Instant::now() + Duration::from_millis(ms.into());
    let mut e = etat();
    let ouverte = e.ouverte.is_some();
    while !(ouverte && !e.travaux.is_empty()) && !e.reveil {
        let Some(reste) = fin.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) else { break };
        e = partage().signal.wait_timeout(e, reste).unwrap_or_else(|e| e.into_inner()).0;
    }
    e.reveil = false;
}

pub fn reveille() {
    etat().reveil = true;
    partage().signal.notify_all();
}

/// La personne a-t-elle ferme la fenetre ?
pub fn fermee() -> bool {
    let e = etat();
    let Some(ouverte) = e.ouverte else { return false };
    match e.vue {
        _ if e.en_ligne > 0 => false,
        Some(v) => v.elapsed() > SILENCE,
        None => ouverte.elapsed() > PREMIERE_VISITE,
    }
}

/// Demande un fichier ou un dossier dans la page, et attend la reponse, comme
/// le fait la boite de dialogue d'un autre bureau.
pub fn choisis(titre: &str, dossier: bool, extensions: &[&str]) -> Option<PathBuf> {
    etat().choix = None;
    let ordre = serde_json::json!({ "titre": titre, "dossier": dossier, "extensions": extensions });
    WebView::evaluate_script(&std::mem::ManuallyDrop::new(WebView(())), &format!("window.__fondsChoisis({ordre});")).ok()?;
    let mut e = etat();
    loop {
        if let Some(c) = e.choix.take() { return c; }
        if e.en_ligne == 0 && e.vue.is_none_or(|v| v.elapsed() > SILENCE) { return None; }
        e = partage().signal.wait_timeout(e, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
    }
}

// --- Le serveur ----------------------------------------------------------------

struct Serveur { port: u16, cle: String }

fn serveur() -> Result<&'static Serveur> {
    static S: OnceLock<std::result::Result<Serveur, String>> = OnceLock::new();
    S.get_or_init(|| ouvre().map_err(|e| e.to_string())).as_ref().map_err(|e| Error(e.clone()))
}

fn ouvre() -> std::io::Result<Serveur> {
    let mut o = [0u8; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut o)?;
    let cle: String = o.iter().map(|b| format!("{b:02x}")).collect();
    let ecoute = TcpListener::bind(("127.0.0.1", 0))?;
    let port = ecoute.local_addr()?.port();
    // Le lanceur lit l'adresse ici : fichier prive, pose d'un coup.
    if let Some(chemin) = std::env::var_os("BO_FONDS_ADRESSE").map(PathBuf::from) {
        use std::os::unix::fs::OpenOptionsExt;
        let neuf = chemin.with_extension("neuf");
        let _ = std::fs::remove_file(&neuf);
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&neuf)?
            .write_all(format!("http://127.0.0.1:{port}/?cle={cle}").as_bytes())?;
        std::fs::rename(&neuf, &chemin)?;
    }
    std::thread::Builder::new().name("fonds-serveur".into()).spawn(move || {
        for flux in ecoute.incoming().flatten() {
            let _ = std::thread::Builder::new().name("fonds-page".into()).spawn(move || { let _ = sert(flux); });
        }
    })?;
    Ok(Serveur { port, cle })
}

struct Demande { methode: String, cible: String, entetes: Vec<(String, String)>, corps: Vec<u8> }

impl Demande {
    fn lit(flux: &TcpStream) -> std::io::Result<Option<Self>> {
        let mut l = BufReader::new(flux.take(ENTETES_MAX));
        let mut ligne = String::new();
        l.read_line(&mut ligne)?;
        let mut mots = ligne.split_whitespace();
        let (Some(methode), Some(cible)) = (mots.next(), mots.next()) else { return Ok(None) };
        let (methode, cible) = (methode.to_string(), cible.to_string());
        let mut entetes = Vec::new();
        loop {
            let mut ligne = String::new();
            if l.read_line(&mut ligne)? == 0 { return Ok(None); }
            if ligne.trim().is_empty() { break; }
            if let Some((n, v)) = ligne.split_once(':') { entetes.push((n.trim().to_ascii_lowercase(), v.trim().to_string())); }
        }
        let taille = entetes.iter().find(|e| e.0 == "content-length").and_then(|e| e.1.parse().ok()).unwrap_or(0usize);
        if taille > CORPS_MAX { return Ok(None); }
        l.get_mut().set_limit(taille as u64);
        let mut corps = vec![0; taille];
        l.read_exact(&mut corps)?;
        Ok(Some(Self { methode, cible, entetes, corps }))
    }
    fn entete(&self, nom: &str) -> Option<&str> { self.entetes.iter().find(|e| e.0 == nom).map(|e| e.1.as_str()) }
}

fn egal(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |n, (x, y)| n | (x ^ y)) == 0
}

fn sert(mut flux: TcpStream) -> std::io::Result<()> {
    let Ok(s) = serveur_pret() else { return Ok(()) };
    flux.set_read_timeout(Some(Duration::from_secs(10)))?;
    flux.set_write_timeout(Some(Duration::from_secs(20)))?;
    let Some(d) = Demande::lit(&flux)? else { return Ok(()) };
    let adresse = format!("127.0.0.1:{}", s.port);
    // Un site ouvert dans Nautile ne doit ni lire la page ni lui parler : le nom
    // d'hote, la cle et l'origine sont exiges.
    if d.entete("host") != Some(&adresse) { return ecrit(&mut flux, 403, "text/plain", &[], b"refus"); }
    let (chemin, requete) = d.cible.split_once('?').unwrap_or((&d.cible, ""));
    if chemin == "/" && requete.strip_prefix("cle=").is_some_and(|c| egal(c, &s.cle)) {
        let temoin = format!("{TEMOIN}={}; Path=/; HttpOnly; SameSite=Strict", s.cle);
        return ecrit(&mut flux, 303, "text/plain", &[("Set-Cookie", &temoin), ("Location", "/index.html")], b"");
    }
    let connu = d.entete("cookie").is_some_and(|c| c.split(';')
        .filter_map(|p| p.trim().split_once('=')).any(|(n, v)| n == TEMOIN && egal(v, &s.cle)));
    if !connu { return ecrit(&mut flux, 403, "text/plain", &[], b"refus"); }
    if d.methode == "POST" {
        if d.entete("origin").is_some_and(|o| o != format!("http://{adresse}")) || d.entete("x-fonds") != Some("1") {
            return ecrit(&mut flux, 403, "text/plain", &[], b"refus");
        }
        let corps = String::from_utf8_lossy(&d.corps).into_owned();
        return match chemin {
            "/_message" => {
                etat().travaux.push_back(Travail::Message(corps));
                partage().signal.notify_all();
                ecrit(&mut flux, 200, "text/plain", &[], b"")
            }
            "/_choix" => {
                etat().choix = Some((!corps.is_empty()).then(|| corps.into()));
                partage().signal.notify_all();
                ecrit(&mut flux, 200, "text/plain", &[], b"")
            }
            "/_dossier" => ecrit(&mut flux, 200, "application/json", &[], dossier(&corps).as_bytes()),
            "/_scripts" => ecrit(&mut flux, 200, "application/json", &[], scripts().as_bytes()),
            _ => ecrit(&mut flux, 404, "text/plain", &[], b""),
        };
    }
    if chemin == "/_pont.js" { return ecrit(&mut flux, 200, "application/javascript; charset=utf-8", &[], PONT.as_bytes()); }
    // Le reste est a frame-rust.
    let Ok(r) = Request::builder().uri(format!("http://{adresse}{}", d.cible)).body(Vec::new()) else {
        return ecrit(&mut flux, 400, "text/plain", &[], b"");
    };
    let (envoi, retour) = sync_channel(1);
    etat().travaux.push_back(Travail::Fichier(r, RequestAsyncResponder(envoi)));
    partage().signal.notify_all();
    let Ok(r) = retour.recv_timeout(Duration::from_secs(30)) else { return ecrit(&mut flux, 504, "text/plain", &[], b"") };
    let genre = r.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("application/octet-stream").to_string();
    let cache = r.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()).unwrap_or("no-store").to_string();
    let code: StatusCode = r.status();
    let mut corps = r.into_body();
    if chemin == "/index.html" {
        // Le pont doit exister avant le code de la page.
        let page = String::from_utf8_lossy(&corps).replacen("<script src=\"app.js\">", "<script src=\"_pont.js\"></script>\n  <script src=\"app.js\">", 1);
        corps = Cow::Owned(page.into_bytes());
    }
    ecrit(&mut flux, code.as_u16(), &genre, &[("Cache-Control", &cache)], &corps)
}

/// `ouvre` ecoute avant que `serveur` ait range sa valeur.
fn serveur_pret() -> Result<&'static Serveur> { serveur() }

/// Les scripts en attente, ou une liste vide au bout d'un moment.
fn scripts() -> String {
    let fin = Instant::now() + ATTENTE;
    let mut e = etat();
    e.en_ligne += 1;
    while e.scripts.is_empty() && e.ouverte.is_some() {
        let Some(reste) = fin.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) else { break };
        e = partage().signal.wait_timeout(e, reste).unwrap_or_else(|e| e.into_inner()).0;
    }
    let liste: Vec<String> = e.scripts.drain(..).collect();
    e.en_ligne -= 1;
    e.vue = Some(Instant::now());
    serde_json::to_string(&liste).unwrap_or_else(|_| "[]".into())
}

/// Le contenu d'un dossier, pour le choix d'un fichier.
fn dossier(chemin: &str) -> String {
    let chemin = PathBuf::from(if chemin.starts_with('/') { chemin } else { "/home/atelier" });
    let mut dossiers = Vec::new();
    let mut fichiers = Vec::new();
    for e in std::fs::read_dir(&chemin).into_iter().flatten().flatten().take(5000) {
        let nom = e.file_name().to_string_lossy().into_owned();
        if nom.starts_with('.') { continue; }
        if e.path().is_dir() { dossiers.push(nom) } else { fichiers.push(nom) }
    }
    dossiers.sort_by_key(|n| n.to_lowercase());
    fichiers.sort_by_key(|n| n.to_lowercase());
    serde_json::json!({ "chemin": chemin, "parent": chemin.parent(), "dossiers": dossiers, "fichiers": fichiers }).to_string()
}

fn ecrit(flux: &mut TcpStream, code: u16, genre: &str, entetes: &[(&str, &str)], corps: &[u8]) -> std::io::Result<()> {
    let mut tete = format!("HTTP/1.1 {code} -\r\nContent-Type: {genre}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n", corps.len());
    if !entetes.iter().any(|e| e.0 == "Cache-Control") { tete.push_str("Cache-Control: no-store\r\n"); }
    for (n, v) in entetes { tete.push_str(&format!("{n}: {v}\r\n")); }
    tete.push_str("\r\n");
    flux.write_all(tete.as_bytes())?;
    flux.write_all(corps)?;
    flux.flush()
}
