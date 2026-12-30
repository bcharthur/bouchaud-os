//! Les applications INSTALLEES depuis la bibliotheque (BOUCHAUD_PAQUETS_V1),
//! telles que le lanceur les montre.
//!
//! L'installation est faite par `/bin/bo-pkg` (anneau 3) : il ecrit
//! `/persist/apps/<id>/` et valide l'etat dans `/persist/.bouchaud/paquets`
//! (renommage atomique). Ce module ne fait que LIRE -- il ne verifie aucune
//! signature : elle l'a ete a l'installation, et `/persist` n'est ecrit que par
//! ce gestionnaire. Il suit la meme regle que `bo-pkg recupere` : l'etat fait
//! foi ; un dossier absent de l'etat, ou d'une autre version, est ignore.
//!
//! L'icone affichee est celle que l'editeur a livree DANS le paquet signe
//! (`icone=` du manifeste) ; sans elle, le lanceur montre l'initiale du nom
//! plutot que d'en inventer une.
use alloc::string::String;
use alloc::vec::Vec;
use bouchaud_pkg_core::etat::Etat;
use bouchaud_pkg_core::manifeste;

pub const CHEMIN_BIBLIOTHEQUE: &str = "/bin/bibliotheque-gui";
const RACINE: &str = "/persist/apps";
const ETAT: &str = "/persist/.bouchaud/paquets";
/// Une icone plus grosse n'est pas decodee a chaque ouverture du lanceur.
const ICONE_MAX: usize = 512 * 1024;
/// Plafond d'applications montrees (le lanceur est une grille d'ecran).
const MAX: usize = 56;

pub struct Installee {
    pub id: String,
    pub nom: String,
    /// Chemin absolu de l'executable.
    pub exec: String,
    /// PNG d'un paquet signe, ou pixels bruts d'une application native.
    pub icone: Option<Vec<u8>>,
    /// Le fichier qui porte cette icone, pour la barre de Smooth ; vide sans icone.
    pub image: String,
}

static mut LISTE: Vec<Installee> = Vec::new();

/// SAFETY : fil unique du gestionnaire de fenetres, comme `icones::CACHE`.
pub fn liste() -> &'static [Installee] {
    unsafe { &*core::ptr::addr_of!(LISTE) }
}

fn lit(chemin: &str) -> Option<Vec<u8>> {
    let noeud = crate::fs::ramfs::fs().resolve(chemin, 0)?;
    crate::fs::backing::contenu(noeud)
}

/// Une application s'ouvre avant que la liste ait ete lue : le dock et les avis
/// ont deja besoin de son icone.
pub fn connait(exec: &str) {
    if exec.ends_with(NATIVE) && !liste().iter().any(|a| a.exec == exec) { rafraichit(); }
}

/// Relit l'etat et les manifestes ; appelee a l'ouverture du lanceur.
pub fn rafraichit() {
    let mut v: Vec<Installee> = Vec::new();
    // La Bibliotheque elle-meme (application du systeme, si l'image la porte),
    // en tete : c'est par elle qu'on installe les autres. Sans icone tant que
    // l'identite visuelle definitive n'est pas livree.
    if crate::fs::ramfs::fs().resolve(CHEMIN_BIBLIOTHEQUE, 0).is_some() {
        v.push(Installee { id: String::from("bibliotheque"), nom: String::from("Bibliothèque"),
            exec: String::from(CHEMIN_BIBLIOTHEQUE), icone: None, image: String::from("logiciels") });
    }
    if let Some(etat) = lit(ETAT).and_then(|b| core::str::from_utf8(&b).ok().and_then(Etat::analyse)) {
        for i in etat.tous() {
            if v.len() >= MAX {
                break;
            }
            let dir = alloc::format!("{}/{}", RACINE, i.id);
            let Some(p) = lit(&alloc::format!("{dir}/.manifeste")).and_then(|m| manifeste::analyse(&m).ok()) else { continue };
            if p.id != i.id || p.version != i.version {
                continue;
            }
            let Some(lance) = p.lance.as_ref() else { continue };
            let icone = p.icone.as_ref().and_then(|c| lit(&alloc::format!("{dir}/{c}"))).filter(|b| b.len() <= ICONE_MAX);
            let image = match (&icone, &p.icone) { (Some(_), Some(c)) => alloc::format!("{dir}/{c}"), _ => String::new() };
            v.push(Installee { id: p.id.clone(), nom: p.nom.clone(), exec: alloc::format!("{dir}/{lance}"), icone, image });
        }
    }
    natives(&mut v);
    programmes(&mut v);
    unsafe { *core::ptr::addr_of_mut!(LISTE) = v };
}

/// Chaque `Applications/NOM.bo`, son noeud et son chemin.
fn fichiers_natifs() -> Vec<(usize, String)> {
    let mut trouvees: Vec<(usize, String)> = Vec::new();
    {
        let fs = crate::fs::ramfs::fs();
        for racine in crate::kernel::security::permissions::RACINES {
            let Some(dossier) = fs.resolve(racine.trim_end_matches('/'), 0) else { continue };
            for n in fs.enfants(dossier).filter(|&n| fs.nodes[n].kind == crate::fs::ramfs::NodeKind::File) {
                let nom = fs.nodes[n].name_str();
                // Installee par la personne, elle passe avant celle du systeme.
                if nom.ends_with(NATIVE) && !trouvees.iter().any(|(_, c)| c.ends_with(&alloc::format!("/{nom}"))) { trouvees.push((n, alloc::format!("{racine}{nom}"))); }
            }
        }
    }
    trouvees
}

/// Le chemin de l'application native de ce nom, accents et majuscules a part.
pub fn native(nom: &str) -> Option<String> {
    use bouchaud_agent_core::arguments::sans_accent;
    let voulu = sans_accent(nom.trim());
    fichiers_natifs().into_iter().map(|(_, c)| c).find(|c| sans_accent(nom_natif(c)) == voulu)
}

/// Les applications installees qui savent recevoir ce genre de contenu, sauf
/// celle qui le propose : (nom, chemin).
pub fn receveurs(genre: &str, sauf: &str) -> Vec<(String, String)> {
    use crate::kernel::native::abi::types::{ABI_MAJOR, ABI_MINOR};
    fichiers_natifs().into_iter().filter(|(n, c)| nom_natif(c) != sauf
        && matches!(crate::kernel::exec::manifeste(*n), Ok(Some(m)) if m.servie_par((ABI_MAJOR, ABI_MINOR)) && m.recoit.iter().any(|r| r == genre)))
        .map(|(_, c)| (String::from(nom_natif(&c)), c)).collect()
}

/// Le noeud et le chemin de chacune.
pub fn programmes_natifs() -> Vec<(usize, String)> { fichiers_natifs() }

/// Leurs noms, pour qui en cherche une.
pub fn noms_natifs() -> Vec<String> { fichiers_natifs().iter().map(|(_, c)| String::from(nom_natif(c))).collect() }

/// BOUCHAUD_API_NATIVE_V1 : celles qui portent un manifeste. Le nom montre est
/// celui du FICHIER, celui sous lequel le noyau la connait : une application ne
/// choisit pas de s'appeler comme une autre.
fn natives(v: &mut Vec<Installee>) {
    for (n, exec) in fichiers_natifs() {
        if v.len() >= MAX { return; }
        // Trop recente pour ce systeme : montree, et le clic dira pourquoi.
        if matches!(crate::kernel::exec::manifeste(n), Ok(None)) { continue; }
        v.push(Installee { id: exec.clone(), nom: String::from(nom_natif(&exec)), icone: crate::kernel::exec::icone(n), image: exec.clone(), exec });
    }
}

/// BOUCHAUD_LANCEUR_PROGRAMMES_V1 : les programmes Linux et Windows installes par
/// Logiciels (`/bin/prog`). Le lanceur les ignorait : ils n'existaient qu'au fond
/// de cette fenetre.
fn programmes(v: &mut Vec<Installee>) {
    let fs = crate::fs::ramfs::fs();
    for racine in RACINES_PROGRAMMES {
        let Some(dossier) = fs.resolve(racine, 0) else { continue };
        for n in fs.enfants(dossier) {
            let nom = fs.nodes[n].name_str();
            if v.len() >= MAX { return; }
            if nom.starts_with('.') || fs.nodes[n].kind != crate::fs::ramfs::NodeKind::Dir || fs.find_child(n, PROGRAMME).is_none() { continue; }
            v.push(Installee { id: String::from(nom), nom: String::from(nom), exec: alloc::format!("{racine}/{nom}/{PROGRAMME}"), icone: None, image: String::new() });
        }
    }
}

/// Ou `/bin/prog` les range (`racine`, prog.c).
const RACINES_PROGRAMMES: [&str; 2] = ["/home/atelier/Applications", "/Applications"];
const PROGRAMME: &str = "programme";

/// Le nom sous lequel Logiciels connait ce programme ; `None` : ce n'en est pas un.
pub fn programme(exec: &str) -> Option<&str> {
    let nom = RACINES_PROGRAMMES.iter().find_map(|r| exec.strip_prefix(r)?.strip_prefix('/'))?.strip_suffix(PROGRAMME)?.strip_suffix('/')?;
    (!nom.is_empty() && !nom.contains('/')).then_some(nom)
}

pub const NATIVE: &str = ".bo";

/// L'image d'une application en marche, d'apres son executable. Une native la
/// porte elle-meme : inutile que le lanceur ait deja ete ouvert.
pub fn image(exec: &str) -> &str {
    if exec.ends_with(NATIVE) { return exec; }
    liste().iter().find(|a| a.exec == exec).map_or("", |a| &a.image)
}

/// `/home/atelier/Applications/Carnet.bo` : « Carnet ».
pub fn nom_natif(chemin: &str) -> &str {
    let nom = chemin.rsplit('/').next().unwrap_or(chemin);
    nom.strip_suffix(NATIVE).unwrap_or(nom)
}

/// Les noms des logiciels que `bo-pkg` declare installes.
pub fn installees() -> Vec<String> {
    let Some(etat) = lit(ETAT).and_then(|b| core::str::from_utf8(&b).ok().and_then(Etat::analyse)) else { return Vec::new() };
    etat.tous().iter().map(|i| {
        lit(&alloc::format!("{}/{}/.manifeste", RACINE, i.id)).and_then(|m| manifeste::analyse(&m).ok())
            .map_or_else(|| i.id.clone(), |p| p.nom)
    }).collect()
}

static mut DEMANDE: Option<String> = None;

/// Enregistre une demande de lancement (identifiant bien forme seulement).
pub fn demande(id: &str) {
    if bouchaud_pkg_core::manifeste::id_valide(id) {
        // SAFETY : fil unique du gestionnaire de fenetres (le client est pompe par lui).
        unsafe { *core::ptr::addr_of_mut!(DEMANDE) = Some(String::from(id)) };
    }
}

/// Le lancement demande, resolu contre l'etat persistant ACTUEL : un
/// identifiant que `bo-pkg` ne declare pas installe ne lance rien.
pub fn prend_demande() -> Option<(String, String, String)> {
    // SAFETY : voir `demande`.
    let id = unsafe { (*core::ptr::addr_of_mut!(DEMANDE)).take()? };
    rafraichit();
    liste().iter().find(|a| a.id == id).map(|a| (a.id.clone(), a.nom.clone(), a.exec.clone()))
}
