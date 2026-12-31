//! Shell interactif Unix-like de Bouchaud OS.
//!
//! `mod.rs` contient la boucle principale, le decoupage en arguments et le
//! dispatcher de commandes. L'implementation de chaque commande vit dans
//! `commands.rs`.

pub(crate) mod agent;
mod bureau;
mod mots;
pub use mots::{hors_guillemets, mots as mots_de, remainder_after_tokens, tokenize};
pub mod commands;
pub mod editor;
pub mod history;

use crate::drivers::keyboard::{self, Key};
use crate::drivers::vga::{self, COLOR_GREEN, COLOR_CYAN, COLOR_DEFAULT, COLOR_RED};
use crate::fs::ramfs;
use crate::kernel::dmesg;
use crate::users;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use crate::kernel::sync::SpinLock;
use core::sync::atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering};

// BOUCHAUD_SHELL_ETAT_VERROUILLE_V1 -- la fenetre Terminal execute une commande
// sur son fil pendant que le bureau lit les variables exportees sur le sien :
// un `export` pouvait deplacer le tableau sous une lecture en cours.

/// Code de retour de la derniere commande (consultable via `$?`).
static LAST_STATUS: AtomicI32 = AtomicI32::new(0);
pub(crate) fn last_status() -> i32 { LAST_STATUS.load(Ordering::Acquire) }
fn set_status(c: i32) { LAST_STATUS.store(c, Ordering::Release) }

/// Entree standard transmise a une commande via un pipe (`cmd1 | cmd2`).
static STDIN: SpinLock<Option<Vec<u8>>> = SpinLock::new(None);
fn set_stdin(data: Option<Vec<u8>>) {
    // L'ancienne valeur est liberee apres le verrou.
    let _ancienne = core::mem::replace(&mut *STDIN.lock(), data);
}
/// Recupere (et consomme) l'entree standard fournie par un pipe.
pub fn take_stdin_octets() -> Option<Vec<u8>> { STDIN.lock().take() }
/// La meme, pour une commande qui traite du texte.
pub fn take_stdin() -> Option<String> { take_stdin_octets().map(|o| String::from_utf8_lossy(&o).into_owned()) }

/// Une sortie trop longue pour un tube ou un fichier : ce qui en manque ne se
/// verrait pas, alors rien n'est transmis.
///
/// Un bit par sortie emboitee, celle qui deborde et celles qui la contiennent :
/// `a | b > f` ne doit pas ecrire dans `f` l'excuse de `a`.
static DEBORDE: AtomicU64 = AtomicU64::new(0);
fn bit(profondeur: usize) -> u64 { 1 << profondeur.min(63) }
pub(crate) fn deborde() { DEBORDE.fetch_or(bit(TRANSMISSIONS.load(Ordering::Acquire)), Ordering::AcqRel); }
/// Sorties en cours vers un tube ou un fichier, et non vers quelqu'un.
static TRANSMISSIONS: AtomicUsize = AtomicUsize::new(0);
pub(crate) fn transmet() -> bool { TRANSMISSIONS.load(Ordering::Acquire) != 0 }
fn commence_sortie() {
    TRANSMISSIONS.fetch_add(1, Ordering::AcqRel);
    vga::capture_start();
}
/// Ce qu'un etage a ecrit, ou `None` (et c'est dit) s'il y en avait trop.
fn sortie_entiere() -> Option<Vec<u8>> {
    let profondeur = TRANSMISSIONS.fetch_sub(1, Ordering::AcqRel);
    let o = vga::capture_take().unwrap_or_default();
    if DEBORDE.fetch_and(!bit(profondeur), Ordering::AcqRel) & bit(profondeur) == 0 { return Some(o); }
    if profondeur > 1 { deborde(); }
    println!("sortie trop longue ({} Mio au plus) : rien n'a été transmis", crate::gui::apps::terminal_exec::TRANSMIS_MAX >> 20);
    None
}

/// Les erreurs d'un programme quand elles ne suivent pas sa sortie ; `None` :
/// elles la suivent, dans l'ordre ou elles viennent.
static ERREURS: SpinLock<Option<Vec<u8>>> = SpinLock::new(None);
pub(crate) fn erreurs_a_part() -> bool { ERREURS.lock().is_some() }
pub(crate) fn note_erreurs(octets: &[u8]) {
    const MAX: usize = 1 << 20;
    if let Some(e) = ERREURS.lock().as_mut() {
        if e.len() > MAX { return; }
        e.extend_from_slice(octets);
        if e.len() > MAX { e.extend_from_slice("\n(erreurs coupées à 1 Mio)\n".as_bytes()); }
    }
}
/// Vers qui regarde : le tube ou le fichier de la ligne n'en voit rien.
fn a_la_personne(octets: &[u8]) {
    if octets.is_empty() { return; }
    if erreurs_a_part() { note_erreurs(octets) }
    else if transmet() { vga::capture_octets(octets); }
    else { print!("{}", String::from_utf8_lossy(octets)); }
}

// --- Variables d'environnement --------------------------------------------

static ENV: SpinLock<Vec<(String, String)>> = SpinLock::new(Vec::new());

fn env_set(name: &str, val: &str) {
    let mut env = ENV.lock();
    match env.iter_mut().find(|(k, _)| k == name) {
        Some((_, v)) => *v = val.to_string(),
        None => env.push((name.to_string(), val.to_string())),
    }
}

/// Pose une variable exportee avant l'entree dans le bureau.
///
/// Le Stage 2 n'execute pas `/autorun`, contrairement au chemin historique.
/// Cette API volontairement etroite permet au boot de fournir a Ladybird le
/// meme environnement sans exposer les details internes du shell.
pub fn set_exported_for_boot(name: &str, value: &str) {
    env_set(name, value);
}

fn env_get(name: &str) -> Option<String> {
    ENV.lock().iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

fn env_unset(name: &str) { ENV.lock().retain(|(k, _)| k != name) }

/// Repertoires ou chercher un programme nomme sans barre oblique.
///
/// `PATH` s'il est defini par l'utilisateur, sinon les emplacements ou
/// Bouchaud installe ses programmes. `/usr/libexec` n'y figure pas : ce qui
/// s'y trouve est lance par son chemin complet, par un hote qui le connait.
pub fn path_de_recherche() -> String {
    env_get("PATH").unwrap_or_else(|| String::from("/bin:/usr/bin:/usr/local/bin:/"))
}

/// Variables exportees par le shell, sous la forme `NOM=valeur`.
///
/// Ce que `export` a pose doit atteindre le programme lance : sans cela, un
/// `export QT_QPA_PLATFORM=...` n'aurait aucun effet, ce qui est exactement le
/// contraire de ce qu'attend quiconque a deja utilise un shell.
pub fn exported() -> Vec<String> {
    ENV.lock()
        .iter()
        .map(|(k, v)| alloc::format!("{}={}", k, v))
        .collect()
}

fn env_list() {
    // L'affichage peut attendre la console : jamais sous le verrou.
    for ligne in exported() { println!("{}", ligne); }
}

/// Retire les guillemets d'un mot, comme la *suppression de guillemets* POSIX
/// (Shell Command Language, 2.2).
///
/// ## Pourquoi cette fonction existe
///
/// Un shell traite une ligne en deux temps : d'abord il developpe (`$NOM`,
/// `$?`), ensuite il **retire** les guillemets qui ont protege le texte pendant
/// le developpement. Le second temps manquait ici. Ecrire
///
/// ```text
/// export BOUCHAUD_M9_URL='https://example.com/'
/// ```
///
/// posait donc la valeur `'https://example.com/'`, apostrophes comprises, et
/// `getenv()` la rendait telle quelle au programme. Ladybird recevait alors une
/// chaine qui ne commence pas par une lettre : l'analyseur d'URL WHATWG sort a
/// l'etat *scheme start*, et la navigation s'arretait sur `M9_URL_INVALID`
/// avant meme d'atteindre RequestServer.
///
/// Le defaut ne se voyait pas depuis l'integration continue, qui ecrit ses
/// `autorun` a la main et sans guillemets, mais `run.ps1` cite la valeur — a
/// juste titre : une URL vient de la ligne de commande, et un shell qui ne
/// permet pas de proteger une donnee invite a l'injection.
///
/// ## Ce qui est implemente
///
/// Les trois formes de citation POSIX, et rien d'autre :
///
/// * `'...'` : tout est litteral, aucun echappement possible a l'interieur ;
///   la juxtaposition `'\''` — fermer, echapper, rouvrir — est l'idiome par
///   lequel on ecrit une apostrophe, et il fonctionne ici parce que la
///   concatenation de segments est ce que fait la boucle.
/// * `"..."` : `\` ne protege que `"`, `\`, `` ` `` et `$` ; devant tout autre
///   caractere il reste litteral, ce qui preserve les chemins Windows.
/// * `\c` hors guillemets : `c` est pris litteralement.
///
/// Ni developpement (deja fait en amont), ni decoupage en mots : la valeur d'une
/// affectation est un seul mot par construction.
pub fn unquote(word: &str) -> String {
    // Le cas de loin le plus frequent : rien a retirer, rien a reconstruire.
    if !contains(word, "'") && !contains(word, "\"") && !contains(word, "\\") {
        return String::from(word);
    }

    // Parcours par caracteres et non par octets : une valeur peut porter de
    // l'UTF-8 (un chemin accentue, un domaine internationalise deja converti),
    // et le recopier octet par octet dans un `char` le detruirait.
    let mut out = String::new();
    let mut reste = word.chars().peekable();

    while let Some(c) = reste.next() {
        match c {
            // Guillemets simples : tout est litteral jusqu'a la fermeture.
            '\'' => {
                for c in reste.by_ref() {
                    if c == '\'' { break; }
                    out.push(c);
                }
            }
            // Guillemets doubles : la barre oblique inverse ne protege que
            // quatre caracteres ; ailleurs elle vaut pour elle-meme.
            '"' => {
                while let Some(c) = reste.next() {
                    if c == '"' { break; }
                    if c == '\\' {
                        match reste.peek() {
                            Some(&suivant @ ('"' | '\\' | '`' | '$')) => {
                                out.push(suivant);
                                reste.next();
                            }
                            _ => out.push('\\'),
                        }
                        continue;
                    }
                    out.push(c);
                }
            }
            // Hors guillemets, elle protege le caractere suivant, quel qu'il soit.
            '\\' => match reste.next() {
                Some(suivant) => out.push(suivant),
                None => out.push('\\'),
            },
            c => out.push(c),
        }
    }

    out
}

/// Traite `export NOM=valeur` (a partir de la ligne complete).
fn env_export(line: &str) {
    let rest = remainder_after_tokens(line, 1);
    match rest.find('=') {
        Some(p) => {
            let name = trim(&rest[..p]);
            let val = trim(&rest[p + 1..]);
            if name.is_empty() { println!("usage: export NOM=valeur"); return; }
            // La valeur est une donnee, pas du texte a afficher : les guillemets
            // qui l'ont protegee ne doivent pas se retrouver dans `getenv()`.
            env_set(name, &unquote(val));
        }
        None => {
            // `export NOM` sans valeur : variable vide.
            if rest.is_empty() { env_list(); } else { env_set(trim(rest), ""); }
        }
    }
}

/// BOUCHAUD_ARBORESCENCE_COHERENTE_V1 -- TOUTES les commandes internes : les
/// motifs de `dispatch`, ni plus ni moins (`tools/verifie-commandes-internes.py`
/// le verifie a chaque CI). C'est le registre que consulte `type` ; `COMMANDS`
/// n'est que la liste de completion (revue #302 : elle en omettait).
pub const INTERNES: &[&str] = &[
    "alloctest", "apparence", "append", "apps", "arp", "arping", "ata-integrite", "banc-present", "banc-trame",
    "bip", "bluetooth", "bo-update", "bootlog", "breakpoint", "cat", "cd", "chmod",
    "chown", "clear", "compta-injection", "console-async", "contexte-banc", "continuation-banc",
    "cp", "cpuinfo", "date", "desktop", "devices", "df", "dhcp", "diag-save", "diagnostic", "disktest",
    "disques-internes", "dmesg", "dns", "dnsdiag", "echo", "edit", "elfinfo", "env", "ethinfo",
    "exec", "exit", "export", "expr-selftest", "false", "fautes", "fenetres", "ferme", "find", "free",
    "git", "gpu-composition", "gpu-curseur", "gpu-irq", "gpu-tampon", "gpu-trame", "gpuinfo", "grep",
    "gui", "gui-surface", "halt", "head", "help", "historique", "history", "http", "hwinfo", "hwtest",
    "id", "ifconfig", "ifup", "installer", "interrupts", "ip", "ipc-attribution", "journal", "kill",
    "launch", "logout", "ls", "lspci", "lsusb", "luminosite", "meminfo", "memtop", "mkdir", "mkfs.bfs", "mount",
    "mv", "nano", "netbanc-dhcp", "netbanc-rx", "netdiag", "netetat", "nice", "nslookup",
    "nvme-parallele", "nvmetest", "ordo-cession", "ordo-rejet-injecte", "ordo-variante",
    "ouvre", "panic-test", "paquets", "passwd", "permissions", "persist-test", "ping", "poll-selftest", "pourquoi", "poweroff", "preuve-internet",
    "profil-rip", "ps", "pwd", "reboot",
    "resource-selftest", "resstat", "reveil-precis", "rm", "rmdir", "roadmap", "route", "run",
    "rustrover", "safe-mode", "sched-latence", "serial-test",
    "serie-banc-attend", "serie-detenteur-suspendu", "serie-dormeur-masque", "serie-lente",
    "serie-minuteur-perdu", "serie-rafale-masquee", "serie-verrou-suspendu", "services", "session",
    "shutdown", "smoltest", "smpstat", "sonde-ecriture-interne", "source", "stat", "strace", "su",
    "sync", "syscalls", "sysinfo", "tail", "tasks", "ticks", "tls-selftest", "touch", "tree",
    "true", "type", "uname", "unset", "uptime", "usbetat", "usbfault", "usbvolume", "useradd",
    "userdel", "usermode", "users", "version", "vmstat", "volume", "wc",
    "wget", "which", "whoami", "wifi", "write",
];

/// Liste des commandes connues, pour la tab-completion.
pub const COMMANDS: &[&str] = &[
    "diagnostic", "historique", "pourquoi", "permissions", "ouvre", "ferme", "fenetres", "apparence", "luminosite", "paquets",
    "help", "clear", "version", "uname", "sysinfo", "cpuinfo", "meminfo", "resstat", "memtop", "gpuinfo", "resource-selftest", "alloctest",
    "devices", "dmesg", "journal", "history", "uptime", "ticks", "interrupts", "breakpoint",
    "serial-test", "panic-test", "roadmap", "whoami", "id", "users", "useradd",
    "userdel", "passwd", "su", "pwd", "ls", "tree", "cd", "mkdir", "touch", "cat",
    "write", "append", "nano", "edit", "rm", "rmdir", "cp", "mv", "stat", "chmod", "chown",
    "echo", "date", "expr-selftest", "grep", "wc", "head", "tail", "find", "lspci", "lsusb", "usbetat", "usbfault", "usbvolume", "ping", "ifconfig",
    "ip", "route", "arp", "dhcp", "dns", "mount", "df", "sync",
    "installer", "bo-update", "mkfs.bfs", "true", "false", "logout", "exit", "poweroff", "halt", "shutdown",
    "export", "env", "unset", "run",
    "source", "desktop", "gui", "banc-present", "gpu-irq", "gpu-tampon", "gpu-trame", "gpu-curseur", "gpu-composition", "banc-trame", "reveil-precis", "ordo-variante", "ordo-cession", "ps", "fautes", "kill", "free", "syscalls", "apps", "launch",
    "ifup", "bip", "volume", "wifi", "bluetooth", "nice", "arping", "ethinfo", "netetat", "netdiag", "netbanc-rx", "netbanc-dhcp", "dnsdiag", "services", "nslookup", "wget", "http", "preuve-internet", "tls-selftest",
    "smoltest", "nvme-parallele", "sched-latence",
    "type", "which", "hwinfo", "hwtest", "bootlog", "nvmetest", "disktest", "ata-integrite", "persist-test", "safe-mode",
    "disques-internes", "sonde-ecriture-interne",
    "diag-save",
    "exec", "elfinfo", "usermode", "poll-selftest", "tasks", "vmstat", "strace", "profil-rip",
    "ipc-attribution",
];

/// Operateur reliant un segment de commande au precedent.
#[derive(Clone, Copy, PartialEq)]
enum Sep { Always, And, Or }

/// Point d'entree du shell : ecran de connexion, puis session, en boucle.
pub fn run() -> ! {
    loop {
        let uid = login_screen();
        users::ouvre_session(uid);
        dmesg::log("shell: session ouverte");
        session_loop();
        dmesg::log("shell: session fermee");
    }
}

/// Premier demarrage : aucun compte n'a de mot de passe.
///
/// # Pourquoi cet ecran existe
///
/// Les comptes naissaient avec leur nom comme mot de passe -- `root:root`.
/// C'est le meme sur toutes les installations, presque jamais change, et il
/// suffit a lui seul pour prendre l'uid 0. Ils naissent desormais verrouilles.
///
/// Mais « verrouille » et « inaccessible » ne doivent pas se confondre : sans
/// mot de passe par defaut ET sans enrolement, plus personne n'ouvrirait la
/// machine. On demande donc le mot de passe de `root` au premier demarrage,
/// une fois, avant toute connexion. C'est l'endroit exact ou l'utilisateur
/// decide du secret, au lieu d'en heriter un.
fn premiere_configuration() {
    let mut premier = [0u8; 64];
    let mut second = [0u8; 64];
    loop {
        vga::set_color(COLOR_CYAN);
        println!("");
        println!("=== Bouchaud OS - premier demarrage ===");
        vga::set_color(COLOR_DEFAULT);
        println!("Aucun mot de passe n'est defini. Choisissez celui de root.");

        print!("Nouveau mot de passe: ");
        let n1 = keyboard::read_secret(&mut premier);
        println!("");
        if n1 == 0 {
            vga::set_color(COLOR_RED);
            println!("Un mot de passe vide n'ouvrirait rien : recommencez.");
            vga::set_color(COLOR_DEFAULT);
            continue;
        }

        print!("Confirmer: ");
        let n2 = keyboard::read_secret(&mut second);
        println!("");
        if premier[..n1] != second[..n2] {
            vga::set_color(COLOR_RED);
            println!("Les deux saisies different : recommencez.");
            vga::set_color(COLOR_DEFAULT);
            continue;
        }

        let mot = unsafe { core::str::from_utf8_unchecked(&premier[..n1]) };
        match users::set_password("root", mot) {
            Ok(()) => {
                vga::set_color(COLOR_GREEN);
                println!("Mot de passe de root enregistre.");
                vga::set_color(COLOR_DEFAULT);
                dmesg::log("users: mot de passe root defini au premier demarrage");
                return;
            }
            Err(raison) => {
                vga::set_color(COLOR_RED);
                println!("passwd: {}", raison);
                vga::set_color(COLOR_DEFAULT);
            }
        }
    }
}

/// Ecran de connexion : demande utilisateur + mot de passe jusqu'a reussite.
fn login_screen() -> u16 {
    let mut name_buf = [0u8; 64];
    let mut pass_buf = [0u8; 64];
    if users::aucun_mot_de_passe_defini() {
        premiere_configuration();
    }
    loop {
        vga::set_color(COLOR_CYAN);
        println!("");
        println!("=== Bouchaud OS - connexion ===");
        vga::set_color(COLOR_DEFAULT);
        print!("login: ");
        let nlen = keyboard::read_line(&mut name_buf);
        let name = trim(unsafe { core::str::from_utf8_unchecked(&name_buf[..nlen]) });
        if name.is_empty() { continue; }

        print!("Mot de passe: ");
        let plen = keyboard::read_secret(&mut pass_buf);
        println!("");
        let pass = unsafe { core::str::from_utf8_unchecked(&pass_buf[..plen]) };

        match users::authenticate(name, pass) {
            Some(uid) => {
                vga::set_color(COLOR_GREEN);
                println!("Bienvenue, {} !", name);
                vga::set_color(COLOR_DEFAULT);
                return uid;
            }
            None => {
                vga::set_color(COLOR_RED);
                println!("login: identifiants invalides");
                vga::set_color(COLOR_DEFAULT);
            }
        }
    }
}

/// Affiche l'invite de commande.
fn print_prompt(cwd: usize) {
    vga::set_color(COLOR_GREEN);
    print!("{}@bouchaud-os:", users::session().username());
    vga::set_color(COLOR_CYAN);
    ramfs::print_path(&ramfs::fs(), cwd);
    vga::set_color(COLOR_GREEN);
    print!("$ ");
    vga::set_color(COLOR_DEFAULT);
}

/// Le dossier courant du shell texte, pour l'agent.
struct Ici(usize);
impl agent::Lieu for Ici {
    fn interne(&self, nom: &str) -> bool { INTERNES.contains(&nom) }
    fn programme(&self, nom: &str) -> bool { commands::resout_programme(nom, self.0).is_some() }
    fn est_dossier(&self, chemin: &str) -> bool {
        let fs = ramfs::fs();
        fs.resolve(chemin, self.0).is_some_and(|i| fs.nodes[i].kind == ramfs::NodeKind::Dir)
    }
    fn note(&self, ligne: &str) { crate::serial_println!("{}", ligne) }
}

/// Boucle de session : prompt + execution, jusqu'a `logout`/`exit`.
fn session_loop() {
    let mut cwd = ramfs::fs().resolve(&users::session().home(), 0).unwrap_or(0);
    let mut line_buf = [0u8; 256];
    let mut agent = agent::Agent::default();

    loop {
        print_prompt(cwd);
        let len = read_command(&mut line_buf, cwd);
        let line = unsafe { core::str::from_utf8_unchecked(&line_buf[..len]) };
        let trimmed = trim(line);
        if trimmed.is_empty() { continue; }

        history::record(trimmed);
        dmesg::log("shell: commande executee");

        if trimmed == "logout" || trimmed == "exit" {
            let chemin = ramfs::path_string(&ramfs::fs(), cwd);
            crate::kernel::blackbox::terminal_commande("tty", &chemin, trimmed);
            crate::kernel::blackbox::terminal_sortie_texte("tty", "Deconnexion.");
            crate::kernel::blackbox::terminal_resultat("tty", 0);
            println!("Deconnexion.");
            return;
        }
        let suite = agent.reponse_ecrite(trimmed, &Ici(cwd)).unwrap_or_else(|| agent.interprete(trimmed, &Ici(cwd)));
        match suite {
            agent::Suite::Dit(texte) => println!("{}", texte),
            agent::Suite::Choisis => println!("{}", agent.question_ecrite()),
            // L'Assistant est un programme du bureau.
            agent::Suite::Demande(_) => println!("Je n'ai pas compris. Toutes les commandes : help"),
            agent::Suite::Execute { ligne, dit } => {
                if !dit.is_empty() { println!("{}\n  $ {}", dit, ligne); }
                run_line_journalisee("tty", &ligne, &mut cwd);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Editeur de ligne : historique (fleches) + tab-completion
// ---------------------------------------------------------------------------

/// Lit une commande avec navigation dans l'historique et completion.
fn read_command(buf: &mut [u8], cwd: usize) -> usize {
    let mut len = 0usize;
    let mut hist: i32 = -1; // -1 = ligne en cours (pas de navigation)

    loop {
        match keyboard::read_key() {
            Key::Enter => { println!(""); return len; }
            Key::Backspace => { if len > 0 { len -= 1; print!("\x08"); } }
            Key::Char(c) => {
                if len < buf.len() { buf[len] = c; len += 1; print!("{}", c as char); }
            }
            Key::Up => {
                let n = history::len() as i32;
                if n > 0 && hist + 1 < n {
                    hist += 1;
                    if let Some(e) = history::nth_recent(hist as usize) { line_set(buf, &mut len, e); }
                }
            }
            Key::Down => {
                if hist > 0 {
                    hist -= 1;
                    if let Some(e) = history::nth_recent(hist as usize) { line_set(buf, &mut len, e); }
                } else if hist == 0 {
                    hist = -1;
                    line_set(buf, &mut len, "");
                }
            }
            Key::Tab => complete(buf, &mut len, cwd),
            _ => {}
        }
    }
}

/// Remplace le contenu affiche de la ligne par `text`.
fn line_set(buf: &mut [u8], len: &mut usize, text: &str) {
    for _ in 0..*len { print!("\x08"); }
    *len = 0;
    for &b in text.as_bytes() {
        if *len < buf.len() { buf[*len] = b; *len += 1; print!("{}", b as char); }
    }
}

fn append_str(buf: &mut [u8], len: &mut usize, s: &str) {
    for &b in s.as_bytes() {
        if *len < buf.len() { buf[*len] = b; *len += 1; print!("{}", b as char); }
    }
}

/// Ce qui complete la fin de `texte` : la suite commune a toutes les reponses
/// possibles, et ces reponses.
pub(crate) fn complements(texte: &str, cwd: usize) -> (String, Vec<String>) {
    let debut = texte.rfind(' ').map_or(0, |i| i + 1);
    let prefixe = &texte[debut..];
    let mut c: Vec<String> = Vec::new();
    if debut == 0 && !prefixe.contains('/') {
        c.extend(COMMANDS.iter().filter(|n| n.starts_with(prefixe)).map(|n| String::from(*n)));
    } else {
        path_candidates(prefixe, cwd, &mut c);
    }
    let commun = longest_common_prefix(&c);
    (String::from(commun.get(prefixe.len()..).unwrap_or("")), c)
}

/// Tab-completion : commande (premier mot) ou chemin (mots suivants).
fn complete(buf: &mut [u8], len: &mut usize, cwd: usize) {
    let text = unsafe { core::str::from_utf8_unchecked(&buf[..*len]) }.to_string();
    let (suite, cands) = complements(&text, cwd);
    if !suite.is_empty() {
        append_str(buf, len, &suite);
    } else if cands.len() > 1 {
        println!("");
        for c in &cands { print!("{}  ", c); }
        println!("");
        print_prompt(cwd);
        print!("{}", text);
    }
}

fn path_candidates(prefix: &str, cwd: usize, out: &mut Vec<String>) {
    // Decoupe en partie repertoire + base a completer.
    let mut slash: Option<usize> = None;
    for (i, b) in prefix.bytes().enumerate() {
        if b == b'/' { slash = Some(i); }
    }
    let (dir, base, dir_prefix) = match slash {
        None => (Some(cwd), prefix, ""),
        Some(0) => (Some(0), &prefix[1..], &prefix[..1]),
        Some(p) => (ramfs::fs().resolve(&prefix[..p], cwd), &prefix[p + 1..], &prefix[..p + 1]),
    };
    let dir = match dir { Some(d) => d, None => return };
    let fs = ramfs::fs();
    for i in fs.enfants(dir) {
        if fs.nodes[i].used && i != dir && fs.nodes[i].parent == dir {
            let name = fs.nodes[i].name_str();
            if name.starts_with(base) {
                let mut s = String::from(dir_prefix);
                s.push_str(name);
                out.push(s);
            }
        }
    }
}

fn longest_common_prefix(items: &[String]) -> String {
    if items.is_empty() { return String::new(); }
    let mut prefix = items[0].clone();
    for it in &items[1..] {
        let a = prefix.as_bytes();
        let b = it.as_bytes();
        let mut k = 0;
        while k < a.len() && k < b.len() && a[k] == b[k] { k += 1; }
        while !prefix.is_char_boundary(k) { k -= 1; }
        prefix.truncate(k);
    }
    prefix
}

// ---------------------------------------------------------------------------
// Execution : chainage ; && ||, redirections > >>, $?
// ---------------------------------------------------------------------------

/// Execute une ligne et enregistre son interaction complete dans la blackbox.
fn run_line_journalisee(source: &str, line: &str, cwd: &mut usize) {
    let chemin = ramfs::path_string(&ramfs::fs(), *cwd);
    crate::kernel::blackbox::terminal_commande(source, &chemin, line);
    vga::terminal_trace_begin();
    run_line(line, cwd);
    vga::terminal_trace_end();
    crate::kernel::blackbox::terminal_resultat(source, last_status());
}

/// Execute un script complet sans clavier ni invite, et renvoie un verdict.
///
/// C'est la porte d'entree du mode non interactif ([`crate::kernel::autorun`]).
/// Chaque commande est reaffichee avant son execution : sans cela, une sortie
/// brute sur COM1 serait illisible, faute de savoir quelle commande l'a
/// produite.
///
/// Le code rendu n'est pas celui de la derniere commande, comme le ferait un
/// shell, mais **le premier code d'echec rencontre**. Le script continue apres
/// une erreur, ce qui est ce qu'on veut d'un scenario de verification : s'il
/// s'arretait au premier echec, il faudrait autant d'executions que de defauts
/// pour tous les voir.
pub fn run_batch(script: &str) -> i32 {
    let mut cwd = ramfs::fs().resolve("/", 0).unwrap_or(0);
    let mut verdict = 0;
    for raw in script.lines() {
        let line = trim(raw);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        println!("+ {}", line);
        set_status(0);
        run_line_journalisee("batch", line, &mut cwd);
        if verdict == 0 && last_status() != 0 {
            verdict = last_status();
        }
    }
    verdict
}

/// Execute une ligne en capturant sa sortie texte (pour le terminal graphique).
pub fn run_capture(line: &str, cwd: &mut usize) -> String {
    vga::capture_start();
    run_line_journalisee("gui", trim(line), cwd);
    String::from_utf8_lossy(&vga::capture_take().unwrap_or_default()).into_owned()
}

/// Decoupe et execute une ligne (chainage + redirections). Un operateur entre
/// guillemets est du texte.
fn run_line(line: &str, cwd: &mut usize) {
    let bytes = line.as_bytes();
    let (mut start, mut i, mut sep) = (0usize, 0usize, Sep::Always);
    while let Some(p) = hors_guillemets(line, i, |b| matches!(b, b';' | b'&' | b'|')) {
        let suivant = match (bytes[p], bytes.get(p + 1)) {
            (b';', _) => (Sep::Always, p + 1),
            (b'&', Some(b'&')) => (Sep::And, p + 2),
            (b'|', Some(b'|')) => (Sep::Or, p + 2),
            _ => { i = p + 1; continue; }
        };
        run_chained(&line[start..p], sep, cwd);
        (sep, start) = suivant;
        i = start;
    }
    run_chained(&line[start..], sep, cwd);
}

fn run_chained(seg: &str, sep: Sep, cwd: &mut usize) {
    let seg = trim(seg);
    // Une ligne interrompue s'arrete la : `sleep 100 ; rm x` n'efface rien.
    if seg.is_empty() || crate::gui::apps::terminal_exec::ligne_interrompue() { return; }
    let run = match sep {
        Sep::Always => true,
        Sep::And => last_status() == 0,
        Sep::Or => last_status() != 0,
    };
    if !run { return; }
    let code = run_pipeline(seg, cwd);
    set_status(code);
}

/// Execute une suite d'etages `cmd1 | cmd2 | ...`. Chacun a ses redirections, et
/// sa sortie devient l'entree du suivant. Les variables sont developpees APRES
/// le decoupage : leur valeur est du texte, jamais un operateur.
fn run_pipeline(ligne: &str, cwd: &mut usize) -> i32 {
    let mut etages: Vec<&str> = Vec::new();
    let mut debut = 0usize;
    // Les `||` ont deja ete traites en amont.
    while let Some(p) = hors_guillemets(ligne, debut, |b| b == b'|') {
        etages.push(&ligne[debut..p]);
        debut = p + 1;
    }
    etages.push(&ligne[debut..]);

    let mut recu: Option<Vec<u8>> = None;
    let mut code = 0;
    let dernier = etages.len() - 1;
    for (i, etage) in etages.iter().enumerate() {
        let etage = match mots::etage(etage) {
            Ok(e) => e,
            Err(raison) => { println!("redirection: {}", raison); return 2; }
        };
        match run_etage(&etage, recu.take(), i < dernier, cwd) {
            Ok((c, sortie)) => (code, recu) = (c, sortie),
            Err(c) => return c,
        }
    }
    code
}

/// Le code de l'etage, et ce qu'il transmet a `suivant`. `Err` : la ligne s'arrete.
fn run_etage(e: &mots::Etage, recu: Option<Vec<u8>>, suivant: bool, cwd: &mut usize) -> Result<(i32, Option<Vec<u8>>), i32> {
    use mots::Vers;
    let nom = |f: &str| unquote(&expand_vars(f));
    let entree = match e.entree {
        Some(f) => Some(commands::entree(&nom(f), *cwd).ok_or(1)?),
        None => recu,
    };
    let commande = expand_vars(trim(&e.commande));
    let capte = suivant || e.sortie != Vers::Suite;
    let a_part = matches!(e.erreurs, Vers::Fichier(..)) || (capte && e.erreurs == Vers::Personne);
    // Une ligne d'un script herite de ce que le script a regle, sauf si elle le change.
    let avant = (a_part || capte || e.erreurs == Vers::Sortie)
        .then(|| core::mem::replace(&mut *ERREURS.lock(), a_part.then(Vec::new)));
    set_stdin(entree);
    if capte { commence_sortie(); }
    let code = dispatch(trim(&commande), cwd);
    let sortie = if capte { sortie_entiere() } else { Some(Vec::new()) };
    set_stdin(None);
    let erreurs = avant.and_then(|a| core::mem::replace(&mut *ERREURS.lock(), a)).unwrap_or_default();

    let mut rate = 0;
    if let Vers::Fichier(f, ajoute) = e.erreurs { rate = commands::redirect(&nom(f), &erreurs, ajoute, *cwd); }
    else { a_la_personne(&erreurs); }
    let mut sortie = sortie.ok_or(1)?;
    match e.sortie {
        Vers::Fichier(f, ajoute) => rate = commands::redirect(&nom(f), &core::mem::take(&mut sortie), ajoute, *cwd).max(rate),
        Vers::Personne => a_la_personne(&core::mem::take(&mut sortie)),
        Vers::Suite | Vers::Sortie => {}
    }
    Ok((if rate != 0 { rate } else { code }, suivant.then_some(sortie)))
}

/// Developpe `$?`, `$NOM` et `${NOM}` dans une commande.
fn expand_vars(seg: &str) -> String { mots::developpe(seg, last_status(), env_get) }

/// Execute un script : chaque ligne non vide (et non commentaire `#`) est lancee.
/// `ordo-variante [defaut|ipi-interactive]` : affiche (et bascule) la variante
/// de reveil. Sans argument, n'affiche que l'etat. Ligne serie lisible par
/// les bancs A/B.
// BOUCHAUD_SERIE_JAMAIS_SANS_JETON_V1 -- banc : `serie-detenteur-suspendu
// <attente_ms> <duree_ms>` lance un fil noyau qui attend `attente_ms`, puis
// prend le jeton serie et le garde `duree_ms` interruptions masquees, au
// milieu d'une ligne (un processeur virtuel retire par l'hote). Rend la main
// tout de suite.
static SUSPENSION_ATTENTE_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static SUSPENSION_DUREE_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
// P13_CONSOLE_SYNC: 0=pending, 1=done, 2=failed; never infer success from a timeout.
static SUSPENSION_RESULTAT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
static VERROU_RESULTAT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

fn serie_detenteur_suspendu(argc: usize, argv: &[&str; 12]) -> i32 {
    use core::sync::atomic::Ordering;
    let lis = |i: usize, defaut: u64| if argc > i { argv[i].parse::<u64>().unwrap_or(defaut) } else { defaut };
    SUSPENSION_ATTENTE_MS.store(lis(1, 2000).min(600_000), Ordering::Relaxed);
    SUSPENSION_DUREE_MS.store(lis(2, 3000).min(30_000), Ordering::Relaxed);
    SUSPENSION_RESULTAT.store(0, Ordering::Release);
    if !crate::kernel::task::spawn_noyau(fil_detenteur_suspendu, "serie-suspendu") {
        crate::println!("serie-detenteur-suspendu : fil noyau refuse");
        return 1;
    }
    0
}

fn fil_detenteur_suspendu() -> ! {
    use core::sync::atomic::Ordering;
    let attente = SUSPENSION_ATTENTE_MS.load(Ordering::Relaxed);
    let duree = SUSPENSION_DUREE_MS.load(Ordering::Relaxed);
    crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(attente));
    let pris = crate::drivers::serial::banc_detenteur_suspendu(duree);
    crate::serial_println!("SERIE_DETENTEUR_SUSPENDU_FAIT pris={} duree_ms={}", pris as u8, duree);
    SUSPENSION_RESULTAT.store(if pris { 1 } else { 2 }, Ordering::Release);
    loop {
        crate::kernel::task::sleep_ticks(1000);
    }
}

/// BOUCHAUD_CONSOLE_VERROU_BORNE_V1 : `serie-verrou-suspendu ATTENTE_MS
/// DUREE_MS [fil]` -- un fil noyau prend le verrou de l'anneau de la console
/// apres ATTENTE_MS et le garde DUREE_MS interruptions masquees.
///
/// BOUCHAUD_CONSOLE_FIL_SECOURS_V1 : avec `fil`, la suspension frappe LE
/// COEUR DU FIL `console` (celui dans la file duquel il attend son tour) --
/// le cas du run 39667691144 (KVM SMP4), rendu deterministe : le fil de banc
/// est epingle a ce coeur, et verifie au moment de suspendre que le fil y
/// est encore.
static VERROU_SUSPENDU_ATTENTE_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static VERROU_SUSPENDU_DUREE_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static VERROU_SUSPENDU_CIBLE_FIL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static VERROU_SUSPENDU_FAIT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// P13_TEMOIN_CONSOLE_PRECONDITION_V1 : l'attente de la precondition, bornee.
/// Sous le flot du banc, le fil revient dans la file en quelques
/// microsecondes ; deux secondes sans lui, c'est qu'il n'y reviendra pas.
const VERROU_PRECONDITION_BORNE_NS: u64 = 2_000_000_000;
/// P13_TEMOIN_CONSOLE_SUIT_LE_FIL_V1 : le coeur revendique par l'un des fils
/// de banc (un par coeur), `usize::MAX` tant que personne ; `usize::MAX - 1` :
/// personne a la borne, le refus est dit une fois.
static VERROU_REVENDIQUE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);
/// Une rafale masquee attend le verrou pour emettre : le travail du fil
/// viendra APRES la prise, pas avant.
static RAFALE_ARMEE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn serie_verrou_suspendu(argc: usize, argv: &[&str; 12]) -> i32 {
    use core::sync::atomic::Ordering;
    let lis = |i: usize, defaut: u64| if argc > i { argv[i].parse::<u64>().unwrap_or(defaut) } else { defaut };
    VERROU_SUSPENDU_ATTENTE_MS.store(lis(1, 2000).min(600_000), Ordering::Relaxed);
    VERROU_SUSPENDU_DUREE_MS.store(lis(2, 1000).min(30_000), Ordering::Relaxed);
    let cible_fil = argc > 3 && argv[3] == "fil";
    VERROU_SUSPENDU_CIBLE_FIL.store(cible_fil, Ordering::Relaxed);
    VERROU_SUSPENDU_FAIT.store(false, Ordering::Relaxed);
    VERROU_REVENDIQUE.store(usize::MAX, Ordering::Relaxed);
    VERROU_RESULTAT.store(0, Ordering::Release);
    // P13_TEMOIN_CONSOLE_SUIT_LE_FIL_V1 : un fil de banc EPINGLE PAR COEUR.
    // Le coeur du fil `console` lu ici, 1,5 s avant la suspension, n'etait
    // pas toujours le sien au moment de suspendre (TCG local : banc epingle
    // au coeur 3, fil attache au coeur 1). Celui des fils de banc dont le
    // coeur porte le fil a ce moment-la le revendique ; les autres s'effacent.
    let lance = if cible_fil {
        crate::drivers::serial::coeur_du_fil_console().is_some()
            && (0..64).fold(false, |un, coeur| {
                crate::kernel::task::spawn_noyau_epingle(fil_verrou_suspendu, "verrou-suspendu", coeur) || un
            })
    } else {
        crate::kernel::task::spawn_noyau(fil_verrou_suspendu, "verrou-suspendu")
    };
    if !lance {
        crate::println!("serie-verrou-suspendu : fil noyau refuse");
        return 1;
    }
    0
}

/// Un fil de banc qui n'a plus rien a faire : il dort, sans tenir de coeur.
fn parque_fil_de_banc() -> ! {
    loop {
        crate::kernel::task::sleep_ticks(1000);
    }
}

fn fil_verrou_suspendu() -> ! {
    use core::sync::atomic::Ordering;
    let attente = VERROU_SUSPENDU_ATTENTE_MS.load(Ordering::Relaxed);
    let duree = VERROU_SUSPENDU_DUREE_MS.load(Ordering::Relaxed);
    crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(attente));
    let mut precondition_us = 0u64;
    if VERROU_SUSPENDU_CIBLE_FIL.load(Ordering::Relaxed) {
        // P13_TEMOIN_CONSOLE_PRECONDITION_V1 : « en file » ne suffisait pas.
        // La file d'un fil ENDORMI, anneau vide, reste renseignee : le verrou
        // etait alors pris sur un anneau vide, que les ecrivains ne pouvaient
        // plus remplir (ils renoncent et different), et le chien de garde --
        // qui ne surveille qu'un anneau non vide -- n'avait rien a voir.
        // Campagne 3/3 40672022728 (9311ad3c) et 40701963055 (70a2a313), bras
        // temoin TCG SMP4 : `soupcons=0`, `verrou_abandons=1287`, aucun repli.
        //
        // P13_TEMOIN_CONSOLE_SUIT_LE_FIL_V1 : deux temps, bornes ensemble.
        //   1. REVENDIQUER le coeur ou le fil est attache (sa file), hors
        //      d'execution -- un seul fil de banc gagne ; les autres
        //      restent disponibles jusqu'a validation. On sonde en dormant : un coeur non revendique
        //      reste libre pour les ecrivains.
        //   2. TENIR ce coeur -- fil noyau, que le quantum ne coupe pas --
        //      jusqu'a ce que le fil y attende, PRET, avec du travail : des
        //      lignes dans l'anneau, ou une rafale masquee armee, qui
        //      n'emettra qu'apres la prise (KVM 40770950829 : la rafale
        //      attendait le verrou, le banc attendait l'anneau -- `anneau=0`,
        //      `attente_us=2000000`, aucune injection).
        // Passe la borne, rien n'est suspendu : un seul HORS_CIBLE, resultat
        // 2, le banc echoue ; il ne conclut jamais sans sa precondition.
        let ici = crate::arch::x86_64::smp::cpu_index();
        let debut = crate::kernel::timer::monotonic_ns();
        let borne = debut.saturating_add(VERROU_PRECONDITION_BORNE_NS);
        // Une revendication n'est provisoire que tant que le fil reste
        // attache a ce coeur. Ne pas parquer les autres candidats avant
        // validation : le placement peut changer entre le CAS et le reveil.
        let mut vu = crate::drivers::serial::fil_console_attend_avec_travail(ici, RAFALE_ARMEE.load(Ordering::Acquire));
        while crate::kernel::timer::monotonic_ns() < borne {
            if VERROU_SUSPENDU_FAIT.load(Ordering::Acquire) {
                parque_fil_de_banc();
            }
            if crate::drivers::serial::fil_console_attache_a(ici)
                && VERROU_REVENDIQUE.compare_exchange(usize::MAX, ici, Ordering::AcqRel, Ordering::Acquire).is_ok()
            {
                vu = crate::drivers::serial::fil_console_attend_avec_travail(ici, RAFALE_ARMEE.load(Ordering::Acquire));
                while !vu.0 && crate::kernel::timer::monotonic_ns() < borne {
                    if !crate::drivers::serial::fil_console_attache_a(ici) {
                        break;
                    }
                    core::hint::spin_loop();
                    vu = crate::drivers::serial::fil_console_attend_avec_travail(ici, RAFALE_ARMEE.load(Ordering::Acquire));
                }
                if vu.0 {
                    break;
                }
                // Le fil a quitte notre file : rendre la revendication
                // pour que le candidat du nouveau coeur puisse la prendre.
                let _ = VERROU_REVENDIQUE.compare_exchange(ici, usize::MAX, Ordering::AcqRel, Ordering::Acquire);
            }
            crate::kernel::task::sleep_ticks(1);
        }
        let revendique = VERROU_REVENDIQUE.load(Ordering::Acquire);
        if revendique != ici && revendique != usize::MAX {
            parque_fil_de_banc();
        }
        precondition_us = crate::kernel::timer::monotonic_ns().saturating_sub(debut) / 1000;
        let a_moi = revendique == ici && vu.0 && !VERROU_SUSPENDU_FAIT.swap(true, Ordering::AcqRel);
        if !a_moi {
            // Le refus est dit UNE fois : par le fil qui tenait le coeur, ou,
            // si aucun n'a pu revendiquer, par le premier a la borne.
            let rapporteur = revendique == ici
                || VERROU_REVENDIQUE.compare_exchange(usize::MAX, usize::MAX - 1, Ordering::AcqRel, Ordering::Acquire).is_ok();
            if rapporteur {
                let (_, etat, on_cpu, file, anneau) = vu;
                crate::serial_println!(
                    "CONSOLE_VERROU_SUSPENDU_HORS_CIBLE coeur={} coeur_du_fil={} etat_fil={} on_cpu={} anneau={} rafale_armee={} attente_us={}",
                    ici, file, etat, on_cpu, anneau, RAFALE_ARMEE.load(Ordering::Acquire) as u8, precondition_us
                );
                VERROU_RESULTAT.store(2, Ordering::Release);
            }
            parque_fil_de_banc();
        }
    }
    let ici = crate::arch::x86_64::smp::cpu_index();
    let pris = crate::drivers::serial::banc_verrou_console_suspendu(duree);
    crate::serial_println!(
        "CONSOLE_VERROU_SUSPENDU_FAIT pris={} duree_ms={} coeur={} coeur_du_fil_apres={} precondition_us={} aides_pendant={}",
        pris as u8, duree, ici,
        crate::drivers::serial::coeur_du_fil_console().map_or(-1, |c| c as i64),
        precondition_us,
        crate::drivers::serial::banc_aides_pendant()
    );
    VERROU_RESULTAT.store(if pris { 1 } else { 2 }, Ordering::Release);
    loop {
        crate::kernel::task::sleep_ticks(1000);
    }
}

/// P13_CONSOLE_DIFFEREE_CONTRE_PRESSION_V1 -- banc : `serie-rafale-masquee N`.
///
/// La commande attend (sans dormir) que le banc `serie-verrou-suspendu` tienne
/// le verrou de l'anneau, puis emet N lignes numerotees INTERRUPTIONS MASQUEES : la
/// classe de producteur qui ne peut ni ceder ni attendre (exceptions, lignes
/// du noyau sous verrou -- `PROCESS_FAULT`, `CHILD_AFTER_FORK`...). Campagne
/// 1/3 du 27/10 (run 40527372224, TCG SMP4) : 1 284 lignes de cette classe
/// rangees dans l'anneau de 4 Kio de leur coeur pendant la suspension, 8
/// perdues. Ici, le chevauchement n'est plus laisse au hasard.
static RAFALE_N: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static RAFALE_RESULTAT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

fn serie_rafale_masquee(argc: usize, argv: &[&str; 12]) -> i32 {
    use core::sync::atomic::Ordering;
    let n = if argc > 1 { argv[1].parse::<u64>().unwrap_or(400) } else { 400 }.clamp(1, 10_000);
    RAFALE_N.store(n, Ordering::Relaxed);
    RAFALE_RESULTAT.store(0, Ordering::Release);
    // P13_TEMOIN_CONSOLE_SUIT_LE_FIL_V1 : le banc du verrou sait que le travail
    // du fil viendra de cette rafale, apres la prise.
    RAFALE_ARMEE.store(true, Ordering::Release);
    // L'autorun attend ici, sans dormir, que le banc tienne le verrou : aucun
    // fil a reveiller, la rafale ne depend que de la suspension elle-meme.
    let limite = crate::kernel::timer::monotonic_ns().saturating_add(30_000_000_000);
    while !crate::drivers::serial::banc_verrou_tenu() {
        if crate::kernel::timer::monotonic_ns() >= limite {
            crate::serial_println!("SERIE_RAFALE_MASQUEE_FAIT n=0 pendant_suspension=0 raison=verrou-jamais-tenu");
            RAFALE_RESULTAT.store(2, Ordering::Release);
            RAFALE_ARMEE.store(false, Ordering::Release);
            return 1;
        }
        core::hint::spin_loop();
    }
    let mut pendant = 0u64;
    for i in 1..=n {
        let tenu = crate::drivers::serial::banc_verrou_tenu();
        x86_64::instructions::interrupts::without_interrupts(|| {
            crate::serial_println!("SERIE_RAFALE_MASQUEE {}/{} {}", i, n, "#".repeat(80));
        });
        if tenu {
            pendant += 1;
        }
    }
    crate::serial_println!("SERIE_RAFALE_MASQUEE_FAIT n={} pendant_suspension={}", n, pendant);
    RAFALE_RESULTAT.store(if pendant > 0 { 1 } else { 2 }, Ordering::Release);
    RAFALE_ARMEE.store(false, Ordering::Release);
    0
}

/// P13_REVEIL_COEUR_MUET_V1 -- banc : `serie-dormeur-masque DUREE_MS`.
///
/// Un fil noyau MIGRABLE (`dormeur`) dort un tick a la fois et compte ses
/// tours. Un second fil, EPINGLE sur le coeur ou le dormeur est en file,
/// masque les interruptions DUREE_MS ms -- un vCPU retire par l'hote, une
/// longue section masquee. Le dormeur se reveille toutes les millisecondes ;
/// sa publication vise son coeur historique, dont l'occupant ne cede pas.
///
/// Avant P13_REVEIL_COEUR_MUET_V1 : publie sur ce coeur, jamais vole (fil
/// noyau), le dormeur ne fait AUCUN tour pendant le masquage. Apres : il
/// est place sur un coeur au repos, ou vole par lui, et continue.
static DORMEUR_TACHE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);
static DORMEUR_TOURS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static DORMEUR_DERNIER_NS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static DORMEUR_ECART_MAX_NS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static DORMEUR_MASQUE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static DORMEUR_DUREE_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static DORMEUR_RESULTAT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
/// Coeur impose a la cible du masquage (`serie-dormeur-masque MS COEUR`),
/// `usize::MAX` sinon : le temoin negatif de P13_REVEIL_CIBLE_ADMISSIBLE_V1.
static DORMEUR_COEUR_FORCE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);
/// Coherence de l'election du dormeur : deux executions simultanees de son
/// corps (double election), ou un tour ou `on_cpu` ne designe pas le coeur
/// qui l'execute.
static DORMEUR_EN_COURS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static DORMEUR_DOUBLES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static DORMEUR_INCOHERENCES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// Le temoin EPINGLE (non migrable) sur le coeur masque : il ne doit jamais
/// tourner ailleurs, ni pendant le masquage.
static EPINGLE_COEUR: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);
static EPINGLE_HORS_COEUR: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static EPINGLE_TOURS_MASQUE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static EPINGLE_TOURS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// P13_REVEIL_EPINGLE_OBSERVE_V1 : l'indice du temoin epingle, publie a son
/// premier tour d'execution (`usize::MAX` : jamais elu).
static EPINGLE_TACHE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);

fn serie_dormeur_masque(argc: usize, argv: &[&str; 12]) -> i32 {
    use core::sync::atomic::Ordering;
    let duree = if argc > 1 { argv[1].parse::<u64>().unwrap_or(3000) } else { 3000 }.clamp(10, 30_000);
    DORMEUR_DUREE_MS.store(duree, Ordering::Relaxed);
    let force = if argc > 2 { argv[2].parse::<usize>().unwrap_or(usize::MAX) } else { usize::MAX };
    DORMEUR_COEUR_FORCE.store(force, Ordering::Relaxed);
    DORMEUR_RESULTAT.store(0, Ordering::Release);
    DORMEUR_TACHE.store(usize::MAX, Ordering::Release);
    // P13_REVEIL_CIBLE_ADMISSIBLE_V2 : le dormeur, MIGRABLE, nait sur le plus
    // haut coeur admissible (ou sur le coeur impose). Le placement ordinaire
    // le posait en SMP2 sur le coeur un ; l'image temoin, regle historique,
    // ne l'en sortait jamais (KVM cible 40816132661 : trois refus
    // `cible-inadmissible` apres 5 s, NON_QUALIFIANT au lieu de l'ECHEC du
    // temoin).
    let en_ligne = crate::arch::x86_64::smp::schedulable_cpus().min(64);
    let initial = if force < en_ligne { force } else {
        (0..en_ligne).rev().find(|&c| cible_masquage_admissible(c, en_ligne)).unwrap_or(0)
    };
    if !crate::kernel::task::spawn_noyau_migrable_sur(fil_dormeur, "dormeur", initial)
        || !crate::kernel::task::spawn_noyau(fil_dormeur_pilote, "dormeur-pilote")
    {
        crate::println!("serie-dormeur-masque : fil noyau refuse");
        return 1;
    }
    0
}

/// P13_MINUTEUR_PERIME_V1 (C23) -- banc : `serie-minuteur-perdu DUREE_MS`.
///
/// Un fil EPINGLE au coeur zero (le coeur du releve fige de 40812095472) met
/// son minuteur local dans l'etat observe (`banc_perd_tir` : MSR a 0, echeance
/// logicielle passee), verifie 20 ms plus tard, sans s'endormir, que l'etat a
/// tenu, puis dort un tick a la fois DUREE_MS ms -- chaque entree d'idle arme
/// le reveil precis. Publie les tirs, les quantums recus, les minuteurs
/// releves et l'etat final du minuteur.
#[cfg(feature = "banc-minuteur-perdu")]
static MINUTEUR_RESULTAT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
#[cfg(feature = "banc-minuteur-perdu")]
static MINUTEUR_DUREE_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

#[cfg(feature = "banc-minuteur-perdu")]
fn serie_minuteur_perdu(argc: usize, argv: &[&str; 12]) -> i32 {
    use core::sync::atomic::Ordering;
    let duree = if argc > 1 { argv[1].parse::<u64>().unwrap_or(3000) } else { 3000 }.clamp(100, 30_000);
    MINUTEUR_DUREE_MS.store(duree, Ordering::Relaxed);
    MINUTEUR_RESULTAT.store(0, Ordering::Release);
    if !crate::kernel::task::spawn_noyau_epingle(fil_minuteur_perdu, "minuteur-perdu", 0) {
        crate::println!("serie-minuteur-perdu : fil noyau refuse");
        return 1;
    }
    0
}

#[cfg(feature = "banc-minuteur-perdu")]
fn fil_minuteur_perdu() -> ! {
    use core::sync::atomic::Ordering;
    let duree = MINUTEUR_DUREE_MS.load(Ordering::Relaxed);
    let releve = || {
        let d = crate::arch::x86_64::smp::diagnostic_reveil_precis();
        (d[0], d[5], crate::kernel::task::quantums_recus(0), crate::arch::x86_64::smp::minuteurs_perimes())
    };
    crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(300));
    let avant = releve();
    let Some(cible) = crate::arch::x86_64::smp::banc_perd_tir() else {
        crate::serial_println!("SERIE_MINUTEUR_PERDU_ECHEC raison=pas-de-tsc-deadline");
        MINUTEUR_RESULTAT.store(2, Ordering::Release);
        loop { crate::kernel::task::sleep_ticks(1000); }
    };
    // 20 ms interruptions ouvertes SANS dormir : aucune entree d'idle.
    let fin = crate::kernel::timer::monotonic_ns().saturating_add(20_000_000);
    while crate::kernel::timer::monotonic_ns() < fin {
        core::hint::spin_loop();
    }
    let t = crate::arch::x86_64::smp::diagnostic_timer_local();
    let tenue = t.0 == 0 && t.2 == 0 && t.3 == cible;
    let apres_injection = releve();
    let fin = crate::kernel::timer::monotonic_ns().saturating_add(duree.saturating_mul(1_000_000));
    while crate::kernel::timer::monotonic_ns() < fin {
        crate::kernel::task::sleep_ticks(1);
    }
    let apres = releve();
    let t2 = crate::arch::x86_64::smp::diagnostic_timer_local();
    let maintenant = crate::arch::x86_64::cpu::rdtsc();
    let vivant = t2.2 != 0 || t2.3 > maintenant;
    crate::serial_println!(
        "SERIE_MINUTEUR_PERDU coeur={} duree_ms={} injection_tenue={} tirs={} quantums={} releves={} \
         refus_quantum_avant={} quantums_pendant_injection={} vivant_a_la_fin={} deadline_tsc={} arme_tsc={} quantum_tsc={}",
        t.0, duree, tenue as u8,
        apres.0.saturating_sub(apres_injection.0), apres.2.saturating_sub(apres_injection.2),
        apres.3.saturating_sub(avant.3), apres.1.saturating_sub(apres_injection.1),
        apres_injection.2.saturating_sub(avant.2), vivant as u8, t2.2, t2.3, t2.4
    );
    MINUTEUR_RESULTAT.store(1, Ordering::Release);
    loop {
        crate::kernel::task::sleep_ticks(1000);
    }
}

fn fil_dormeur() -> ! {
    use core::sync::atomic::Ordering;
    let moi = crate::kernel::task::indice_tache_courante();
    DORMEUR_TACHE.store(moi, Ordering::Release);
    loop {
        crate::kernel::task::sleep_ticks(1);
        if DORMEUR_EN_COURS.swap(true, Ordering::AcqRel) {
            DORMEUR_DOUBLES.fetch_add(1, Ordering::AcqRel);
        }
        let (_, sur, _) = crate::kernel::task::etat_tache_brut(moi);
        if sur < 0 || sur as usize != crate::arch::x86_64::smp::cpu_index() {
            DORMEUR_INCOHERENCES.fetch_add(1, Ordering::AcqRel);
        }
        let maintenant = crate::kernel::timer::monotonic_ns();
        let avant = DORMEUR_DERNIER_NS.swap(maintenant, Ordering::AcqRel);
        if DORMEUR_MASQUE.load(Ordering::Acquire) {
            DORMEUR_TOURS.fetch_add(1, Ordering::AcqRel);
        }
        if avant != 0 {
            DORMEUR_ECART_MAX_NS.fetch_max(maintenant.saturating_sub(avant), Ordering::AcqRel);
        }
        DORMEUR_EN_COURS.store(false, Ordering::Release);
    }
}

/// Temoin epingle (`spawn_noyau_epingle`, non migrable) sur le coeur masque.
fn fil_dormeur_epingle() -> ! {
    use core::sync::atomic::Ordering;
    EPINGLE_TACHE.store(crate::kernel::task::indice_tache_courante(), Ordering::Release);
    loop {
        crate::kernel::task::sleep_ticks(1);
        EPINGLE_TOURS.fetch_add(1, Ordering::AcqRel);
        if crate::arch::x86_64::smp::cpu_index() != EPINGLE_COEUR.load(Ordering::Acquire) {
            EPINGLE_HORS_COEUR.fetch_add(1, Ordering::AcqRel);
        }
        if DORMEUR_MASQUE.load(Ordering::Acquire) {
            EPINGLE_TOURS_MASQUE.fetch_add(1, Ordering::AcqRel);
        }
    }
}

/// P13_REVEIL_CIBLE_ADMISSIBLE_V1 : masquer `coeur` ne peut reproduire le
/// defaut que s'il reste, hors de lui, un coeur qui ELIT -- un AP (le BSP, 0,
/// est tenu hors ordonnanceur par le shell de l'autorun, et
/// `coeur_electeur_au_repos` ne le compte pas). En SMP2, le coeur un n'en a
/// aucun : masque, il donnait `autres_coeurs_au_repos=0` (NON_QUALIFIANT)
/// -- trois fois de suite au KVM cible 40812092788 (2d850401).
fn cible_masquage_admissible(coeur: usize, en_ligne: usize) -> bool {
    coeur < en_ligne && (1..en_ligne).any(|c| c != coeur)
}

/// Lance le masqueur EPINGLE sur le coeur du dormeur, une fois celui-ci
/// installe (500 ms) ET sur un coeur ou la reproduction est atteignable
/// (`cible_masquage_admissible`) : sinon le pilote attend que le dormeur,
/// migrable, en change -- 5 s au plus, puis refus (NON_QUALIFIANT, jamais
/// vert). Un coeur impose (`DORMEUR_COEUR_FORCE`) n'est jamais remplace : le
/// temoin negatif.
fn fil_dormeur_pilote() -> ! {
    use core::sync::atomic::Ordering;
    crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(500));
    let index = DORMEUR_TACHE.load(Ordering::Acquire);
    let en_ligne = crate::arch::x86_64::smp::schedulable_cpus().min(64);
    let force = DORMEUR_COEUR_FORCE.load(Ordering::Relaxed);
    let debut = crate::kernel::timer::monotonic_ns();
    let limite = debut.saturating_add(5_000_000_000);
    let mut ecartees = 0u64;
    let (mut etat, _, mut coeur) = crate::kernel::task::etat_tache_brut(index);
    let mut cible = if force != usize::MAX { force } else { coeur as usize };
    while index != usize::MAX && etat != 9 && !cible_masquage_admissible(cible, en_ligne) {
        ecartees += 1;
        if force != usize::MAX || crate::kernel::timer::monotonic_ns() >= limite {
            break;
        }
        crate::kernel::task::sleep_ticks(1);
        (etat, _, coeur) = crate::kernel::task::etat_tache_brut(index);
        cible = coeur as usize;
    }
    let attente_ms = crate::kernel::timer::monotonic_ns().saturating_sub(debut) / 1_000_000;
    if index != usize::MAX && etat != 9 && !cible_masquage_admissible(cible, en_ligne) {
        crate::serial_println!(
            "SERIE_DORMEUR_MASQUE_ECHEC raison=cible-inadmissible coeur={} coeurs={} ecartees={} attente_ms={} force={}",
            cible, en_ligne, ecartees, attente_ms, (force != usize::MAX) as u8
        );
        DORMEUR_RESULTAT.store(2, Ordering::Release);
        loop {
            crate::kernel::task::sleep_ticks(1000);
        }
    }
    crate::serial_println!(
        "SERIE_DORMEUR_CIBLE coeur={} coeurs={} ecartees={} attente_ms={} force={}",
        cible, en_ligne, ecartees, attente_ms, (force != usize::MAX) as u8
    );
    EPINGLE_COEUR.store(cible, Ordering::Release);
    if index == usize::MAX || etat == 9
        || !crate::kernel::task::spawn_noyau_epingle(fil_dormeur_masqueur, "dormeur-masqueur", cible)
        || !crate::kernel::task::spawn_noyau_epingle(fil_dormeur_epingle, "dormeur-epingle", cible)
    {
        crate::serial_println!("SERIE_DORMEUR_MASQUE_ECHEC raison=masqueur-refuse");
        DORMEUR_RESULTAT.store(2, Ordering::Release);
    }
    loop {
        crate::kernel::task::sleep_ticks(1000);
    }
}

fn fil_dormeur_masqueur() -> ! {
    use core::sync::atomic::Ordering;
    let ici = crate::arch::x86_64::smp::cpu_index();
    let duree = DORMEUR_DUREE_MS.load(Ordering::Relaxed);
    // Le masquage ne prouve quelque chose que si le dormeur est en file ICI.
    let mut essais = 0u32;
    loop {
        let (_, _, coeur) = crate::kernel::task::etat_tache_brut(DORMEUR_TACHE.load(Ordering::Acquire));
        if coeur as usize == ici {
            break;
        }
        essais += 1;
        if essais > 400 {
            crate::serial_println!("SERIE_DORMEUR_MASQUE_ECHEC raison=dormeur-hors-cible coeur={} dormeur={}", ici, coeur);
            DORMEUR_RESULTAT.store(2, Ordering::Release);
            loop { crate::kernel::task::sleep_ticks(1000); }
        }
        crate::kernel::task::sleep_ticks(1);
    }
    let tours_avant = DORMEUR_TOURS.load(Ordering::Acquire);
    DORMEUR_ECART_MAX_NS.store(0, Ordering::Release);
    // Condition de reproduction : un AUTRE coeur, dans l'ordonnanceur, vu au
    // repos PENDANT le masquage -- un coeur qui aurait pu prendre le dormeur.
    // Sans lui, le banc ne demontre rien (NON_QUALIFIANT).
    let en_ligne = crate::arch::x86_64::smp::schedulable_cpus().min(64);
    let mut vus_au_repos = 0u64;
    let epingle_avant = EPINGLE_TOURS.load(Ordering::Acquire);
    let dormeur = DORMEUR_TACHE.load(Ordering::Acquire);
    // P13_REVEIL_SILENCE_OBSERVE_V1 : un ECHEC du banc (KVM SMP2, 1413 ms,
    // run 42999617722) ne disait que l'ecart maximal -- ni quand, ni ou etait
    // le dormeur. Le masqueur, seul a tourner sur ce coeur, photographie le
    // dormeur et chaque coeur au premier silence de plus de 100 ms puis tous
    // les 250 ms tant qu'il dure ; le pire episode est publie APRES le
    // masquage. Lectures seules, sans allocation : le verdict n'en depend pas.
    let mut observe = ObservationSilence::default();
    let debut_masque = crate::kernel::timer::monotonic_ns();
    let mut ack_cr3 = 0;
    x86_64::instructions::interrupts::without_interrupts(|| {
        DORMEUR_MASQUE.store(true, Ordering::Release);
        let fin = crate::kernel::timer::monotonic_ns().saturating_add(duree.saturating_mul(1_000_000));
        while crate::kernel::timer::monotonic_ns() < fin {
            ack_cr3 += crate::arch::x86_64::smp::sert_shootdowns_en_attente();
            for c in 0..en_ligne {
                if c != ici && crate::kernel::task::coeur_electeur_au_repos(c) {
                    vus_au_repos |= 1u64 << c;
                }
            }
            observe.examine(dormeur, debut_masque, en_ligne);
            core::hint::spin_loop();
        }
        DORMEUR_MASQUE.store(false, Ordering::Release);
    });
    crate::serial_println!("SERIE_DORMEUR_ACK_CR3 coeur={} acquittements={}", ici, ack_cr3);
    let tours = DORMEUR_TOURS.load(Ordering::Acquire).saturating_sub(tours_avant);
    // L'ecart compte aussi le silence EN COURS a la fin du masquage : un
    // dormeur bloque tout du long n'a jamais mesure son propre ecart.
    let silence = crate::kernel::timer::monotonic_ns()
        .saturating_sub(DORMEUR_DERNIER_NS.load(Ordering::Acquire));
    let ecart_ms = DORMEUR_ECART_MAX_NS.load(Ordering::Acquire).max(silence) / 1_000_000;
    let (_, _, coeur_apres) = crate::kernel::task::etat_tache_brut(DORMEUR_TACHE.load(Ordering::Acquire));
    // Laisser le temoin epingle reprendre apres le masquage.
    crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(50));
    // P13_REVEIL_EPINGLE_OBSERVE_V1 : KVM SMP4 (#449, job p13/probes), le
    // temoin epingle sur le BSP n'a fait AUCUN tour dans ces 50 ms
    // (`epingle_tours_apres=0`) ; non reproduit en TCG (6/6). Le verdict ne
    // disait pas s'il avait jamais tourne, ni ou il attendait. Photographie
    // en lecture seule, prise ici, avant la publication : le verdict n'en
    // depend pas.
    let epingle = EPINGLE_TACHE.load(Ordering::Acquire);
    let vu = crate::kernel::task::instantane_reveil(epingle);
    let (occupant, inactif, electeur, file_len) = crate::kernel::task::instantane_coeur(ici);
    let maintenant = crate::kernel::timer::monotonic_ns();
    let depuis_ms = |t: u64| if t == 0 { -1 } else { (maintenant.saturating_sub(t) / 1_000_000) as i64 };
    crate::serial_println!(
        "SERIE_DORMEUR_MASQUE coeur={} masque_ms={} tours_pendant={} ecart_max_ms={} coeur_du_dormeur_apres={} \
         cible_atteinte=1 coeurs={} autres_coeurs_au_repos={} doubles={} incoherences={} \
         epingle_tours_masque={} epingle_hors_coeur={} epingle_tours_apres={}",
        ici, duree, tours, ecart_ms, coeur_apres,
        en_ligne, vus_au_repos.count_ones(),
        DORMEUR_DOUBLES.load(Ordering::Acquire), DORMEUR_INCOHERENCES.load(Ordering::Acquire),
        EPINGLE_TOURS_MASQUE.load(Ordering::Acquire), EPINGLE_HORS_COEUR.load(Ordering::Acquire),
        EPINGLE_TOURS.load(Ordering::Acquire).saturating_sub(epingle_avant)
    );
    crate::serial_println!(
        "SERIE_DORMEUR_EPINGLE demarre={} tours_avant={} etat={} on_cpu={} file={} en_file={} commute={} attente={} \
         echeance_depassee_ms={} pret_depuis_ms={} coeur={} occupant={} repos={} electeur={} longueur_file={}",
        (epingle != usize::MAX) as u8, epingle_avant, vu.etat, vu.on_cpu, vu.file, vu.en_file, vu.commute, vu.attente,
        depuis_ms(vu.echeance_ns), depuis_ms(vu.pret_depuis_ns),
        ici, crate::kernel::task::decrit_tache(occupant).replace(' ', "_"), inactif as u8, electeur as u8, file_len
    );
    observe.publie();
    DORMEUR_RESULTAT.store(1, Ordering::Release);
    loop {
        crate::kernel::task::sleep_ticks(1000);
    }
}

/// P13_REVEIL_SILENCE_OBSERVE_V1 -- une photographie du dormeur muet.
#[derive(Clone, Copy, Default)]
struct PhotoSilence {
    abs_ns: u64,
    t_ns: u64,
    silence_ns: u64,
    dormeur: crate::kernel::task::InstantaneReveil,
    coeurs: [(usize, bool, bool, usize); 8],
    n_coeurs: usize,
}

/// Le pire episode de silence du dormeur pendant le masquage : sa premiere
/// photographie (franchissement de 100 ms) et sa derniere.
#[derive(Default)]
struct ObservationSilence {
    episode: u64,
    prochain_ns: u64,
    debut: Option<PhotoSilence>,
    pire: (Option<PhotoSilence>, Option<PhotoSilence>),
    pire_silence_ns: u64,
}

const SILENCE_SEUIL_OBSERVE_NS: u64 = 100_000_000;
const SILENCE_PAS_OBSERVE_NS: u64 = 250_000_000;

impl ObservationSilence {
    fn examine(&mut self, dormeur: usize, debut_masque: u64, en_ligne: usize) {
        use core::sync::atomic::Ordering;
        let dernier = DORMEUR_DERNIER_NS.load(Ordering::Acquire);
        let maintenant = crate::kernel::timer::monotonic_ns();
        let silence = maintenant.saturating_sub(dernier.max(debut_masque));
        if dernier == 0 || silence < SILENCE_SEUIL_OBSERVE_NS {
            return;
        }
        if self.episode != dernier {
            self.episode = dernier;
            self.prochain_ns = SILENCE_SEUIL_OBSERVE_NS;
            self.debut = None;
        }
        if silence < self.prochain_ns {
            return;
        }
        self.prochain_ns = silence.saturating_add(SILENCE_PAS_OBSERVE_NS);
        let mut photo = PhotoSilence {
            abs_ns: maintenant,
            t_ns: maintenant.saturating_sub(debut_masque),
            silence_ns: silence,
            dormeur: crate::kernel::task::instantane_reveil(dormeur),
            n_coeurs: en_ligne.min(8),
            ..Default::default()
        };
        for c in 0..photo.n_coeurs {
            photo.coeurs[c] = crate::kernel::task::instantane_coeur(c);
        }
        if self.debut.is_none() {
            self.debut = Some(photo);
        }
        if silence >= self.pire_silence_ns {
            self.pire_silence_ns = silence;
            self.pire = (self.debut, Some(photo));
        }
    }

    fn publie(&self) {
        let (Some(debut), Some(fin)) = self.pire else {
            crate::serial_println!("SERIE_DORMEUR_SILENCE aucun seuil_ms={}", SILENCE_SEUIL_OBSERVE_NS / 1_000_000);
            return;
        };
        for (phase, photo) in [("debut", debut), ("fin", fin)] {
            let d = photo.dormeur;
            let mut coeurs = String::new();
            for c in 0..photo.n_coeurs {
                let (occupant, repos, electeur, longueur) = photo.coeurs[c];
                coeurs.push_str(&alloc::format!(
                    "{}{}:{}/repos={}/electeur={}/file={}",
                    if c == 0 { "" } else { "," },
                    c, crate::kernel::task::decrit_tache(occupant).replace(' ', "_"),
                    repos as u8, electeur as u8, longueur,
                ));
            }
            crate::serial_println!(
                "SERIE_DORMEUR_SILENCE phase={} t_ms={} silence_ms={} etat={} on_cpu={} file={} en_file={} commute={} \
                 attente={} file_au_pret={} echeance_dans_ms={} pret_depuis_ms={} coeurs=[{}]",
                phase, photo.t_ns / 1_000_000, photo.silence_ns / 1_000_000,
                d.etat, d.on_cpu, d.file, d.en_file, d.commute, d.attente, d.file_au_pret,
                if d.echeance_ns == 0 { i64::MIN } else { (d.echeance_ns as i64).wrapping_sub(photo.abs_ns as i64) / 1_000_000 },
                if d.pret_depuis_ns == 0 { -1 } else { (photo.abs_ns.saturating_sub(d.pret_depuis_ns) / 1_000_000) as i64 },
                coeurs,
            );
        }
    }
}

/// P13_CONSOLE_SYNC: guest-side join barrier for the asynchronous kernel injection.
/// A missing, refused or stuck injection can never qualify the test as green.
fn serie_banc_attend(argc: usize, argv: &[&str; 12]) -> i32 {
    use core::sync::atomic::Ordering;
    let kind = if argc > 1 { argv[1] } else { "?" };
    let result = match kind {
        "detenteur" => &SUSPENSION_RESULTAT,
        "verrou" => &VERROU_RESULTAT,
        "rafale" => &RAFALE_RESULTAT,
        "dormeur" => &DORMEUR_RESULTAT,
        #[cfg(feature = "banc-minuteur-perdu")]
        "minuteur" => &MINUTEUR_RESULTAT,
        _ => { crate::serial_println!("SERIE_BANC_ATTEND_ECHEC raison=type-inconnu"); return 1; }
    };
    let limite = crate::kernel::timer::monotonic_ns().saturating_add(30_000_000_000);
    loop {
        match result.load(Ordering::Acquire) {
            1 => { crate::serial_println!("SERIE_BANC_ATTEND_OK type={}", kind); return 0; }
            2 => { crate::serial_println!("SERIE_BANC_ATTEND_ECHEC type={} raison=injection-refusee", kind); return 1; }
            _ => {}
        }
        if crate::kernel::timer::monotonic_ns() >= limite {
            crate::serial_println!("SERIE_BANC_ATTEND_ECHEC type={} raison=timeout", kind);
            return 1;
        }
        crate::kernel::task::sleep_ticks(crate::kernel::timer::ms_to_ticks(10));
    }
}

/// BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : `console-async on|off|etat`, pour l'A/B.
fn console_async(argc: usize, argv: &[&str; 12]) -> i32 {
    if argc >= 2 {
        match argv[1] {
            "on" => crate::drivers::serial::choisit_console_asynchrone(true),
            "off" => crate::drivers::serial::choisit_console_asynchrone(false),
            "etat" => {}
            // BOUCHAUD_CONSOLE_FIL_SECOURS_V1 : relogement du fil pret sur un
            // coeur muet (A/B), et banc de la vraie panne -- `gele-fil APRES_MS
            // DUREE_MS` : le fil cesse de progresser, le chien de garde doit
            // replier.
            "secours" => {
                let oui = !(argc >= 3 && argv[2] == "off");
                crate::drivers::serial::choisit_secours_fil(oui);
                crate::serial_println!("CONSOLE_SECOURS {}", if oui { "on" } else { "off" });
            }
            "gele-fil" => {
                let lis = |i: usize, defaut: u64| if argc > i { argv[i].parse::<u64>().unwrap_or(defaut) } else { defaut };
                let (apres, duree) = (lis(2, 1500).min(600_000), lis(3, 6000).min(60_000));
                crate::drivers::serial::banc_gele_fil_console(apres, duree);
                crate::serial_println!("CONSOLE_GEL_FIL apres_ms={} duree_ms={}", apres, duree);
            }
            // Banc (tools/ci/run_console_panique.sh) : N lignes numerotees
            // d'un trait, pour qu'une panique les trouve dans l'anneau.
            "rafale" => {
                let n = if argc >= 3 { argv[2].parse::<u32>().unwrap_or(200) } else { 200 }.min(100_000);
                for i in 1..=n {
                    crate::serial_println!("CONSOLE_RAFALE {}/{} {}", i, n, "=".repeat(48));
                }
                return 0;
            }
            autre => {
                crate::println!("console-async : {} inconnu (on | off | etat | rafale N | secours on|off | gele-fil APRES DUREE)", autre);
                return 1;
            }
        }
    }
    crate::drivers::serial::journalise_bilan_console();
    0
}

fn gpu_irq(argc: usize, argv: &[&str; 12]) -> i32 {
    if argc >= 2 {
        match argv[1] {
            "on" => { crate::drivers::virtio_gpu::veut_irq(true); }
            "off" => { crate::drivers::virtio_gpu::veut_irq(false); }
            autre => {
                crate::println!("gpu-irq : {} inconnu (on | off)", autre);
                return 1;
            }
        }
    }
    let c = crate::drivers::virtio_gpu::compteurs_irq();
    crate::serial_println!(
        "GPU_IRQ armee={} voulue={} irq={} irq_sans_progres={} attentes_dormantes={} acheves_en_rotation={} \
         sommeils={} reveils_sans_progres={} vus_par_relecture={} echues={} cessions={} non_cedables={}",
        c.armee as u8, c.voulue as u8, c.irq, c.irq_sans_progres, c.attentes_dormantes, c.acheves_en_rotation,
        c.sommeils, c.reveils_sans_progres, c.vus_par_relecture, c.echues, c.cessions, c.non_cedables
    );
    0
}

/// BOUCHAUD_GPU_COMPOSITION_V2 : `gpu-composition on|off` (A/B du
/// compositeur GPU des fenetres ; sans effet sans VIRGL).
fn gpu_composition(argc: usize, argv: &[&str; 12]) -> i32 {
    {
        if argc >= 2 {
            match argv[1] {
                "on" => { crate::drivers::virtio_gpu::veut_composition_gpu(true); }
                "off" => { crate::drivers::virtio_gpu::veut_composition_gpu(false); }
                autre => {
                    crate::println!("gpu-composition : {} inconnu (on | off)", autre);
                    return 1;
                }
            }
        }
        let (trames, blits, _, _, textures, _, dispo) = crate::drivers::virtio_gpu::compteurs_composition_gpu();
        crate::serial_println!("GPU_COMPOSITION disponible={} trames={} blits={} textures={}", dispo as u8, trames, blits, textures);
        0
    }
}

/// `gpu-curseur [on|off]` : curseur materiel virtio-gpu (on par defaut) ou logiciel.
fn gpu_curseur(argc: usize, argv: &[&str; 12]) -> i32 {
    if argc >= 2 {
        match argv[1] {
            "on" => { crate::drivers::virtio_gpu::veut_curseur_materiel(true); }
            "off" => { crate::drivers::virtio_gpu::veut_curseur_materiel(false); }
            autre => {
                crate::println!("gpu-curseur : {} inconnu (on | off)", autre);
                return 1;
            }
        }
    }
    crate::serial_println!(
        "GPU_CURSEUR deplacements={} actif={}",
        crate::drivers::virtio_gpu::curseur_deplacements(),
        crate::drivers::virtio_gpu::curseur_materiel_actif() as u8
    );
    0
}

fn gpu_trame(argc: usize, argv: &[&str; 12]) -> i32 {
    if argc >= 2 {
        match argv[1] {
            "on" => { crate::drivers::gfx::veut_trame(true); }
            "off" => { crate::drivers::gfx::veut_trame(false); }
            autre => {
                crate::println!("gpu-trame : {} inconnu (on | off)", autre);
                return 1;
            }
        }
    }
    let (voulue, trames, regions) = crate::drivers::gfx::compteurs_trame();
    let (soumises, commandes) = crate::drivers::virtio_gpu::compteurs_trame();
    crate::serial_println!(
        "GPU_TRAME voulue={} trames={} regions={} soumises={} commandes={}",
        if voulue { "on" } else { "off" }, trames, regions, soumises, commandes
    );
    0
}

fn gpu_tampon(argc: usize, argv: &[&str; 12]) -> i32 {
    if argc >= 2 {
        match argv[1] {
            "direct" => { crate::drivers::gfx::veut_tampon_direct(true); }
            "copie" => { crate::drivers::gfx::veut_tampon_direct(false); }
            autre => {
                crate::println!("gpu-tampon : {} inconnu (direct | copie)", autre);
                return 1;
            }
        }
    }
    let (voulu, actif, copies, directs, acces) = crate::drivers::gfx::compteurs_tampon();
    crate::serial_println!(
        "GPU_TAMPON voulu={} actif={} octets_copies={} octets_directs={} acces_en_transfert={} etat={}",
        if voulu { "direct" } else { "copie" }, actif as u8, copies, directs, acces,
        crate::drivers::virtio_gpu::etat_tampon_nom()
    );
    0
}

/// `gui-surface [simple|double] | gui-surface mesure on|off` : le contrat de
/// surface offert aux PROCHAINS clients (BOUCHAUD_GUI_SURFACE_DEUX_TAMPONS_V1)
/// et l'instrument du banc de dechirure.
fn gui_surface(argc: usize, argv: &[&str; 12]) -> i32 {
    if argc >= 2 {
        match argv[1] {
            "simple" => { crate::gui::client::offre_surface_double(false); }
            "double" => { crate::gui::client::offre_surface_double(true); }
            "mesure" if argc >= 3 && (argv[2] == "on" || argv[2] == "off") => {
                crate::gui::client::mesure_dechirure(argv[2] == "on");
            }
            autre => {
                crate::println!("gui-surface : {} inconnu (simple | double | mesure on|off)", autre);
                return 1;
            }
        }
    }
    let (double, mesure) = crate::gui::client::politique_surface();
    crate::serial_println!(
        "GUI_SURFACE offre={} mesure={}",
        if double { "double" } else { "simple" }, mesure as u8
    );
    0
}

fn reveil_precis(argc: usize, argv: &[&str; 12]) -> i32 {
    if argc >= 2 {
        match argv[1] {
            "on" => { crate::arch::x86_64::smp::veut_reveil_precis(true); }
            "off" => { crate::arch::x86_64::smp::veut_reveil_precis(false); }
            // Le mode periodique (TCG) : une experience a part.
            "periodique" if argc >= 3 && (argv[2] == "on" || argv[2] == "off") => {
                crate::arch::x86_64::smp::veut_reveil_precis_periodique(argv[2] == "on");
            }
            // Le TSC-deadline sur materiel nu : sans preuve, a part.
            "materiel" if argc >= 3 && (argv[2] == "on" || argv[2] == "off") => {
                crate::arch::x86_64::smp::veut_reveil_precis_materiel(argv[2] == "on");
            }
            autre => {
                crate::println!("reveil-precis : {} inconnu (on | off | periodique on|off | materiel on|off)", autre);
                return 1;
            }
        }
    }
    let (voulu, mode, armes, retires) = crate::arch::x86_64::smp::compteurs_reveil_precis();
    let timer = crate::arch::x86_64::smp::diagnostic_timer_local();
    crate::serial_println!(
        "REVEIL_TIMER_LOCAL cpu={} lvt={:#x} deadline_tsc={} arme_tsc={} quantum_tsc={} minuteurs_releves={}",
        timer.0, timer.1, timer.2, timer.3, timer.4, crate::arch::x86_64::smp::minuteurs_perimes());
    let (materiel, hyperviseur) = crate::arch::x86_64::smp::reveil_precis_domaine();
    // Diagnostic de la queue au repos : cumuls, l'A/B en fait des differences.
    let d = crate::arch::x86_64::smp::diagnostic_reveil_precis();
    let tardifs = crate::kernel::task::compteurs_tardifs();
    let installes = crate::kernel::task::compteurs_reveils_installes();
    // Emissions serie > 2 ms interruptions masquees : sous KVM, chaque octet
    // est une sortie vers QEMU ; a SMP1, c'est un retard impose a tout reveil.
    let serie = crate::drivers::serial::emissions_masquees();
    let occupe = crate::arch::x86_64::smp::compteurs_reveil_occupe();
    // DIAGNOSTIC #407 : balayages dus refuses a l'IRQ, sommeils interactifs
    // attaches a un autre coeur (minuteur d'attache non avance).
    let refus = crate::kernel::task::compteurs_refus_balayage();
    crate::serial_println!(
        "REVEIL_REFUS_BALAYAGE refuses={} pire_serie_us={} interactives_distantes={}",
        refus[0], refus[1] / 1000, refus[2]);
    let attente = crate::kernel::task::compteurs_attente_interactive();
    let occupants = crate::kernel::task::occupants_attente_interactive();
    let longues = crate::kernel::task::attentes_longues_classees();
    let renonces = crate::kernel::task::renonces_battement();
    // BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : ce que la console impose encore -- le
    // plus long morceau emis preemption coupee, et les emissions restees
    // synchrones (interruptions masquees) une fois le fil pret.
    let console = crate::drivers::serial::compteurs_console();
    crate::serial_println!(
        "REVEIL_PRECIS voulu={} minuteur={} armes={} retires_avant_service={} periodique={} materiel={} hyperviseur={} \
         tirs={} bornes_propres={} ipi_pendant_arme={} armes_dus={} refus_quantum_avant={} \
         refus_sans_borne={} refus_autres={} tardifs_soi={} tardifs_autre={} tardifs_irq={} tardifs_inactif={} \
         installes_ipi={} installes_eveilles={} auto_ipi_evites={} serie_longues={} serie_pire_us={} \
         armes_occupes={} tirs_anticipes={} avances_occupees={} \
         attentes_noyau={} attentes_utilisateur={} attente_noyau_pire_us={} attente_utilisateur_pire_us={} \
         cessions_interactives={} longues_volees={} longues_b0={} longues_b1={} longues_b1_retard={} longues_b2={} \
         renonce_anticipe={} renonce_file_vide={} renonce_garde={} renonce_rien={} renonce_meme={} \
         renonce_transition={} renonce_porte={} renonce_differee_appel={} renonce_differee_fil_noyau={} \
         occupant_noyau={} occupant_utilisateur={} \
         console_async={} console_morceau_pire_us={} console_ligne_pire_us={} console_synchrones={} console_synchrone_pire_us={}",
        voulu as u8, mode, armes, retires, crate::arch::x86_64::smp::reveil_precis_periodique() as u8,
        materiel as u8, hyperviseur as u8,
        d[0], d[1], d[3], d[4], d[5], d[6], d[7], tardifs[0], tardifs[1], tardifs[2], tardifs[3],
        installes.0, installes.1, crate::kernel::task::auto_ipi_evites(),
        serie.1, serie.0 / 1000, occupe.0, occupe.1, occupe.2,
        attente[0], attente[1], attente[2] / 1000, attente[3] / 1000, attente[4],
        longues[0], longues[1], longues[2], longues[3], longues[4],
        renonces[3], renonces[4], renonces[5], renonces[6], renonces[7],
        renonces[1], renonces[2], renonces[8], renonces[9],
        occupants[0], occupants[1],
        console.active as u8, console.morceau_pire_ns / 1000, console.ligne_pire_ns / 1000,
        console.synchrones, console.synchrone_pire_ns / 1000,
    );
    0
}

fn ordo_cession(argc: usize, argv: &[&str; 12]) -> i32 {
    use crate::kernel::scheduler::reveil::{cession_par_classe, choisit_cession_par_classe};
    if argc >= 2 {
        match argv[1] {
            "classe" => choisit_cession_par_classe(true),
            "historique" => choisit_cession_par_classe(false),
            autre => {
                crate::println!("ordo-cession : {} inconnu (classe | historique)", autre);
                return 1;
            }
        }
    }
    let (gardees, inversees) = crate::kernel::task::compteurs_cession();
    crate::serial_println!(
        "ORDO_CESSION politique={} gardees={} inversees={} activations={}",
        if cession_par_classe() { "classe" } else { "historique" }, gardees, inversees,
        crate::kernel::task::activations_gardees()
    );
    0
}

fn ordo_variante(argc: usize, argv: &[&str; 12]) -> i32 {
    use crate::kernel::scheduler::reveil::{choisit_variante, variante, Variante};
    let mut grace_ms = 0;
    if argc >= 2 {
        match argv[1] {
            "defaut" => choisit_variante(Variante::Defaut),
            "ipi-interactive" => choisit_variante(Variante::IpiInteractive),
            autre => {
                crate::println!("ordo-variante : variante inconnue {} (defaut | ipi-interactive)", autre);
                return 1;
            }
        }
        // BOUCHAUD_AB_REVEIL_IPI_V3 : DELAI DE GRACE avant le releve. Un
        // reveil decide sur un autre coeur sous l'ancienne politique (lue
        // juste avant la bascule) peut compter son IPI apres elle ; le releve
        // qui suit sert de depart au bras, et ne doit pas l'inclure.
        grace_ms = 50;
        let _ = crate::kernel::timer::attente_bornee(grace_ms, || false);
    }
    let r = crate::kernel::scheduler::preempt::stats_reveil();
    let nom = match variante() {
        Variante::Defaut => "defaut",
        Variante::IpiInteractive => "ipi-interactive",
    };
    crate::serial_println!(
        "ORDO_VARIANTE reveil={} ipi_variante={} differes={} cibles={} immediats={} ipi={} preempt_noyau={} grace_ms={}",
        nom, r.ipi_variante, r.differes, r.cibles, r.immediats, r.ipi_envoyes, r.preemptions_noyau, grace_ms
    );
    0
}

/// `type NOM...` (alias `which`) : ce que designe chaque nom.
///
/// BOUCHAUD_ARBORESCENCE_COHERENTE_V1. Les commandes du shell (`ls`, `find`,
/// `cat`...) vivent DANS le noyau : elles n'ont aucun fichier dans `/bin`, et
/// `type` le dit plutot que d'y deposer de faux binaires. Un programme reel
/// est cherche dans `PATH` (fichier executable).
fn type_cmd(argc: usize, argv: &[&str; 12], cwd: usize) -> i32 {
    if argc < 2 { println!("usage: type NOM..."); return 1; }
    let mut code = 0;
    for nom in argv.iter().take(argc).skip(1) {
        // Comme `dispatch` : un nom sans `/` qui a un motif interne est TOUJOURS
        // la commande interne, meme si un fichier du meme nom est dans PATH.
        let reponse = if !nom.contains('/') && INTERNES.contains(nom) {
            alloc::format!("{} : commande interne du shell (noyau, sans fichier)", nom)
        } else {
            // La MEME resolution que l'execution (revue #302) : le premier
            // fichier trouve dans PATH, puis le bit d'execution -- un fichier
            // non executable masque les suivants, comme pour le shell (126).
            match commands::resout_programme(nom, cwd) {
                None => { code = 1; alloc::format!("{} : introuvable", nom) }
                Some(c) => {
                    let executable = {
                        let fs = ramfs::fs();
                        matches!(fs.resolve(&c, cwd), Some(i) if commands::executable(&fs, i))
                    };
                    if executable {
                        alloc::format!("{} : {}", nom, c)
                    } else {
                        code = 1;
                        alloc::format!("{} : {} (non executable : le shell refuse, code 126)", nom, c)
                    }
                }
            }
        };
        println!("{}", reponse);
    }
    code
}

/// Imbrication maximale de `run` (un script qui en lance un autre). Au-dela,
/// erreur controlee : un script qui se lance lui-meme epuisait la pile noyau.
const RUN_PROFONDEUR_MAX: usize = 8;
static RUN_PROFONDEUR: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Taille maximale d'un script lu par `run`.
const RUN_OCTETS_MAX: usize = 256 * 1024;

/// `run <script>` : execute un script ligne a ligne.
///
/// BOUCHAUD_RUN_SANS_VERROU_V1. L'ancienne version tenait le garde du RAMFS
/// pendant TOUTE l'execution du script : la premiere ligne qui touchait au
/// systeme de fichiers (`ls`, `cat`... et deja la journalisation de la ligne)
/// le reprenait -> panique lockdep `vfs(50)`, ou blocage sans lockdep. Ici le
/// verrou n'est tenu que pour resoudre et verifier le chemin ; le contenu est
/// copie par la couche `backing` (fichier en memoire OU adosse au disque,
/// comme `cat`), verrou rendu, puis execute.
fn run_script(argc: usize, argv: &[&str; 12], cwd: &mut usize) -> i32 {
    if argc < 2 { println!("usage: run <script>"); return 1; }
    let verdict: Result<usize, &'static str> = {
        let fs = ramfs::fs();
        match fs.resolve_checked(argv[1], *cwd) {
            Err(e) => Err(e),
            Ok(i) if fs.nodes[i].kind != crate::fs::ramfs::NodeKind::File => Err("pas un fichier"),
            Ok(i) if !fs.can(i, crate::fs::ramfs::PERM_R) => Err("permission denied"),
            Ok(i) => Ok(i),
        }
    };
    let idx = match verdict {
        Ok(i) => i,
        Err(e) => { println!("run: {}: {}", argv[1], e); return 1; }
    };
    let taille = crate::fs::backing::logical_len(idx);
    if taille > RUN_OCTETS_MAX {
        println!("run: {}: script trop gros ({} octets, max {})", argv[1], taille, RUN_OCTETS_MAX);
        return 1;
    }
    let mut octets = alloc::vec![0u8; taille];
    let mut lus = 0;
    while lus < taille {
        let n = crate::fs::backing::read_at(idx, lus, &mut octets[lus..]);
        if n == 0 { println!("run: {}: lecture interrompue a l'octet {}", argv[1], lus); return 1; }
        lus += n;
    }
    let profondeur = RUN_PROFONDEUR.fetch_add(1, core::sync::atomic::Ordering::AcqRel);
    struct Sortie;
    impl Drop for Sortie {
        fn drop(&mut self) { RUN_PROFONDEUR.fetch_sub(1, core::sync::atomic::Ordering::AcqRel); }
    }
    let _sortie = Sortie;
    if profondeur >= RUN_PROFONDEUR_MAX {
        println!("run: {}: imbrication trop profonde (max {})", argv[1], RUN_PROFONDEUR_MAX);
        set_status(1);
        return 1;
    }
    let content = String::from_utf8_lossy(&octets);
    for raw in content.lines() {
        let l = trim(raw);
        if l.is_empty() || l.starts_with('#') { continue; }
        run_line_journalisee("script", l, cwd);
    }
    last_status()
}

fn contains(hay: &str, needle: &str) -> bool {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() { return false; }
    for w in 0..=h.len() - n.len() {
        if &h[w..w + n.len()] == n { return true; }
    }
    false
}

type CommandeFichier = fn(usize, &[&str; 12], usize) -> i32;

/// BOUCHAUD_CHAQUE_NOM_V1 : `rm a b c` agit sur chaque nom. Seul le premier
/// l'etait, et la commande annoncait un succes. Un nom refuse n'arrete pas les
/// suivants, mais la ligne echoue.
fn chacun(line: &str, argc: usize, argv: &[&str; 12], cwd: usize, commande: CommandeFichier) -> i32 {
    if argc <= 2 { return commande(argc, argv, cwd); }
    let noms = &mots_de(line)[1..];
    if let Some(option) = noms.iter().find(|n| n.len() > 1 && n.starts_with('-')) {
        println!("{}: option inconnue : {}", argv[0], option);
        return 1;
    }
    let mut statut = 0;
    for nom in noms {
        let mut un = [""; 12];
        un[0] = argv[0];
        un[1] = nom;
        statut = commande(2, &un, cwd).max(statut);
    }
    statut
}

/// Une source, une destination : un nom de trop se dit, il ne s'ignore pas.
fn deux_noms(argc: usize, argv: &[&str; 12], cwd: usize, commande: CommandeFichier) -> i32 {
    if argc <= 3 { return commande(argc, argv, cwd); }
    println!("{}: une source et une destination, rien de plus", argv[0]);
    1
}

/// Dispatcher : route le premier token vers la commande, renvoie un code retour.
/// `*` et `?` deviennent des noms, pour ce qui prend des fichiers seulement :
/// `echo 2 * 3` garde son etoile.
fn dispatch(line: &str, cwd: &mut usize) -> i32 {
    let nom = mots_de(line).first().copied().unwrap_or("");
    let fichiers = matches!(nom, "ls" | "cat" | "rm" | "rmdir" | "touch" | "cp" | "mv" | "exec")
        || (!INTERNES.contains(&nom) && commands::resout_programme(nom, *cwd).is_some());
    if !fichiers || !line.contains(['*', '?']) { return dispatche(line, cwd); }
    match mots::deplie(line, |dossier| noms_du_dossier(dossier, *cwd)) {
        Ok(depliee) => dispatche(&depliee, cwd),
        Err(raison) => { println!("{}: {}", nom, raison); 1 }
    }
}

fn noms_du_dossier(dossier: &str, cwd: usize) -> Vec<String> {
    let fs = ramfs::fs();
    // Chaque dossier du chemin doit se laisser traverser : une etoile ne montre rien de plus que `ls`.
    let Ok(lisibles) = fs.resolve_checked(dossier, cwd).and_then(|d| fs.enfants_lisibles(d)) else { return Vec::new() };
    lisibles.into_iter().map(|n| String::from(fs.nodes[n].name_str())).collect()
}

fn dispatche(line: &str, cwd: &mut usize) -> i32 {
    let mut argv = [""; 12];
    let argc = tokenize(line, &mut argv);
    if argc == 0 { return 0; }

    use commands as c;
    match argv[0] {
        #[cfg(volume_rr)]
        "rustrover" => crate::fs::volume_rr::commande(),
        "true" => 0,
        "false" => 1,
        "logout" | "exit" => 0,

        // Environnement & scripts
        "export" => { env_export(line); 0 }
        "env" => { env_list(); 0 }
        "unset" => { if argc >= 2 { env_unset(argv[1]); } 0 }
        "run" | "source" => run_script(argc, &argv, cwd),

        // Aide et systeme
        "help" => { print!("{}", bouchaud_agent_core::commandes::aide(argv.get(1).copied().unwrap_or(""))); 0 }
        // Le bureau et ses applications (`bureau.rs`).
        "ouvre" => bureau::ouvre(remainder_after_tokens(line, 1)),
        "ferme" => bureau::ferme(remainder_after_tokens(line, 1)),
        "fenetres" => bureau::fenetres(),
        "apparence" => bureau::apparence(argv[1]),
        "luminosite" => bureau::luminosite(argv[1]),
        "paquets" => bureau::paquets(),
        "clear" => { vga::clear(); 0 }
        "desktop" | "gui" => { crate::gui::run(); vga::clear(); 0 }
        // BOUCHAUD_BANC_PRESENTATION_V1 : BGA contre virtio-gpu, meme charge.
        // BOUCHAUD_VIRTIO_GPU_IRQ_V1 : `banc-present tache` mesure depuis une
        // tache noyau (contexte du bureau), ou l'attente peut ceder ou dormir.
        "banc-present" => {
            crate::drivers::gfx::banc_presentation(argc >= 2 && argv[1] == "tache");
            vga::clear();
            0
        }
        // BOUCHAUD_VIRTIO_GPU_IRQ_V1 : attente des reponses virtio-gpu par
        // interruption (on) ou par scrutation (off), pour l'A/B ; sans
        // argument, l'etat et les compteurs.
        "gpu-irq" => gpu_irq(argc, &argv),
        // BOUCHAUD_VIRTIO_GPU_TRAME_V1 (P10+.3b) : une trame, une soumission
        // (on) ou deux commandes par region (off, defaut) ; sans argument,
        // les compteurs. `banc-trame` : la trame type, chronometree.
        "gpu-trame" => gpu_trame(argc, &argv),
        "gpu-curseur" => gpu_curseur(argc, &argv),
        "gpu-composition" => gpu_composition(argc, &argv),
        "banc-trame" => {
            crate::drivers::gfx::banc_trame();
            vga::clear();
            0
        }
        // BOUCHAUD_REVEIL_PRECIS_V1 : reveil a l'echeance exacte au repos
        // (on) ou au tick/quantum (off), pour l'A/B ; sans argument, l'etat.
        "reveil-precis" => reveil_precis(argc, &argv),
        // BOUCHAUD_VIRTIO_GPU_TAMPONS_V1 (P10+.2b) : composition directe dans
        // la memoire du scanout virtio (direct) ou tampon arriere + copie
        // (copie, defaut), prise au prochain `enter()` ; sans argument, l'etat.
        "gpu-tampon" => gpu_tampon(argc, &argv),
        "gui-surface" => gui_surface(argc, &argv),
        // BOUCHAUD_REVEIL_IPI_INTERACTIF_EXPERIMENTAL : bascule de la variante
        // experimentale de reveil (desactivee par defaut), pour les bancs A/B.
        "ordo-variante" => ordo_variante(argc, &argv),
        // BOUCHAUD_CESSION_PAR_CLASSE_V1 : la cession au quantum par classe
        // (defaut) ou historique, pour l'A/B ; sans argument, les compteurs.
        "ordo-cession" => ordo_cession(argc, &argv),
        "serie-detenteur-suspendu" => serie_detenteur_suspendu(argc, &argv),
        "serie-banc-attend" => serie_banc_attend(argc, &argv),
        "console-async" => console_async(argc, &argv),
        "serie-verrou-suspendu" => serie_verrou_suspendu(argc, &argv),
        "serie-rafale-masquee" => serie_rafale_masquee(argc, &argv),
        "serie-dormeur-masque" => serie_dormeur_masque(argc, &argv),
        #[cfg(feature = "banc-minuteur-perdu")]
        "serie-minuteur-perdu" => serie_minuteur_perdu(argc, &argv),
        // BOUCHAUD_SERIE_LENTE_BANC_V1 : `serie-lente NS` -- NS ns de plus par
        // octet sur COM1 (le cout du port sous KVM, simule sous TCG).
        "serie-lente" => {
            let ns = if argc >= 2 { argv[1].parse::<u64>().unwrap_or(0) } else { 0 };
            crate::drivers::serial::regle_serie_lente(ns);
            crate::serial_println!("SERIE_LENTE ns_par_octet={}", ns);
            0
        }
        // BOUCHAUD_COMPTA_INJECTION_V1 (banc C6a) : `compta-injection US
        // [ancien|correctif]` -- fenetre injectee entre le `hlt` et le
        // rearmement, ordre d'avant 3adcea3c ou corrige ; `etat` : compteurs.
        "compta-injection" => {
            if argc >= 2 && argv[1] != "etat" {
                let us = argv[1].parse::<u64>().unwrap_or(0);
                let ancien = argc >= 3 && argv[2] == "ancien";
                let dechiree = argc >= 3 && argv[2] == "dechiree";
                crate::kernel::task::regle_injection_compta_dechiree(dechiree);
                crate::kernel::task::regle_injection_compta(us.saturating_mul(1000), ancien);
                crate::serial_println!("COMPTA_INJECTION fenetre_us={} ordre={}", us,
                    if ancien { "ancien" } else if dechiree { "dechiree" } else { "correctif" });
            }
            let (fenetres, cessions) = crate::kernel::task::compteurs_injection_compta();
            let inv = crate::kernel::task::invariants_compta();
            // BOUCHAUD_TEMOIN_DECHIRE_DETERMINISTE_V1 : les trois derniers
            // champs ne bougent que sous le bras `dechiree`.
            let (etrangeres, naturelles, forcees) = crate::kernel::task::compteurs_temoin_dechire();
            crate::serial_println!(
                "COMPTA_INJECTION_ETAT fenetres={} cessions={} chevauchements={} pire_chevauchement_us={} rearmes_deja_armes={} lectures_etrangeres={} migrations_naturelles={} migrations_forcees={}",
                fenetres, cessions, inv[2], inv[3] / 1000, inv[6], etrangeres, naturelles, forcees,
            );
            0
        }
        // P13_ENTREE_VALIDE_JAMAIS_JETEE_V1 (option `banc-rejet-election`) :
        // `ordo-rejet-injecte N [sans-remise]`, puis `ordo-rejet-injecte etat`.
        #[cfg(feature = "banc-rejet-election")]
        "ordo-rejet-injecte" => {
            if argc >= 2 && argv[1] != "etat" {
                let n = argv[1].parse::<u64>().unwrap_or(0);
                let sans_remise = argc >= 3 && argv[2] == "sans-remise";
                crate::kernel::task::banc_regle_rejets(n, sans_remise);
                crate::serial_println!("ORDO_REJET_INJECTE n={} remise={}", n, if sans_remise { "non" } else { "oui" });
            }
            crate::serial_println!(
                "ORDO_REJET_ETAT injectes={} remises={}",
                crate::kernel::task::banc_rejets_faits(), crate::kernel::task::pick_remises(),
            );
            0
        }
        "diagnostic" => { println!("{}", crate::kernel::diagnostic::commande(argv.get(1).copied().unwrap_or(""))); 0 }
        "pourquoi" => match crate::kernel::pourquoi::raconte(&argv[1..argc], *cwd) {
            Ok(t) => { print!("{}", t); 0 }
            Err(e) => { println!("pourquoi: {}", e); 1 }
        },
        "historique" => match (argv.get(1).copied(), argv.get(2).and_then(|n| n.parse().ok())) {
            (Some("annule"), Some(n)) => match crate::kernel::historique::annule(n) {
                Ok(quoi) => { println!("Annulé : {}.", quoi); 0 }
                Err(e) => { println!("{}", e); 1 }
            },
            (Some("annule"), None) => { println!("usage : historique annule NUMERO"); 1 }
            (mot, _) => { print!("{}", crate::kernel::historique::raconte(mot.unwrap_or(""))); 0 }
        },
        "permissions" => { print!("{}", crate::kernel::diagnostic::permissions(argv.get(1) == Some(&"journal"))); 0 }
        "version" => { c::version(); 0 }
        "uname" => { c::uname(); 0 }
        "sysinfo" => { c::sysinfo(); 0 }
        "cpuinfo" => { c::cpuinfo(); 0 }
        "meminfo" => { c::meminfo(); 0 }
        "resstat" => { c::resstat(); 0 }
        "memtop" => { c::memtop(); 0 }
        "gpuinfo" => { c::gpuinfo(); 0 }
        "resource-selftest" => {
            let ok = crate::kernel::resource::self_test();
            println!("[resource-selftest] {}", if ok { "OK" } else { "ECHEC" });
            if ok { 0 } else { 1 }
        }
        "alloctest" => { c::alloctest(); 0 }
        "devices" => { c::devices(); 0 }
        // BOUCHAUD_C72_CHECKPOINT_FAIL_SAFE
        //
        // La voie volontaire avant un test risque : on pose un checkpoint, on
        // continue a tester, et meme si l'extinction finale echoue le gros du
        // diagnostic est deja persistant.
        "diag-save" => {
            let bilan = crate::kernel::blackbox::checkpoint("manuel");
            if !bilan.support {
                crate::println!("diag-save : aucun support blackbox — rien n'a ete ecrit.");
                crate::println!("  la trace RAM reste valide, simplement non persistee.");
                return 1;
            }
            crate::println!(
                "diag-save : checkpoint {} — {} enregistrement(s), {} ms",
                bilan.seq, bilan.poses, bilan.duree_us / 1_000,
            );
            crate::println!(
                "  marque {} | synchronisation {} | dernier confirme {}",
                if bilan.marque { "posee" } else { "MANQUANTE" },
                if bilan.synchronise { "ok" } else { "NON RENDUE" },
                bilan.dernier_confirme,
            );
            if bilan.ok() { 0 } else { 1 }
        }
        "dmesg" => { dmesg::print(); 0 }
        // Les couleurs du journal supposent un terminal qui lit l'ANSI. C'est le
        // cas de la console de Windows depuis Windows 10, mais pas d'un journal
        // redirige vers un fichier : `journal off` rend le texte pur.
        "journal" => {
            match argv.get(1).copied() {
                Some("on") | Some("couleurs") => {
                    crate::kernel::journal::pose_couleurs(true);
                    crate::println!("journal: couleurs actives");
                }
                Some("off") | Some("brut") => {
                    crate::kernel::journal::pose_couleurs(false);
                    crate::println!("journal: couleurs coupees");
                }
                _ => crate::println!(
                    "usage: journal on|off   (couleurs ANSI : {})",
                    if crate::kernel::journal::couleurs() { "actives" } else { "coupees" }
                ),
            }
            0
        }
        "history" => { c::history(argc, &argv); 0 }
        "uptime" => { c::uptime(); 0 }
        "ticks" => { c::ticks(); 0 }
        "interrupts" => { c::interrupts(); 0 }
        "ps" => { crate::kernel::process::print_table(); 0 }
        // BOUCHAUD_C24_FAUTES_PAR_PROCESSUS
        //
        // Le livre des fautes, classe du plus couteux au moins couteux. La
        // fenetre Services ne publie que les processus `browser.*` ; cette
        // commande-ci les montre TOUS, et c'est ce qu'il faut quand la lenteur
        // ne vient pas du processus qu'on soupconne.
        "fautes" => { crate::kernel::task::ecris_les_fautes(); 0 }
        "kill" => {
            match argv.get(1).and_then(|s| s.parse::<u32>().ok()) {
                Some(pid) => {
                    // Le processus lui-meme, pas seulement sa ligne dans `ps`.
                    let vivant = pid > 1 && crate::kernel::task::process_by_pid(pid).is_some()
                        && crate::kernel::task::code_de_sortie(pid).is_none();
                    if vivant && !crate::users::session().is_root() {
                        println!("kill: reserve a root");
                    } else if vivant {
                        crate::kernel::task::tue_processus(pid, 137);
                        println!("kill: {} termine", pid);
                    } else if crate::kernel::process::kill(pid) { println!("kill: {} termine", pid); }
                    else { println!("kill: pid {} introuvable ou protege", pid); }
                }
                None => println!("usage: kill <pid>"),
            }
            0
        }
        "free" => { crate::kernel::memory::print_info(); 0 }
        "syscalls" => { crate::kernel::abi::print_table(); 0 }
        // Instantane SMP : charge par CPU, vols, migrations, et surtout
        // `[BKL-STATS]` -- acquisitions du gros verrou, attente et tenue
        // cumulees. Deux appels encadrant une charge donnent le cout en
        // verrou de cette charge, ce qu'aucune mesure de temps ne
        // distingue toute seule.
        "smpstat" => {
            crate::kernel::task::log_smp_load();
            // BOUCHAUD_CR3_MEME_ESPACE_V1 : le meme releve que [PROC-STAT].
            crate::serial_println!(
                "BOUCHAUD_CR3_STATS commutations={} espaces_gardes={} cr3_ecrits={} cr3_evites={} cr3_noyau={} cr3_noyau_evites={}",
                crate::kernel::task::context_switches(),
                crate::kernel::vmm::ESPACES_GARDES.load(core::sync::atomic::Ordering::Relaxed),
                crate::kernel::vmm::CR3_ECRITS.load(core::sync::atomic::Ordering::Relaxed),
                crate::kernel::vmm::CR3_EVITES.load(core::sync::atomic::Ordering::Relaxed),
                crate::kernel::vmm::CR3_NOYAU.load(core::sync::atomic::Ordering::Relaxed),
                crate::kernel::vmm::CR3_NOYAU_EVITES.load(core::sync::atomic::Ordering::Relaxed),
            );
            0
        }
        // BOUCHAUD_CONTINUATION_SYNCHRONE_V1 : banc de la continuation run_noyau.
        "contexte-banc" => crate::kernel::task::banc_contexte_bsp(),
        "continuation-banc" => {
            let fils = if argc >= 2 { argv[1].parse::<u32>().unwrap_or(20) } else { 20 };
            crate::kernel::task::banc_continuation(fils)
        }
        "apps" => { crate::app::launcher::list(); 0 }
        "launch" => { if argc >= 2 { crate::app::launcher::launch(argv[1]); } else { println!("usage: launch <app>"); } 0 }
        "poweroff" | "halt" | "shutdown" => {
            println!("Arret de la machine.");
            // Le code ne compte que si l'hote ecoute le peripherique de test de
            // QEMU ; une extinction demandee a la main est toujours un succes.
            crate::kernel::power::shutdown_avec_raison(crate::kernel::power::EXIT_OK, "commande_shell")
        }
        "reboot" => {
            println!("Redemarrage de la machine.");
            crate::kernel::power::reboot()
        }
        "breakpoint" => { c::breakpoint(); 0 }
        "serial-test" => { c::serial_test(); 0 }
        "panic-test" => { c::panic_test(&argv[1..argc]); 0 }
        "roadmap" => { c::roadmap(); 0 }

        // Sessions / utilisateurs
        "whoami" => { println!("{}", users::session().username()); 0 }
        "id" => { c::id(); 0 }
        "users" => { c::users(); 0 }
        "useradd" => { c::useradd(argc, &argv); 0 }
        "userdel" => { c::userdel(argc, &argv); 0 }
        "passwd" => { c::passwd(argc, &argv); 0 }
        "session" => { c::session(argc, &argv); 0 }
        "su" => { c::su(argc, &argv, cwd); 0 }

        // Fichiers
        "type" | "which" => type_cmd(argc, &argv, *cwd),
        // Une seule ecriture : en deux, une ligne du noyau s'y glissait.
        "pwd" => { let chemin = ramfs::path_string(&ramfs::fs(), *cwd); println!("{}", chemin); 0 }
        "ls" => c::ls(&mots_de(line), *cwd),
        "tree" => c::tree(argc, &argv, *cwd),
        "cd" => c::cd(argc, &argv, cwd),
        "mkdir" => chacun(line, argc, &argv, *cwd, c::mkdir),
        "touch" => chacun(line, argc, &argv, *cwd, c::touch),
        "cat" => chacun(line, argc, &argv, *cwd, c::cat),
        "write" => { c::write(line, argc, &argv, *cwd); 0 }
        "append" => { c::append(line, argc, &argv, *cwd); 0 }
        "nano" => { c::nano(argc, &argv, *cwd); 0 }
        "edit" => { if argc >= 2 { editor::edit(argv[1], *cwd); } else { println!("usage: edit <fichier>"); } 0 }
        "rm" => chacun(line, argc, &argv, *cwd, c::rm),
        "rmdir" => chacun(line, argc, &argv, *cwd, c::rmdir),
        "cp" => deux_noms(argc, &argv, *cwd, c::cp),
        "mv" => deux_noms(argc, &argv, *cwd, c::mv),
        "stat" => c::stat(argc, &argv, *cwd),
        "chmod" => c::chmod(argc, &argv, *cwd),
        "chown" => c::chown(argc, &argv, *cwd),
        "echo" => { println!("{}", mots::texte(line, 1)); 0 }
        "date" => { c::date(); 0 }
        "bip" => c::bip(argc, &argv),
        "volume" => c::volume(argc, &argv),
        "wifi" => c::wifi(argc, &argv),
        "bluetooth" => c::bluetooth(argc, &argv),
        "nice" => c::nice(argc, &argv),
        "grep" => c::grep(argc, &argv, *cwd),
        "wc" => c::wc(argc, &argv, *cwd),
        "head" => c::head(argc, &argv, *cwd),
        "tail" => c::tail(argc, &argv, *cwd),
        "find" => c::find(argc, &argv, *cwd),
        "lspci" => { crate::arch::x86_64::pci::print_devices(); 0 }
        // L'arbre USB, concentrateurs compris. « Le clavier ne marche pas »
        // commence par « a-t-il ete vu ? » -- deux enquetes differentes selon
        // la reponse, et rien d'autre ne permet de les distinguer.
        "lsusb" => {
            // `lsusb --attends <ms>` rend la main des qu'un clavier ou une
            // souris arrive : c'est la reponse a « je viens de le brancher,
            // est-ce qu'il est vu ? ».
            let attente = if argc >= 3 && argv[1] == "--attends" {
                argv[2].parse::<u64>().unwrap_or(0).min(60_000)
            } else {
                0
            };
            crate::drivers::xhci_active::lsusb(attente);
            0
        }

        // QUI TIENT LE PILOTE, ET DANS QUEL ETAT EST LE TRANSPORT DE MASSE.
        //
        // « Le clavier ne repond plus » a deux causes qui se ressemblent a
        // l'ecran et rien d'autre ne les separe : le verrou du pilote tenu par
        // quelqu'un d'autre, et un transport de masse en reprise. Ces deux
        // lignes les distinguent sans archive et sans console serie.
        "usbetat" => {
            let v = crate::drivers::xhci_active::etat_du_verrou();
            crate::println!(
                "verrou : {} depuis {} ms | pire {} ms ({}) | prises {} contentions {} expirations {}",
                v.proprietaire.nom(),
                v.tenue_courante_ns / 1_000_000,
                v.tenue_max_ns / 1_000_000,
                v.tenue_max_proprietaire.nom(),
                v.prises, v.contentions, v.expirations,
            );
            // LA METRIQUE PHYSIQUE, SUR LA MACHINE, SANS ARCHIVE.
            //
            // C'est le chiffre qui dit si le clavier tient sa cadence. Sur la
            // machine reelle le critere est <= 30 ms ; au-dela de 50 ms, c'est
            // le defaut que l'utilisateur decrit comme « le clavier est
            // deconnecte ».
            let (ecart_ns, _) = crate::drivers::xhci_active::ecart_scrutation_hid();
            let ecart_ms = ecart_ns / 1_000_000;
            crate::println!(
                "scrutation HID : pire ecart {} ms -> {} (cible <= {} ms, defaut > {} ms)",
                ecart_ms,
                crate::drivers::xhci_active::verdict_ecart_hid(ecart_ms),
                crate::drivers::xhci_active::ECART_HID_CIBLE_MS,
                crate::drivers::xhci_active::ECART_HID_DEFAUT_MS,
            );
            // OU EST PASSE LE TEMPS, ET DONC QUI CORRIGER.
            let k = crate::drivers::xhci_active::chrono_hid();
            crate::println!(
                "  ou : reveil->tour {} us | tour->verrou {} us | famine {} us | corps {} us -> {}",
                k.wake_to_run_max_us, k.run_to_lock_max_us, k.lock_starve_max_us, k.poll_body_max_us,
                k.responsable(),
            );
            // LE CRITERE D'ACCEPTATION DE L'ORDONNANCEUR, SUR LA MACHINE.
            crate::println!(
                "  reveil->tour : {} us -> {} (cible <= {} us, defaut > {} us)",
                k.wake_to_run_max_us,
                crate::drivers::xhci_active::verdict_reveil_hid(k.wake_to_run_max_us),
                crate::drivers::xhci_active::REVEIL_HID_CIBLE_US,
                crate::drivers::xhci_active::REVEIL_HID_DEFAUT_US,
            );
            let r = crate::kernel::scheduler::preempt::stats_reveil();
            crate::println!(
                "  reveils : {} immediats, {} cibles ({} preemptions noyau, {} refus), {} differes, {} deplaces",
                r.immediats, r.cibles, r.preemptions_noyau, r.preemptions_noyau_refusees,
                r.differes, r.placements_deplaces,
            );
            crate::println!(
                "  verrou refuse {} fois (pire serie {}) sur {} tours | par proprietaire : hid {} repli {} fs {} bb {} enum {} diag {}",
                k.lock_fail_total, k.lock_fail_streak_max, k.tours,
                k.lock_fail_owner[1], k.lock_fail_owner[2], k.lock_fail_owner[3],
                k.lock_fail_owner[4], k.lock_fail_owner[5], k.lock_fail_owner[6],
            );
            let b = crate::drivers::xhci_active::releve_bot();
            crate::println!(
                "transport BOT : {} phase {} | echeances {} reprises {} ({} ok, {} ko) | refus {} | slot {} dci {}",
                b.etat.nom(), b.derniere_phase.nom(), b.echeances, b.reprises,
                b.reprises_reussies, b.reprises_echouees, b.refus,
                b.dernier_slot, b.dernier_dci,
            );
            let t = crate::kernel::blackbox::tambour();
            let (lots, manquants, prochain) = crate::kernel::blackbox::vidage_compteurs();
            crate::println!(
                "tambour : {} reserves, {} poses, {} ecrases, {} refuses, {} octets vifs",
                t.reserves, t.poses, t.ecrases, t.refuses, t.octets_vifs,
            );
            crate::println!(
                "vidage : {} lots, {} manquants, prochain {}",
                lots, manquants, prochain,
            );
            let (masque, consommees) = crate::drivers::xhci_active::injections();
            if masque != 0 || consommees != 0 {
                crate::println!("injections : masque {:#x}, {} consommee(s)", masque, consommees);
            }
            0
        }

        // ARMER UNE PANNE ARTIFICIELLE.
        //
        // Les trois pannes qui comptent -- une commande de stockage qui
        // expire, un CSW qui n'arrive pas, un verrou deja tenu -- ne se
        // fabriquent pas sur commande avec une vraie cle. Elles sont pourtant
        // exactement ce qu'il faut prouver : qu'une echeance de stockage NE
        // TUE NI le clavier NI l'ordonnanceur.
        //
        // Chaque bit est consomme a la premiere occasion : une injection
        // permanente ne prouverait rien de plus et empecherait de verifier la
        // reprise.
        // BOUCHAUD_USB_LIAISON_SUPPORT_V1 : quel support porte le volume USB,
        // ce qu'il promet, et -- avec `io` -- une lecture, une reecriture a
        // l'identique et une vidange du dernier bloc.
        "usbvolume" => {
            crate::drivers::xhci_active::diagnostic_volume(argc >= 2 && argv[1] == "io");
            0
        }
        "usbfault" => {
            if argc < 2 {
                crate::println!("usbfault <donnees|statut|verrou|vidange|tout>");
                crate::println!("  donnees : la prochaine phase de donnees BOT expire");
                crate::println!("  statut  : le prochain CSW n'arrive pas");
                crate::println!("  verrou  : la prochaine prise du pilote est refusee");
                crate::println!("  vidange : le prochain SYNCHRONIZE CACHE est refuse");
                return 1;
            }
            use crate::drivers::xhci_active as usb;
            let masque = match argv[1] {
                "donnees" => usb::INJECTE_ECHEANCE_DONNEES,
                "statut" => usb::INJECTE_ECHEANCE_STATUT,
                "verrou" => usb::INJECTE_VERROU_TENU,
                "vidange" => usb::INJECTE_REFUS_VIDANGE,
                "tout" => {
                    usb::INJECTE_ECHEANCE_DONNEES
                        | usb::INJECTE_ECHEANCE_STATUT
                        | usb::INJECTE_VERROU_TENU
                }
                autre => {
                    crate::println!("usbfault: panne inconnue « {} »", autre);
                    return 1;
                }
            };
            let arme = usb::arme_injection(masque);
            crate::println!("BOUCHAUD_USB_INJECTION_ARMEE masque={:#x}", arme);
            crate::serial_println!("BOUCHAUD_USB_INJECTION_ARMEE masque={:#x}", arme);
            0
        }

        // Reseau : loopback actif, eth0/Internet en attente du driver NIC.
        "ping" => { crate::net::ping(argc, &argv); 0 }
        "ifconfig" => { crate::net::ifconfig(); 0 }
        "ip" => crate::net::ip_cmd(argc, &argv),
        "route" => { crate::net::route_cmd(); 0 }
        "arp" => crate::net::arp_cmd(argc, &argv),
        "ifup" => { crate::net::ifup(); 0 }
        "arping" => { crate::net::arping(argc, &argv); 0 }
        "ethinfo" => { crate::drivers::e1000::print_info(); 0 }
        // L'ETAT DE LA CARTE, ET SA DUREE DE VIE.
        //
        // `netetat` repond a « que fait la carte maintenant » ; `netdiag`
        // repond a « tiendra-t-elle trois minutes », ce qu'aucune commande ne
        // savait demander avant le releve du 17 septembre.
        "netetat" => { crate::net::diagnostic::netetat(); 0 }
        "netdiag" => { crate::net::diagnostic::netdiag(argc, &argv); 0 }
        // BANC UNIQUEMENT. Injecte un ARRET DE RECEPTION REEL dans la carte,
        // applique la reparation d'anneau, et laisse le verdict differe dire
        // si la reception a repris. `persistant` coupe `RCTL.EN`, que le
        // rearmement ne rattrape pas : c'est le bras « inefficace ».
        // BANC UNIQUEMENT. Rend deterministes les pannes du client DHCP :
        // `perte N` fait disparaitre les N prochaines OFFRES acceptables,
        // `xid N` falsifie le xid des N prochaines reponses. `etat` rapporte
        // ce qui a ete ARME et ce qui a ete APPLIQUE.
        "netbanc-dhcp" => {
            let n = if argc > 2 { argv[2].parse::<u32>().unwrap_or(1) } else { 1 };
            match if argc > 1 { argv[1] } else { "etat" } {
                "perte" => crate::net::application::dhcp::banc::arme_pertes(n),
                "xid" => crate::net::application::dhcp::banc::arme_xid_faux(n),
                _ => {}
            }
            crate::net::application::dhcp::banc::rapporte(
                if argc > 1 { argv[1] } else { "etat" },
            );
            0
        }
        "netbanc-rx" => {
            let persistant = argc > 1 && argv[1] == "persistant";
            crate::net::rx_recuperation::banc(persistant);
            0
        }
        "dnsdiag" => { crate::net::diagnostic::dnsdiag(argc, &argv); 0 }
        // L'OBSERVATOIRE. Une seule source, trois consommateurs : cette
        // commande, l'ecran de demarrage et la boite noire.
        "services" => { crate::net::diagnostic::services(argc, &argv); 0 }
        "dns" | "nslookup" => { crate::net::dns_cmd(argc, &argv); 0 }
        "http" => { crate::net::http_cmd(argc, &argv); 0 }
        "wget" if argc == 2 => c::execute_programme(&alloc::format!("/bin/bo-ota --telecharge {}", argv[1]), *cwd),
        "wget" => { println!("wget <adresse web>"); 2 }
        // Le vrai Git, un programme : le noyau n'en a plus.
        "git" if c::resout_programme("git", *cwd).is_some() => c::execute_programme(line, *cwd),
        "git" => { println!("Git n'est pas installe : cherchez « git » dans Applications."); 127 }
        "preuve-internet" => crate::net::preuve_internet::commande(),
        "smoltest" => { crate::net::smoltest_cmd(argc, &argv); 0 }

        // H10 -- la machine de reference et sa preuve.
        "hwinfo" => { crate::platform::pc::trigkey::hwinfo(); 0 }
        "hwtest" => { crate::platform::pc::trigkey::hwtest(); 0 }
        // BOUCHAUD_IPC_ATTRIBUTION_V1 : ou passe le temps d'un reveil natif.
        "ipc-attribution" => { crate::kernel::native::activite::publie_attribution(); 0 }
        "bootlog" => { crate::platform::pc::trigkey::bootlog(); 0 }
        "nvmetest" => { crate::platform::pc::trigkey::nvmetest(); 0 }
        "disktest" => { crate::platform::pc::trigkey::disktest(argc, &argv); 0 }
        "ata-integrite" => { crate::drivers::ata_integrite::commande(argc, &argv); 0 }
        // BOUCHAUD_CLE_USB_TEST_V1 : les disques internes sont-ils en lecture
        // seule, et combien de commandes ont ete refusees ?
        "disques-internes" => { crate::drivers::ecriture_interne::bilan(); 0 }
        "sonde-ecriture-interne" => {
            #[cfg(feature = "banc-ecriture-interne")]
            crate::platform::pc::sonde_ecriture_interne::commande();
            #[cfg(not(feature = "banc-ecriture-interne"))]
            println!("sonde-ecriture-interne : absente de cette image (option banc-ecriture-interne)");
            0
        }
        "persist-test" => { crate::platform::pc::trigkey::persist_test(argc, &argv); 0 }
        "safe-mode" => { crate::platform::pc::trigkey::safe_mode(argc, &argv); 0 }
        // Emet des lectures NVMe depuis PLUSIEURS taches et publie la
        // profondeur de file reellement atteinte. Partitionner les ressources
        // DMA rend une profondeur superieure a un possible ; seul un appelant
        // concurrent la rend atteinte.
        "nvme-parallele" => { crate::drivers::nvme::sonde_parallele(); 0 }
        // Met les deux classes d'ordonnancement en concurrence reelle et
        // compare leurs centiles. Une priorite ne se voit que sous contention.
        "sched-latence" => {
            let bruleurs = if argc >= 2 { argv[1].parse::<usize>().unwrap_or(8) } else { 8 };
            crate::kernel::scheduler::sonde_latence::execute_avec(bruleurs);
            0
        }
        "tls-selftest" => { crate::net::tls::selftest(); 0 }
        "expr-selftest" => { c::expr_selftest(); 0 }
        "dhcp" => { crate::net::dhcp::run(); 0 }

        // Disque
        "df" => { crate::drivers::disk::print_df(); 0 }
        "installer" => c::installer(argc, &argv),
        "bo-update" => c::bo_update(argc, &argv),
        "sync" => c::sync_persistant(),
        "mount" | "mkfs.bfs" => { c::disk_placeholder(argv[0]); 0 }

        // Mode utilisateur : execution de binaires Linux natifs en ring 3.
        "exec" => c::exec_cmd(line, *cwd),
        "elfinfo" => c::elfinfo(argc, &argv, *cwd),
        "usermode" => { crate::kernel::exec::selftest(*cwd); 0 }
        "poll-selftest" => crate::kernel::exec::poll_selftest(*cwd),
        "tasks" => { crate::kernel::task::print_table(); 0 }
        "vmstat" => { crate::kernel::vmm::print_info(); 0 }
        "strace" => { c::strace(argc, &argv); 0 }
        // BOUCHAUD_PROFIL_RIP_V1 : couper le profil (A/B de son cout).
        "profil-rip" => {
            match argv.get(1).copied().filter(|_| argc >= 2) {
                Some("on") => crate::kernel::task::profil_rip_actif(true),
                Some("off") => crate::kernel::task::profil_rip_actif(false),
                _ => println!("usage: profil-rip on|off"),
            }
            println!(
                "PROFIL_RIP actif={}",
                crate::kernel::task::profil_rip_est_actif() as u8
            );
            0
        }

        // Un nom qui n'est pas une commande interne peut etre un programme.
        //
        // Le shell exigeait `exec /chemin/binaire` et rendait 127 sur
        // `/chemin/binaire` seul, alors que c'est la forme qu'ecrit tout le
        // monde. Le run 32421981699 s'est arrete precisement la :
        //
        //     + /usr/libexec/ladybird/BouchaudBrowserHost
        //     /usr/libexec/ladybird/BouchaudBrowserHost: commande inconnue
        //     === AUTORUN FIN === statut=127
        //
        // Un autorun, un lanceur de bureau ou un script tiers n'a aucune raison
        // de connaitre ce mot-cle : il n'existe dans aucun shell POSIX.
        _ => c::execute_programme(line, *cwd),
    }
}

/// Supprime les espaces en debut et fin de chaine.
pub fn trim(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && is_space(bytes[start]) { start += 1; }
    while end > start && is_space(bytes[end - 1]) { end -= 1; }
    &s[start..end]
}

fn is_space(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\r' || b == b'\n'
}

