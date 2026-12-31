//! L'etat de la fenetre, et ce que fait chaque geste.

use crate::disque::{self, raison, Corbeille};
use crate::modele::{self as f, Action, Cible, Entree, Geometrie, Vue};
use crate::sauvegarde;
use crate::veille::Veille;
use bo::saisie::Saisie;
use bo::{touche, Boite, Corps, Polices, Task};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DOUBLE_CLIC: Duration = Duration::from_millis(500);
/// Longueur d'un nom saisi, en octets.
const NOM_MAX: usize = 120;

/// Ce que l'application demande au bureau.
#[derive(Debug, PartialEq, Eq)]
pub enum Demande {
    Copie(String),
    Notes(String),
    Logiciels,
}

/// Le menu contextuel ouvert.
#[derive(Clone)]
pub struct Menu {
    pub x: i32,
    pub y: i32,
    /// Le NOM vise, jamais son rang : la liste change menu ouvert.
    pub element: Option<String>,
    pub actions: &'static [Action],
    pub survol: Option<usize>,
}

/// La fin d'un travail long : ce qu'on dit, et l'element a choisir.
pub struct Fin {
    message: String,
    choisi: Option<String>,
}

pub struct Appli {
    applications: PathBuf,
    accueil: PathBuf,
    durables: Vec<PathBuf>,
    pub dossier: PathBuf,
    pub entrees: Vec<Entree>,
    /// Quels raccourcis menent quelque part.
    pub raccourcis: [bool; f::RACCOURCIS.len()],
    pub historique: f::Historique<PathBuf>,
    pub defil: usize,
    pub choisi: Option<String>,
    pub vue: Vue,
    pub survol: Cible,
    pub menu: Option<Menu>,
    pub message: Option<String>,
    /// L'element a renommer, et le nom en cours de saisie.
    pub renomme: Option<(String, Saisie)>,
    /// L'element copie, ou coupe (vrai).
    presse: Option<(PathBuf, bool)>,
    dernier_clic: Option<(String, Instant)>,
    pub tache: Option<Task<Fin>>,
    pub veille: Veille,
    pub demandes: Vec<Demande>,
}

fn env(nom: &str) -> Option<PathBuf> {
    std::env::var_os(nom).filter(|v| !v.is_empty()).map(PathBuf::from)
}

impl Appli {
    pub fn nouvelle() -> Self {
        let accueil = env("BO_DOSSIER_PERSONNEL").or_else(|| env("HOME")).unwrap_or("/".into());
        let durables = env("BO_RACINES_DURABLES").map_or(Vec::new(), |v| {
            v.to_string_lossy().split(':').filter(|r| !r.is_empty()).map(PathBuf::from).collect()
        });
        let dossier = env("BO_DOSSIER").filter(|d| disque::ouvrable(d)).unwrap_or(accueil.clone());
        let mut a = Self::dans(accueil, durables, dossier);
        a.applications = env("BO_APPLICATIONS").unwrap_or_default();
        a.relit();
        a
    }

    fn dans(accueil: PathBuf, durables: Vec<PathBuf>, dossier: PathBuf) -> Self {
        let mut a = Self {
            accueil, applications: PathBuf::new(), durables, dossier, entrees: Vec::new(), raccourcis: Default::default(),
            historique: f::Historique::new(), defil: 0, choisi: None, vue: Vue::Grille, survol: Cible::Rien,
            menu: None, message: None, renomme: None, presse: None, dernier_clic: None, tache: None,
            veille: Veille::nouvelle(), demandes: Vec::new(),
        };
        a.veille.surveille(&a.dossier);
        a.relit();
        a
    }

    // ─── Ce que la vue lit ─────────────────────────────────────────────────

    /// Les dossiers du fil d'Ariane, jusqu'au dossier courant. Chez elle, la
    /// personne part de « Accueil », pas de l'endroit ou le systeme le range.
    pub fn ariane(&self) -> Vec<(PathBuf, String)> {
        let departs = [(self.accueil.as_path(), "Accueil"), (Path::new("/media"), "Clés USB"),
            (Path::new(f::AVANT), "Versions d'avant"), (Path::new("/"), "Racine")];
        let (depart, nom_depart) = departs.into_iter().find(|(d, _)| self.dossier.starts_with(d)).unwrap_or((Path::new("/"), "Racine"));
        let mut v: Vec<(PathBuf, String)> = self.dossier.ancestors().take_while(|d| d.starts_with(depart))
            .map(|d| (d.into(), match d.file_name() {
                _ if d == depart => nom_depart.into(),
                Some(n) if n == f::NOM_CORBEILLE => "Corbeille".into(),
                n => n.map_or(String::new(), |n| n.to_string_lossy().into_owned()),
            }))
            .collect();
        v.reverse();
        v
    }

    /// Les segments visibles du fil, et l'ellipse.
    pub fn boites_ariane(&self, p: &Polices, g: &Geometrie) -> (Vec<(usize, Boite)>, Option<Boite>) {
        let segs = self.ariane();
        let largeurs: Vec<i32> = segs.iter().enumerate()
            .map(|(k, (_, nom))| p.largeur(nom, Corps::C13, k + 1 == segs.len()) + 16).collect();
        f::segments(g.zone_ariane(), &largeurs)
    }

    pub fn chemin_raccourci(&self, i: usize) -> PathBuf {
        if f::RACCOURCIS[i].1 == f::APPLICATIONS { return self.applications.clone(); }
        match f::RACCOURCIS[i].1.strip_prefix('~') {
            Some(reste) => self.accueil.join(reste.trim_start_matches('/')),
            None => f::RACCOURCIS[i].1.into(),
        }
    }

    /// Ou vit ce qui est affiche, et si cela survit au redemarrage.
    pub fn support(&self) -> &'static str {
        if self.dans_avant() {
            "Lecture seule · rien ne s'y efface"
        } else if self.dossier.starts_with("/media") && self.dossier != Path::new("/media") {
            "Sur la clé USB · écrit automatiquement"
        } else if self.durables.iter().any(|r| self.dossier.starts_with(r)) {
            "Gardé sur le disque"
        } else {
            "Effacé à l'extinction"
        }
    }

    /// La cle USB affichee, s'il y en a une.
    pub fn cle(&self) -> Option<PathBuf> {
        sauvegarde::cle_de(&self.dossier, Path::new("/media"))
    }

    pub fn etat(&self) -> String {
        if let Some((_, s)) = &self.renomme {
            let avant = s.avant();
            return format!("Renommer en : {avant}|{}  (Entrée valide, Échap annule)", &s.texte()[avant.len()..]);
        }
        if let Some(t) = &self.tache {
            return format!("En cours : {}  (Échap arrête)", f::taille_lisible(t.suivi().fait() as usize));
        }
        if let Some(m) = &self.message {
            return m.clone();
        }
        if let Some(e) = self.element_choisi() {
            let genre = f::libelle(f::genre(&e.nom, e.dossier));
            return if e.dossier { format!("« {} » — {genre}", e.nom) }
                else { format!("« {} » — {genre}, {}", e.nom, f::taille_lisible(e.octets)) };
        }
        let n = self.entrees.len();
        format!("{n} élément{}", if n > 1 { "s" } else { "" })
    }

    fn element_choisi(&self) -> Option<&Entree> {
        f::par_nom(&self.entrees, self.choisi.as_deref()?)
    }

    fn corbeille(&self) -> Corbeille {
        Corbeille::de(&self.accueil)
    }

    /// Dans les etats d'avant, qui se regardent et se recopient.
    fn dans_avant(&self) -> bool {
        self.dossier.starts_with(f::AVANT)
    }

    fn dans_corbeille(&self) -> bool {
        self.dossier == self.corbeille().dossier
    }

    // ─── Le dossier ────────────────────────────────────────────────────────

    /// Relit le dossier affiche. S'il a disparu (cle retiree), remonte.
    fn relit(&mut self) {
        loop {
            match disque::liste(&self.dossier) {
                Ok(v) => { self.entrees = v; break; }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.dossier.pop() => {
                    self.veille.surveille(&self.dossier);
                    self.choisi = None;
                    self.defil = 0;
                    self.menu = None;
                    self.renomme = None;
                }
                Err(e) => {
                    self.entrees.clear();
                    self.message = Some(format!("Dossier illisible : {}", raison(&e)));
                    break;
                }
            }
        }
        if self.element_choisi().is_none() {
            self.choisi = None;
        }
        self.raccourcis = std::array::from_fn(|i| disque::ouvrable(&self.chemin_raccourci(i)));
    }

    pub fn dossier_change(&mut self) {
        // Une copie qui ecrit mille fichiers ne fait pas relire mille fois.
        std::thread::sleep(Duration::from_millis(30));
        self.veille.vide();
        self.relit();
    }

    /// Va dans `dest`. Rend vrai si on y est alle.
    fn va(&mut self, dest: PathBuf) -> bool {
        if !disque::ouvrable(&dest) {
            self.message = Some("Accès refusé ou dossier introuvable".into());
            return false;
        }
        self.dossier = dest;
        self.defil = 0;
        self.choisi = None;
        self.menu = None;
        self.message = None;
        self.dernier_clic = None;
        self.veille.surveille(&self.dossier);
        self.relit();
        true
    }

    fn visite(&mut self, dest: PathBuf) {
        let ici = self.dossier.clone();
        if dest != ici && self.va(dest) {
            self.historique.visit(ici, self.dossier.clone());
        }
    }

    fn remonte(&mut self) {
        if let Some(p) = self.dossier.parent().map(PathBuf::from) {
            self.visite(p);
        }
    }

    // ─── Actions ───────────────────────────────────────────────────────────

    fn ouvre(&mut self, nom: &str) {
        let Some(e) = f::par_nom(&self.entrees, nom).cloned() else { return };
        let chemin = self.dossier.join(nom);
        let genre = f::genre(nom, e.dossier);
        if e.dossier {
            self.visite(chemin);
        } else if f::editable_dans_notes(genre, e.octets) {
            self.demandes.push(Demande::Notes(chemin.to_string_lossy().into_owned()));
            self.message = Some(format!("« {nom} » ouvert dans Notes"));
        } else if nom.ends_with(".bo") {
            // Le bureau la lance confinee, d'ou qu'elle vienne, ou dit pourquoi non.
            self.demandes.push(Demande::Notes(chemin.to_string_lossy().into_owned()));
            self.message = Some(format!("Ouverture de « {} »", nom.trim_end_matches(".bo")));
        } else if genre == f::Genre::Executable && {
            // « Telechargements » est un lien vers le dossier du navigateur.
            let vrai = std::fs::canonicalize(&chemin).unwrap_or(chemin);
            ["/home/atelier/Downloads", "/persist/Downloads", "/Downloads", "/tmp"].iter().any(|d| vrai.starts_with(d))
        }
        {
            self.demandes.push(Demande::Logiciels);
            self.message = Some("Installez-le depuis la fenêtre Logiciels".into());
        } else {
            self.message = Some(format!("« {nom} » : aucune application ne l'ouvre encore"));
        }
    }

    /// Lance un travail long. Un seul a la fois.
    fn lance(&mut self, travail: impl FnOnce(&bo::Suivi) -> Fin + Send + 'static) {
        if self.tache.is_some() {
            self.message = Some("Une opération est déjà en cours".into());
            return;
        }
        self.message = None;
        match Task::lance(travail) {
            Ok(t) => self.tache = Some(t),
            Err(e) => self.message = Some(format!("Opération impossible : {}", raison(&e))),
        }
    }

    pub fn tache_finie(&mut self) {
        let Some(t) = self.tache.take() else { return };
        let fin = t.resultat().unwrap_or(Fin { message: "L'opération s'est interrompue".into(), choisi: None });
        self.message = Some(fin.message);
        self.relit();
        if fin.choisi.is_some_and(|n| { self.choisi = Some(n); self.element_choisi().is_none() }) {
            self.choisi = None;
        }
    }

    /// La fenetre se ferme : arrete le travail et le laisse nettoyer.
    pub fn termine(&mut self) {
        if let Some(t) = self.tache.take() {
            t.arrete();
            let _ = t.resultat();
        }
    }

    fn colle(&mut self) {
        let Some((src, coupe)) = self.presse.clone() else {
            self.message = Some("Rien à coller : copiez ou coupez d'abord un élément".into());
            return;
        };
        let ici = self.dossier.clone();
        if coupe && src.parent() == Some(&ici) {
            self.presse = None;
            self.message = Some("Cet élément est déjà dans ce dossier".into());
            return;
        }
        if coupe && self.tache.is_none() {
            self.presse = None;
        }
        self.lance(move |suivi| {
            let r = if coupe { disque::deplace(&src, &ici, suivi) } else { disque::copie(&src, &ici, suivi) };
            match r {
                Ok(nom) => Fin { message: format!("« {nom} » {}", if coupe { "déplacé" } else { "collé" }), choisi: Some(nom) },
                Err(e) => Fin { message: format!("Impossible de coller : {}", raison(&e)), choisi: None },
            }
        });
    }

    fn sauvegarde(&mut self, cle: PathBuf) {
        let sources = ["Documents", "Images"].map(|n| (n, self.accueil.join(n)));
        self.lance(move |suivi| Fin {
            message: match sauvegarde::sauvegarde(&sources, &cle, &sauvegarde::jour(), suivi) {
                Ok(b) => b.phrase(),
                Err(e) => format!("Sauvegarde incomplète : {} · la prochaine reprendra", raison(&e)),
            },
            choisi: None,
        });
    }

    fn valide_renommage(&mut self) {
        let Some((ancien, saisie)) = self.renomme.take() else { return };
        let nom = saisie.texte().trim().to_string();
        if nom == ancien {
            return;
        }
        if nom.is_empty() || nom == "." || nom == ".." || nom.contains('/') {
            self.message = Some("Nom invalide".into());
            return;
        }
        let r = disque::renomme(&self.dossier.join(&ancien), &self.dossier.join(&nom));
        self.dit(r, format!("Renommé en « {nom} »"), "Renommage impossible", Some(nom));
    }

    /// Dit le resultat d'une action, relit le dossier et choisit `choisi`.
    fn dit(&mut self, r: std::io::Result<()>, reussi: String, echec: &str, choisi: Option<String>) {
        self.message = Some(match &r {
            Ok(()) => reussi,
            Err(e) => format!("{echec} : {}", raison(e)),
        });
        self.relit();
        if r.is_ok() {
            self.choisi = choisi.filter(|n| f::par_nom(&self.entrees, n).is_some());
        }
    }

    fn proprietes(&mut self, nom: &str) {
        let Some(e) = f::par_nom(&self.entrees, nom) else { return };
        let genre = f::libelle(f::genre(nom, e.dossier));
        let taille = if e.dossier { String::new() } else { format!(", {}", f::taille_lisible(e.octets)) };
        self.message = Some(match std::fs::symlink_metadata(self.dossier.join(nom)) {
            Ok(m) => format!("{nom} — {genre}{taille} — droits {:03o}, propriétaire {}", m.mode() & 0o777, compte(m.uid())),
            Err(e) => format!("{nom} : {}", raison(&e)),
        });
    }

    fn agit(&mut self, action: Action, element: Option<String>) {
        let sans_element = matches!(action, Action::NouveauDossier | Action::NouveauFichier | Action::Coller
            | Action::VueGrille | Action::VueListe | Action::CopierChemin | Action::ViderCorbeille);
        let nom = match element {
            Some(n) if f::par_nom(&self.entrees, &n).is_some() => n,
            None if sans_element => String::new(),
            Some(_) => { self.message = Some("L'élément n'existe plus".into()); return; }
            None => { self.message = Some("Sélectionnez d'abord un élément".into()); return; }
        };
        // `join("")` ajouterait une barre finale.
        let chemin = if nom.is_empty() { self.dossier.clone() } else { self.dossier.join(&nom) };
        match action {
            Action::Ouvrir | Action::OuvrirNotes => self.ouvre(&nom),
            Action::CopierChemin => {
                let p = chemin.to_string_lossy().into_owned();
                self.message = Some(format!("Chemin copié : {p}"));
                self.demandes.push(Demande::Copie(p));
            }
            Action::Proprietes => self.proprietes(&nom),
            Action::Pourquoi => {
                let chemin = chemin.to_string_lossy();
                let su = std::fs::read_to_string("/proc/bouchaud/pourquoi").unwrap_or_default();
                self.message = Some(su.lines().find_map(|l| l.split_once('\t').filter(|(c, _)| *c == chemin))
                    .map_or_else(|| format!("{nom} : personne ne l'a modifié depuis que ce suivi existe"), |(_, p)| format!("{nom} : {p}")));
            }
            Action::NouveauDossier | Action::NouveauFichier => {
                match disque::cree(&self.dossier, action == Action::NouveauDossier) {
                    Ok(n) => self.dit(Ok(()), format!("« {n} » créé"), "", Some(n)),
                    Err(e) => self.dit(Err(e), String::new(), "Création impossible", None),
                }
            }
            Action::Supprimer => {
                let r = disque::supprime_un(&chemin);
                self.dit(r, format!("« {nom} » supprimé"), "Suppression impossible", None);
            }
            Action::VueGrille => { self.vue = Vue::Grille; self.defil = 0; }
            Action::VueListe => { self.vue = Vue::Liste; self.defil = 0; }
            Action::Copier | Action::Couper => {
                let coupe = action == Action::Couper;
                self.presse = Some((chemin, coupe));
                self.message = Some(format!("« {nom} » {} : collez-le dans un dossier", if coupe { "coupé" } else { "copié" }));
            }
            Action::Coller => self.colle(),
            Action::Renommer => {
                self.renomme = Some((nom.clone(), Saisie::neuve(&nom)));
                self.message = None;
            }
            Action::Corbeille => {
                let r = self.corbeille().jette(&chemin);
                self.dit(r, format!("« {nom} » mis à la corbeille"), "Corbeille impossible", None);
            }
            Action::Restaurer => match self.corbeille().restaure(&nom) {
                Ok((n, false)) => self.dit(Ok(()), format!("« {n} » restauré"), "", None),
                Ok((n, true)) => self.dit(Ok(()), format!("« {n} » restauré dans l'accueil (origine disparue)"), "", None),
                Err(e) => self.dit(Err(e), String::new(), "Restauration impossible", None),
            },
            Action::Remettre => {
                let Some(cible) = chemin.to_str().and_then(f::place_d_avant).map(PathBuf::from) else { return };
                let c = self.corbeille();
                self.lance(move |suivi| Fin {
                    message: match disque::remet(&chemin, &cible, &c, suivi) {
                        Ok(true) => format!("« {nom} » remis à sa place ; la version actuelle est à la corbeille"),
                        Ok(false) => format!("« {nom} » remis à sa place"),
                        Err(e) => format!("Impossible de le remettre : {}", raison(&e)),
                    },
                    choisi: None,
                });
            }
            Action::ViderCorbeille => {
                let c = self.corbeille();
                self.lance(move |suivi| Fin {
                    message: match c.vide(suivi) {
                        Ok((n, 0)) => format!("Corbeille vidée ({n} élément{})", if n > 1 { "s" } else { "" }),
                        Ok((n, refus)) => format!("{n} élément(s) supprimé(s), {refus} refusé(s)"),
                        Err(e) => format!("Corbeille impossible à vider : {}", raison(&e)),
                    },
                    choisi: None,
                });
            }
        }
    }

    // ─── Gestes ────────────────────────────────────────────────────────────

    fn cible(&self, p: &Polices, g: &Geometrie, x: i32, y: i32) -> Cible {
        if self.cle().is_some() && g.sauvegarde().contient(x, y) {
            return Cible::Sauvegarde;
        }
        g.cible(x, y, self.entrees.len(), self.vue, self.defil, &self.boites_ariane(p, g).0)
    }

    pub fn survole(&mut self, p: &Polices, (l, h): (i32, i32), x: i32, y: i32) {
        let g = Geometrie::new(l, h);
        if let Some(m) = &mut self.menu {
            m.survol = Geometrie::entree_sous(g.menu(m.x, m.y, m.actions.len()), m.actions.len(), x, y);
        } else {
            self.survol = self.cible(p, &g, x, y);
        }
    }

    pub fn clic(&mut self, p: &Polices, (l, h): (i32, i32), x: i32, y: i32) {
        let g = Geometrie::new(l, h);
        // Un menu ouvert prend le clic : une entree s'execute, ailleurs il se ferme.
        if let Some(m) = self.menu.take() {
            if let Some(k) = Geometrie::entree_sous(g.menu(m.x, m.y, m.actions.len()), m.actions.len(), x, y) {
                self.agit(m.actions[k], m.element);
            }
            return;
        }
        // Cliquer ailleurs abandonne la saisie d'un nom.
        self.renomme = None;
        match self.cible(p, &g, x, y) {
            Cible::Retour => {
                let ici = self.dossier.clone();
                if let Some(d) = self.historique.back(ici, |d| disque::ouvrable(d)) { self.va(d); }
            }
            Cible::Avance => {
                let ici = self.dossier.clone();
                if let Some(d) = self.historique.forward(ici, |d| disque::ouvrable(d)) { self.va(d); }
            }
            Cible::Parent => self.remonte(),
            Cible::Segment(i) => if let Some((d, _)) = self.ariane().get(i).cloned() { self.visite(d); },
            Cible::Sauvegarde => if let Some(cle) = self.cle() { self.sauvegarde(cle); },
            Cible::VueGrille => self.agit(Action::VueGrille, None),
            Cible::VueListe => self.agit(Action::VueListe, None),
            Cible::Raccourci(i) if self.raccourcis[i] => self.visite(self.chemin_raccourci(i)),
            Cible::Raccourci(i) => self.message = Some(format!("« {} » n'existe pas dans ce dossier personnel", f::RACCOURCIS[i].0)),
            Cible::Element(i) => {
                let nom = self.entrees[i].nom.clone();
                self.choisi = Some(nom.clone());
                self.message = None;
                if self.dernier_clic.take().is_some_and(|(n, t)| n == nom && t.elapsed() < DOUBLE_CLIC) {
                    self.ouvre(&nom);
                } else {
                    self.dernier_clic = Some((nom, Instant::now()));
                }
            }
            Cible::Fond => { self.choisi = None; self.message = None; self.dernier_clic = None; }
            Cible::Rien => {}
        }
    }

    fn ouvre_menu(&mut self, x: i32, y: i32) {
        let e = self.element_choisi();
        let (dossier, texte) = e.map_or((false, false), |e|
            (e.dossier, !e.dossier && f::editable_dans_notes(f::genre(&e.nom, false), e.octets)));
        let actions = if self.dans_avant() { f::actions_d_avant(e.is_some(), dossier, self.dossier == Path::new(f::AVANT)) }
            else { f::actions_dans(e.is_some(), dossier, texte, self.dans_corbeille()) };
        self.menu = Some(Menu { x, y, element: self.choisi.clone(), actions, survol: None });
        self.message = None;
    }

    pub fn clic_droit(&mut self, (l, h): (i32, i32), x: i32, y: i32) {
        let g = Geometrie::new(l, h);
        self.menu = None;
        self.renomme = None;
        if g.contenu().contient(x, y) {
            self.choisi = g.element_sous(x, y, self.entrees.len(), self.vue, self.defil).map(|i| self.entrees[i].nom.clone());
            self.ouvre_menu(x, y);
        }
    }

    pub fn molette(&mut self, (l, h): (i32, i32), delta: i32) {
        let max = Geometrie::new(l, h).defilement_max(self.entrees.len(), self.vue) as i32;
        self.defil = (self.defil as i32).min(max).saturating_sub(delta).clamp(0, max) as usize;
        // Le menu est ancre a un point du contenu, qui defile sous lui.
        self.menu = None;
    }

    pub fn touche(&mut self, (l, h): (i32, i32), code: u32, unicode: u32, modificateurs: u32) {
        let ctrl = modificateurs & touche::CTRL != 0;
        if code == touche::ECHAP {
            if self.renomme.take().is_some() {
                self.message = Some("Renommage annulé".into());
            } else if self.menu.take().is_none() {
                if let Some(t) = &self.tache { t.arrete(); }
            }
            return;
        }
        // Renommage en cours : le clavier est a la saisie.
        if let Some((_, s)) = &mut self.renomme {
            if code == touche::ENTREE {
                self.valide_renommage();
            } else if let Some(g) = touche::geste(code, unicode).filter(|_| unicode != '/' as u32) {
                s.geste(g, ctrl, NOM_MAX);
            }
            return;
        }
        let choisi = self.choisi.clone();
        let lettre = char::from_u32(unicode).filter(|_| ctrl && code == touche::CARACTERE).map(|c| c.to_ascii_lowercase());
        let action = match (code, lettre) {
            (touche::FONCTION, _) if unicode == 2 && !self.dans_corbeille() => Some(Action::Renommer),
            (touche::SUPPRIMER, _) => Some(if self.dans_corbeille() { Action::Supprimer } else { Action::Corbeille }),
            (_, Some('c')) => Some(Action::Copier),
            (_, Some('x')) => Some(Action::Couper),
            (_, Some('v')) => Some(Action::Coller),
            _ => None,
        };
        if let Some(a) = action {
            if self.dans_avant() && a != Action::Copier {
                self.message = Some("Une version d'avant ne se modifie pas : copiez-la, ou remettez-la à sa place".into());
                return;
            }
            self.menu = None;
            let element = if a == Action::Coller { None } else { choisi };
            return self.agit(a, element);
        }
        let g = Geometrie::new(l, h);
        let (colonnes, grille) = if self.vue == Vue::Grille { (g.colonnes(), true) } else { (1, false) };
        let pas = match code {
            touche::GAUCHE if grille => (-1, 1),
            touche::DROITE if grille => (1, 1),
            touche::HAUT => (-1, colonnes),
            touche::BAS => (1, colonnes),
            touche::ENTREE => { if let Some(n) = choisi { self.ouvre(&n); } return; }
            touche::RETOUR => return self.remonte(),
            touche::MENU => return self.ouvre_menu(g.contenu().x + 40, g.contenu().y + 40),
            _ => return,
        };
        let rang = choisi.and_then(|n| f::rang(&self.entrees, &n));
        if let Some(i) = f::deplace_selection(rang, self.entrees.len(), pas.0, pas.1) {
            self.choisi = Some(self.entrees[i].nom.clone());
            self.defil = f::defilement_pour(i, self.defil, &g, self.vue);
        }
        self.menu = None;
        self.message = None;
    }
}

/// Le nom du compte `uid`, ou son numero.
fn compte(uid: u32) -> String {
    std::fs::read_to_string("/etc/passwd").ok()
        .and_then(|t| t.lines().map(|l| l.split(':').collect::<Vec<_>>())
            .find(|c| c.get(2).is_some_and(|u| u.parse() == Ok(uid))).map(|c| c[0].to_string()))
        .unwrap_or_else(|| uid.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const T: (i32, i32) = (780, 470);

    fn essai(nom: &str) -> (PathBuf, Appli) {
        let d = std::env::temp_dir().join(format!("fichiers-appli-{nom}-{}", std::process::id()));
        let _ = disque::supprime(&d);
        fs::create_dir_all(d.join("Documents")).unwrap();
        fs::write(d.join("note.txt"), "x").unwrap();
        (d.clone(), Appli::dans(d.clone(), vec![d.clone()], d))
    }
    fn noms(a: &Appli) -> Vec<&str> { a.entrees.iter().map(|e| e.nom.as_str()).collect() }
    fn attend(a: &mut Appli) {
        while a.tache.as_ref().is_some() { a.tache_finie(); }
    }

    #[test]
    fn copier_coller_renommer_et_jeter_au_clavier() {
        let (d, mut a) = essai("clavier");
        a.touche(T, touche::SUPPRIMER, 0, 0);
        assert!(a.message.as_deref().unwrap().contains("Sélectionnez"), "rien n'est choisi");
        a.touche(T, touche::BAS, 0, 0);
        a.touche(T, touche::DROITE, 0, 0);
        assert_eq!(a.choisi.as_deref(), Some("note.txt"));
        a.touche(T, touche::CARACTERE, 'c' as u32, touche::CTRL);
        a.touche(T, touche::CARACTERE, 'v' as u32, touche::CTRL);
        attend(&mut a);
        assert_eq!(noms(&a), ["Documents", "note.txt", "note.txt (copie)"]);
        assert_eq!(a.choisi.as_deref(), Some("note.txt (copie)"));

        a.touche(T, touche::FONCTION, 2, 0);
        for _ in 0.."note.txt (copie)".len() { a.touche(T, touche::RETOUR, 0, 0); }
        for c in "b/is.txt".chars() { a.touche(T, touche::CARACTERE, c as u32, 0); }
        a.touche(T, touche::ENTREE, 0, 0);
        assert_eq!(noms(&a), ["Documents", "bis.txt", "note.txt"]);
        assert_eq!(a.choisi.as_deref(), Some("bis.txt"), "le choix suit le nouveau nom");

        a.touche(T, touche::SUPPRIMER, 0, 0);
        assert_eq!(noms(&a), ["Documents", "note.txt"], "la corbeille n'est pas un dossier de plus");
        a.visite(d.join(f::NOM_CORBEILLE));
        assert_eq!(noms(&a), ["bis.txt"]);
        assert_eq!(a.ariane().iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["Accueil", "Corbeille"]);
        disque::supprime(&d).unwrap();
    }

    #[test]
    fn un_dossier_qui_disparait_ramene_au_premier_parent_restant() {
        let (d, mut a) = essai("disparu");
        a.visite(d.join("Documents"));
        fs::remove_dir(d.join("Documents")).unwrap();
        a.dossier_change();
        assert_eq!(a.dossier, d);
        assert_eq!(noms(&a), ["note.txt"]);
        assert!(!a.raccourcis[1], "le raccourci Documents ne mene plus nulle part");
        disque::supprime(&d).unwrap();
    }

    #[test]
    fn l_historique_et_les_demandes_au_bureau() {
        let (d, mut a) = essai("historique");
        assert_eq!(a.ariane(), [(d.clone(), "Accueil".to_string())]);
        a.ouvre("Documents");
        assert_eq!(a.dossier, d.join("Documents"));
        assert_eq!(a.ariane(), [(d.clone(), "Accueil".to_string()), (d.join("Documents"), "Documents".to_string())]);
        a.touche(T, touche::RETOUR, 0, 0);
        assert_eq!(a.dossier, d);
        assert!(a.historique.peut_reculer());
        a.ouvre("note.txt");
        a.agit(Action::CopierChemin, None);
        let p = d.to_string_lossy();
        assert_eq!(a.demandes, [Demande::Notes(format!("{p}/note.txt")), Demande::Copie(p.to_string())]);
        assert_eq!(a.support(), "Gardé sur le disque");
        a.dossier = d.parent().unwrap().into();
        assert_eq!(a.ariane()[0], (PathBuf::from("/"), "Racine".to_string()));
        disque::supprime(&d).unwrap();
    }

    #[test]
    fn une_version_d_avant_ne_se_modifie_pas() {
        use super::f::*;
        assert_eq!(place_d_avant("/avant/2026-12-30 23h40/projet/a.txt").as_deref(), Some("/home/atelier/projet/a.txt"));
        for non in ["/avant", "/avant/2026-12-30 23h40", "/avant/2026-12-30 23h40/", "/home/avant/x/y"] { assert_eq!(place_d_avant(non), None); }
        for (element, dossier, date) in [(true, true, true), (true, true, false), (true, false, false), (false, false, true)] {
            let a = actions_d_avant(element, dossier, date);
            assert!(a.iter().all(|a| matches!(a, Action::Ouvrir | Action::Remettre | Action::Copier | Action::CopierChemin
                | Action::Proprietes | Action::VueGrille | Action::VueListe)), "{a:?}");
            assert_eq!(a.contains(&Action::Remettre), element && !date);
        }
        let (d, mut a) = essai("avant-clavier");
        std::fs::write(d.join("x"), "x").unwrap();
        a.relit();
        a.choisi = Some("x".into());
        a.dossier = AVANT.into();
        a.touche((760, 520), touche::SUPPRIMER, 0, 0);
        assert!(d.join("x").exists() && a.message.is_some_and(|m| m.contains("ne se modifie pas")));
    }

    #[test]
    fn le_menu_vise_l_element_meme_si_la_liste_bouge() {
        let (d, mut a) = essai("menu");
        a.choisi = Some("note.txt".into());
        a.ouvre_menu(300, 200);
        fs::write(d.join("aaa.txt"), "").unwrap();
        a.dossier_change();
        let m = a.menu.clone().unwrap();
        assert_eq!(m.actions[0], Action::OuvrirNotes);
        a.agit(Action::Supprimer, m.element.clone());
        assert_eq!(noms(&a), ["Documents", "aaa.txt"]);
        a.agit(Action::Supprimer, m.element);
        assert_eq!(a.message.as_deref(), Some("L'élément n'existe plus"));
        assert_eq!(noms(&a), ["Documents", "aaa.txt"]);
        disque::supprime(&d).unwrap();
    }
}
