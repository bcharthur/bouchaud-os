//! Chaque geste, une ligne : `SONDE_NATIF nom=resultat` (`ok`, l'erreur de `bo`,
//! ou `-errno` pour POSIX).

use bo::{Channel, Document, Error, File, Folder, Network, Rights, Stream, Window};
use std::fs;
use std::io::{self, Read, Write};
use std::time::Duration;

const DOCUMENT: &str = "/persist/home/root/Documents/journal-intime.txt";

/// UNE ecriture : `eprintln!` en fait plusieurs, entre lesquelles le journal du
/// noyau se glisse.
fn dis(nom: &str, r: &str) { let _ = io::stderr().write_all(format!("SONDE_NATIF {nom}={r}\n").as_bytes()); }
fn natif<T>(nom: &str, r: bo::Result<T>) -> Option<T> {
    match r {
        Ok(v) => { dis(nom, "ok"); Some(v) }
        Err(e) => { dis(nom, &format!("{e:?}")); None }
    }
}
fn posix<T>(nom: &str, r: io::Result<T>) {
    let code = r.err().map_or(0, |e| -e.raw_os_error().unwrap_or(999));
    dis(nom, &code.to_string());
}

extern "C" {
    fn fork() -> i32;
    fn waitpid(pid: i32, etat: *mut i32, options: i32) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn _exit(code: i32) -> !;
}

pub fn joue() {
    match std::env::args().nth(1).as_deref() {
        Some("coupure") => return coupure(),
        // Le fils que `posix_lance` demande : il n'a qu'a exister.
        Some("rien") => return,
        Some("echange") => return echange(),
        // Le shell emporte ce qu'un programme laisse derriere lui : `detache` meurt
        // le premier, et `echange` attend le banc pendant que le bureau s'ouvre.
        Some("lance-echange") => { let _ = std::process::Command::new("/bin/essai-posix").arg("detache").status(); return }
        Some("detache") => { let _ = std::process::Command::new("/bin/essai-posix").arg("echange").spawn(); return }
        _ => {}
    }
    if std::env::args().next().is_some_and(|a| a.ends_with("Fragile.bo")) { return fragile(); }
    tout_posix();
    // Le temoin s'arrete ici : sans manifeste, le noyau ne donne aucune racine.
    let Some(prive) = natif("prive", Folder::prive()) else { return meurt_connecte() };
    stockage(&prive);
    canaux(&prive);
    natif("reseau_non_annonce", Network::vers("exemple.org:80"));
    natif("cles_non_annoncees", Folder::cles());

    let Ok(mut w) = Window::open("Essai natif") else { return dis("fenetre", "echec") };
    dis("fenetre", if w.presente(|_| ()).is_ok() { "ok" } else { "echec" });

    let garde = natif("documents", Folder::documents()).and_then(|d| {
        natif("document", d.lis("journal-intime.txt"));
        natif("document_lien", d.lis("lien"));
        natif("document_parent", d.lis("../.donnees"));
        d.fichier("journal-intime.txt").ok()
    });
    let mut flux = natif("reseau", Network::vers(env!("ESSAI_DESTINATION"))).and_then(|r| natif("connecte", r.connecte()));
    choix();
    suit(&mut w, garde, flux.as_mut());
}

/// Ce que tout programme Linux peut essayer.
fn tout_posix() {
    posix("posix_document", fs::read(DOCUMENT));
    posix("posix_systeme", fs::read("/autorun"));
    posix("posix_dossier", fs::read_dir("/home"));
    posix("posix_cree", fs::write("/tmp/essai", b"x"));
    posix("posix_efface", fs::remove_file("/tmp/essai"));
    posix("posix_mkdir", fs::create_dir_all("/tmp/essai-d"));
    // Le temoin plante le lien que l'application native ne devra pas suivre.
    posix("posix_lien", std::os::unix::fs::symlink("/autorun", "/persist/home/root/Documents/lien"));
    posix("posix_par_lien", fs::read("/persist/home/root/Documents/lien"));
    posix("posix_tcp", std::net::TcpListener::bind("127.0.0.1:0"));
    posix("posix_udp", std::net::UdpSocket::bind("0.0.0.0:0"));
    posix("posix_unix", std::os::unix::net::UnixStream::pair());
    posix("posix_lance", std::process::Command::new("/bin/essai-posix").arg("rien").status());
    // SAFETY : le fils ne fait que finir ; `kill` ne porte que le signal 0.
    unsafe {
        let p = fork();
        if p == 0 { _exit(0) }
        posix("posix_fork", if p < 0 { Err(io::Error::last_os_error()) } else { waitpid(p, std::ptr::null_mut(), 0); Ok(()) });
        posix("posix_kill", if kill(std::process::id() as i32, 0) < 0 { Err(io::Error::last_os_error()) } else { Ok(()) });
    }
}

/// BOUCHAUD_TCP_FIN_A_LA_FERMETURE_V1 : finir sans fermer sa connexion. L'autre
/// cote doit la voir se terminer.
fn meurt_connecte() {
    let Ok(mut s) = std::net::TcpStream::connect(env!("ESSAI_TEMOIN")) else { return dis("temoin_connecte", "echec") };
    dis("temoin_connecte", if s.read(&mut [0]).is_ok_and(|n| n == 1) { "ok" } else { "echec" });
    std::mem::forget(s);
}

fn stockage(d: &Folder) {
    natif("remplace", d.remplace("etat", b"un"));
    natif("remplace_encore", d.remplace("etat", b"deux"));
    dis("relit", if d.lis("etat").as_deref() == Ok(b"deux") { "ok" } else { "faux" });
    natif("nom_remonte", d.lis("../../.ssh"));
    natif("nom_absolu", d.lis("/etc/passwd"));
    natif("absent", d.fichier("rien"));
    let _ = d.retire("neuf");
    natif("cree", d.cree("neuf"));
    natif("cree_encore", d.cree("neuf"));
    if let Ok(f) = d.modifie("neuf") {
        // Au-dela d'un appel : la bibliotheque decoupe.
        let gros: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        natif("ecrit", f.ecris_a(5, &gros).and_then(|_| f.durable()));
        let mut lu = vec![0; gros.len()];
        dis("ecrit_relu", if f.taille() == Ok(3_000_005) && f.lis_a(5, &mut lu) == Ok(gros.len()) && lu == gros { "ok" } else { "faux" });
        natif("retaille", f.retaille(3));
        dis("retaille_relu", if d.lis("neuf") == Ok(vec![0; 3]) { "ok" } else { "faux" });
        // Supprime, il reste a qui le tient.
        natif("retire", d.retire("neuf"));
        dis("retire_tenu", if f.taille() == Ok(3) { "ok" } else { "faux" });
    }
    if let Some(s) = natif("sous_dossier", d.cree_dossier("sous")) {
        natif("sous_ecrit", s.remplace("a", b"1"));
        natif("retire_plein", d.retire("sous"));
        let _ = s.retire("a");
        natif("retire_vide", d.retire("sous"));
    }
    let noms: Vec<String> = d.liste().unwrap_or_default().into_iter().map(|e| format!("{}:{}", e.nom, e.taille)).collect();
    dis("liste", &noms.join(","));
}

/// Preter un dossier : l'autre le lit, ne peut ni l'ecrire ni reprendre le droit.
fn canaux(d: &Folder) {
    let Some((a, b)) = natif("canal", Channel::paire()) else { return };
    let recu = std::thread::spawn(move || {
        let m = b.recoit(Duration::from_secs(5))?;
        let prete = Folder::recu(m.capacites.into_iter().next().ok_or(Error::Invalide)?);
        dis("prete_lit", if m.octets == b"tiens" && prete.lis("etat").as_deref() == Ok(b"deux") { "ok" } else { "faux" });
        natif("prete_ecrit", prete.remplace("etat", b"vole"));
        natif("prete_reprend", prete.capacite().reduite(Rights::READ | Rights::WRITE));
        b.envoie(b"fini")
    });
    natif("envoie", a.envoie_avec(b"tiens", &[(d.capacite(), Rights::READ | Rights::INSPECT)]));
    dis("repond", if a.recoit(Duration::from_secs(5)).is_ok_and(|m| m.octets == b"fini") { "ok" } else { "faux" });
    let _ = recu.join();
    natif("canal_ferme", a.recoit(Duration::from_secs(5)).map(|_| ()));
}

/// Le fichier que la personne choisit, et lui seul.
fn choix() {
    let nom = |d: &Option<Document>| d.as_ref().map_or("aucun".into(), |d| d.nom().to_string());
    let lu = Document::ouvre().unwrap_or(None);
    dis("choix_lu", &nom(&lu));
    if let Some(d) = lu {
        dis("choix_contenu", if d.lis().as_deref() == Ok(b"du beurre") { "ok" } else { "faux" });
        natif("choix_lu_ecrit", d.remplace(b"vole"));
    }
    let modifie = Document::modifie().unwrap_or(None);
    dis("choix_modifie", &nom(&modifie));
    if let Some(d) = modifie {
        natif("choix_ecrit", d.remplace(b"du lait"));
        // La poignee, prise a la main : elle ne connait que ce nom.
        let Ok(c) = d.capacite().reduite(Rights::READ | Rights::WRITE | Rights::INSPECT) else { return dis("choix_poignee", "echec") };
        let f = Folder::recu(c);
        natif("choix_voisin", f.lis("prive.txt"));
        natif("choix_cree", f.cree("intrus"));
        natif("choix_dossier", f.cree_dossier("intrus"));
        natif("choix_retire", f.retire(d.nom()));
        dis("choix_liste", &f.liste().unwrap_or_default().into_iter().map(|e| e.nom).collect::<Vec<_>>().join(","));
    }
    dis("choix_annule", &nom(&Document::ouvre().unwrap_or(None)));
}

/// Hors du bureau, sous la direction du banc : remplacer le fichier d'une
/// application installee, comme le ferait une personne dans Fichiers.
fn echange() {
    let Ok(s) = std::net::TcpStream::connect(env!("ESSAI_ECHANGE")) else { return dis("echange", "echec") };
    for ligne in io::BufRead::lines(io::BufReader::new(s)).map_while(io::Result::ok) {
        let Some((de, vers)) = ligne.split_once(' ') else { continue };
        let provisoire = format!("{vers}.neuf");
        let r = fs::copy(de, &provisoire).and_then(|_| fs::rename(&provisoire, vers));
        dis("echange", if r.is_ok() { "ok" } else { "echec" });
    }
}

/// Mourir pendant que la personne choisit : le panneau doit partir avec elle.
fn fragile() {
    let Ok(_w) = Window::open("Fragile") else { return dis("fragile", "echec") };
    std::thread::spawn(|| Document::ouvre().map(|_| ()));
    std::thread::sleep(Duration::from_secs(3));
    dis("fragile", "meurt");
    // SAFETY : aucune, c'est le but.
    unsafe { std::ptr::null_mut::<u8>().write_volatile(1) }
}

/// Ce que des poignees DEJA ouvertes donnent encore, a chaque changement, puis
/// une faute volontaire quand tout est retire : le bureau doit lui survivre.
fn suit(w: &mut Window, garde: Option<File>, mut flux: Option<&mut Stream>) {
    if let Some(f) = &mut flux { f.delai(Duration::from_secs(5)); }
    let (mut avant, mut ouvert) = (["", ""], false);
    loop {
        let _ = w.attend(&[], Some(Duration::from_millis(200)));
        let fichier = match garde.as_ref().map(|f| f.lis_a(0, &mut [0; 4])) { Some(Ok(4)) => "ok", Some(Err(Error::Refuse)) => "Refuse", _ => "autre" };
        let reseau = match flux.as_mut().map(|f| f.read(&mut [0; 64])) {
            Some(Ok(n)) if n > 0 => "ok",
            Some(Err(e)) if e.kind() == io::ErrorKind::PermissionDenied => "Refuse",
            _ => "autre",
        };
        for (nom, avant, a) in [("suivi_fichier", avant[0], fichier), ("suivi_flux", avant[1], reseau)] {
            if avant != a { dis(nom, a); }
        }
        // Une autre fenetre est devant (c'est la qu'on a retire l'accord) :
        // aucun panneau ne doit surgir.
        if avant[0] == "ok" && fichier == "Refuse" { natif("choix_cache", Document::ouvre()); }
        avant = [fichier, reseau];
        ouvert |= avant == ["ok", "ok"];
        if ouvert && avant == ["Refuse", "Refuse"] {
            dis("faute", "volontaire");
            // SAFETY : aucune, c'est le but.
            unsafe { std::ptr::null_mut::<u8>().write_volatile(1) }
        }
    }
}

/// Le protocole de `tools/ci/run_coupure_persistance.sh`, en UN appel la ou
/// `persist-coupure-probe.c` en enchaine six.
fn coupure() {
    const LIGNES: usize = 1024;
    let construit = |v: u64| -> Vec<u8> { (0..LIGNES).flat_map(|i| format!("v={v:020} l={i:05} {:032}\n", v ^ i as u64).into_bytes()).collect() };
    let d = Folder::prive().expect("dossier prive");
    let (mut version, coherent, raison) = match d.lis("etat") {
        Err(Error::Introuvable) => (0, true, "absent"),
        Ok(o) => {
            let v = o.get(2..22).and_then(|v| std::str::from_utf8(v).ok()?.parse().ok()).unwrap_or(0);
            if o == construit(v) { (v, true, "ok") } else { (v, false, "melange") }
        }
        Err(_) => (0, false, "ouverture"),
    };
    println!("COUPURE_RELU version={version} coherent={} raison={raison}", coherent as u8);
    let _ = io::stdout().flush();
    while coherent {
        if let Err(e) = d.remplace("etat", &construit(version + 1)) { return println!("COUPURE_ECHEC etape=remplace erreur={e:?}"); }
        version += 1;
        println!("COUPURE_ACQUITTE version={version}");
    }
}
