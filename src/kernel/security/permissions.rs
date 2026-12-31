//! BOUCHAUD_PERMISSIONS_V1 : ce que chaque application telechargee a le droit de
//! faire, decide par la personne. PUR : ni horloge ni disque, teste par
//! `tools/security/test_permissions.rs`. Le noyau l'emploie par `autorisations`.
//!
//! Une application installee (`Applications/NOM`, un paquet, un programme
//! Windows) n'a AUCUNE de ces permissions au depart. La premiere fois
//! qu'elle en a besoin, le bureau pose la question ; sans reponse, c'est non.
//! La reponse se retire a tout moment dans l'application Permissions.
//!
//! Le systeme et ce qu'il livre ne passent pas par ici : leur frontiere est le
//! profil (`profile.rs`).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission { Reseau, Fichiers, Cles, Graphique, Voisinage }

pub const PERMISSIONS: [Permission; 5] =
    [Permission::Reseau, Permission::Fichiers, Permission::Cles, Permission::Graphique, Permission::Voisinage];
/// Les premieres tiennent en quatre signes sur le disque, format qu'un systeme
/// plus ancien relit apres un retour arriere ; les suivantes ont leur ligne.
const EN_SIGNES: usize = 4;

impl Permission {
    pub const fn cle(self) -> &'static str {
        match self {
            Permission::Reseau => "reseau",
            Permission::Fichiers => "fichiers",
            Permission::Cles => "cles",
            Permission::Graphique => "graphique",
            Permission::Voisinage => "voisinage",
        }
    }
    /// « NOM veut ... »
    pub const fn verbe(self) -> &'static str {
        match self {
            Permission::Reseau => "accéder au réseau et à Internet",
            Permission::Fichiers => "ouvrir vos fichiers personnels",
            Permission::Cles => "accéder à vos clés USB",
            Permission::Graphique => "utiliser la carte graphique",
            Permission::Voisinage => "recevoir des connexions de votre réseau local",
        }
    }
    pub fn depuis(rang: u8) -> Option<Permission> { PERMISSIONS.get(rang as usize).copied() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision { Demander, Permise, Refusee }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evenement { Autorise, Refuse, Retire, SansReponse, Utilise, Bloque, Choisi }

impl Evenement {
    pub const fn cle(self) -> &'static str {
        match self {
            Evenement::Autorise => "autorise",
            Evenement::Refuse => "refuse",
            Evenement::Retire => "retire",
            Evenement::SansReponse => "sans-reponse",
            Evenement::Utilise => "utilise",
            Evenement::Bloque => "bloque",
            Evenement::Choisi => "choisi",
        }
    }
}

/// Une question sans reponse ne se repose pas aussitot.
pub const REPOS_MS: u64 = 120_000;
/// Au-dela, l'application n'interrompt plus personne : la liste reste ouverte.
pub const QUESTIONS_IGNOREES_MAX: u8 = 3;
/// Une demande que plus aucun fil n'attend quitte l'ecran.
const ABANDON_MS: u64 = 1_000;
/// Ce que laisse a la personne une question posee depuis Permissions.
const PROPOSEE_MS: u64 = 30_000;
/// Deux usages plus rapproches ne font qu'une ligne du journal.
const USAGE_MS: u64 = 600_000;
const JOURNAL_MAX: usize = 200;
const APPLICATIONS_MAX: usize = 512;
const NOM_MAX: usize = 64;
const OBJET_MAX: usize = 160;
const ENTETE: &str = "PERMISSIONS1";
const MUETTE: &str = "muette";

/// Tous les programmes Windows partagent un serveur Wine et un dossier : les
/// distinguer serait une promesse que rien ne tient.
pub const WINDOWS: &str = "Programmes Windows";
/// Ce que ce module refuse de nommer partage une identite, sans permission.
pub const ILLISIBLE: &str = "Application sans nom";

/// La derniere : les applications natives livrees avec le systeme, confinees et
/// interrogees comme les autres.
pub const RACINES: [&str; 5] = ["/home/atelier/Applications/", "/persist/Applications/", "/Applications/", "/persist/apps/",
    "/usr/share/bouchaud/applications/"];

/// L'application a laquelle ce programme appartient. `chemin` : canonique.
pub fn application_de(chemin: &str) -> Option<&str> {
    if chemin == "/usr/bin/wine" || chemin == "/usr/bin/wine-preloader" || chemin.starts_with("/usr/lib/wine/") {
        return Some(WINDOWS);
    }
    let reste = RACINES.iter().find_map(|r| chemin.strip_prefix(r))?;
    let nom = reste.split('/').next().unwrap_or("");
    // Le dossier de Wine porte les programmes installes par leurs installateurs.
    if nom == ".wine" { return Some(WINDOWS); }
    let lisible = !nom.is_empty() && nom.len() <= NOM_MAX && !nom.chars().any(char::is_control)
        && nom != WINDOWS;
    Some(if lisible { nom } else { ILLISIBLE })
}

fn sous(chemin: &str, racine: &str) -> bool {
    chemin.strip_prefix(racine).is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// La permission qu'exige ce chemin (canonique) pour une application installee.
pub fn pour_chemin(chemin: &str) -> Option<Permission> {
    if sous(chemin, "/media") { return Some(Permission::Cles); }
    if sous(chemin, "/dev/dri") { return Some(Permission::Graphique); }
    // Les programmes, leurs reglages (`.maison`, `.wine`) et ce qui les fait
    // tourner ne sont pas des documents.
    const COMMUNS: [&str; 7] = ["/home/atelier/Applications", "/home/atelier/.opengl", "/home/atelier/.logiciels",
        "/home/atelier/.paquets", "/persist/Applications", "/persist/apps", "/Applications"];
    if COMMUNS.iter().any(|r| sous(chemin, r)) { return None; }
    ["/home", "/persist", "/avant", "/root", "/Downloads", "/Documents", "/Images", "/T\u{e9}l\u{e9}chargements", "/Bureau"].iter().any(|r| sous(chemin, r) && chemin != "/home" && chemin != "/persist")
        .then_some(Permission::Fichiers)
}

pub fn pour_socket(domaine: u32) -> Option<Permission> {
    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 10;
    matches!(domaine, AF_INET | AF_INET6).then_some(Permission::Reseau)
}

#[derive(Clone, Copy, Debug)]
struct Droit { decision: Decision, ignorees: u8, repos_jusqu_a: u64, usage: u64, fois: u64 }

const DROIT_NEUF: Droit = Droit { decision: Decision::Demander, ignorees: 0, repos_jusqu_a: 0, usage: 0, fois: 0 };

/// BOUCHAUD_EDITEUR_V1 : de qui vient une application native. Le NOM d'un fichier
/// se copie ; ceci, non.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editeur {
    /// Livree dans l'image du systeme.
    Systeme,
    /// Signee : la cle publique de son editeur. Une mise a jour garde la meme.
    Cle([u8; 32]),
    /// BOUCHAUD_EDITEUR_PQ_V1 : signee deux fois ; la meme cle, et l'empreinte de
    /// sa cle ML-DSA-65, qu'un ordinateur quantique ne sait pas imiter.
    Double([u8; 32], [u8; 32]),
    /// Non signee : l'empreinte du fichier. La moindre modification en fait une autre.
    Empreinte([u8; 32]),
}

impl Editeur {
    /// Pour la personne : la cle abregee distingue deux editeurs.
    pub fn montre(&self) -> String {
        match self {
            Editeur::Systeme => "du système".into(),
            Editeur::Cle(o) | Editeur::Double(o, _) => format!("signée {:02x}{:02x}", o[0], o[1]),
            Editeur::Empreinte(_) => "non signée".into(),
        }
    }
    fn texte(&self) -> String {
        let (genre, o) = match self {
            Editeur::Systeme => return "systeme".into(),
            Editeur::Cle(o) => ("cle", o),
            Editeur::Double(o, _) => ("double", o),
            Editeur::Empreinte(o) => ("empreinte", o),
        };
        let mut t = format!("{genre}:");
        let seconde: &[u8] = if let Editeur::Double(_, q) = self { q } else { &[] };
        for b in o.iter().chain(seconde) { t.push_str(&format!("{b:02x}")); }
        t
    }
    fn lit(t: &str) -> Option<Editeur> {
        if t == "systeme" { return Some(Editeur::Systeme); }
        let (genre, hexa) = t.split_once(':')?;
        if genre == "double" {
            return Some(Editeur::Double(octets_lus(hexa.get(..64)?)?, octets_lus(hexa.get(64..)?)?));
        }
        let o = octets_lus(hexa)?;
        match genre { "cle" => Some(Editeur::Cle(o)), "empreinte" => Some(Editeur::Empreinte(o)), _ => None }
    }

    fn cle(&self) -> Option<&[u8; 32]> {
        match self { Editeur::Cle(c) | Editeur::Double(c, _) => Some(c), _ => None }
    }

    /// Le meme editeur que `ancien`, qui signe maintenant deux fois. Jamais
    /// l'inverse : une signature de moins ne prouve plus la meme chose.
    pub fn renforce(&self, ancien: &Editeur) -> bool {
        matches!((ancien, self), (Editeur::Cle(a), Editeur::Double(c, _)) if a == c)
    }
}

fn octets_lus(hexa: &str) -> Option<[u8; 32]> {
    if hexa.len() != 64 || !hexa.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) { return None; }
    let mut o = [0; 32];
    for (i, b) in o.iter_mut().enumerate() { *b = u8::from_str_radix(&hexa[i * 2..i * 2 + 2], 16).ok()?; }
    Some(o)
}

/// BOUCHAUD_CLE_RETIREE_V1 : les cles d'editeur qui ne prouvent plus rien (volees,
/// perdues), et celle qui les remplace. Livrees avec le systeme, donc signees avec
/// lui : une mise a jour suffit a arreter une cle volee sur toutes les machines.
pub struct Retirees(Vec<([u8; 32], Option<[u8; 32]>)>);

impl Retirees {
    pub const fn aucune() -> Self { Self(Vec::new()) }

    /// Le second nombre : les lignes illisibles, que le systeme signale.
    pub fn lit(texte: &str) -> (Self, usize) {
        let (mut liste, mut illisibles) = (Vec::new(), 0);
        for ligne in texte.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let mut m = ligne.split_whitespace();
            let ancienne = m.next().and_then(octets_lus);
            let suivante = m.next().map(octets_lus);
            match (ancienne, suivante, m.next()) {
                (Some(a), None, None) => liste.push((a, None)),
                (Some(a), Some(Some(s)), None) if s != a => liste.push((a, Some(s))),
                // La cle a retirer est lisible : la retirer quand meme.
                (Some(a), ..) => { liste.push((a, None)); illisibles += 1; }
                _ => illisibles += 1,
            }
        }
        (Self(liste), illisibles)
    }

    pub fn nombre(&self) -> usize { self.0.len() }

    pub fn retiree(&self, e: &Editeur) -> bool { e.cle().is_some_and(|c| self.0.iter().any(|(a, _)| a == c)) }

    /// L'editeur en a-t-il une autre ? Sinon, rien de lui ne s'installera plus.
    pub fn remplacee(&self, e: &Editeur) -> bool { e.cle().is_some_and(|c| self.0.iter().any(|(a, s)| a == c && s.is_some())) }

    /// `nouveau` est-il le meme editeur que `ancien`, sous sa cle d'aujourd'hui ?
    pub fn succede(&self, ancien: &Editeur, nouveau: &Editeur) -> bool {
        let (Some(ancienne), Some(nouvelle)) = (ancien.cle(), nouveau.cle()) else { return false };
        if matches!((ancien, nouveau), (Editeur::Double(..), Editeur::Cle(_))) { return false; }
        let mut c = *ancienne;
        // Une boucle dans la liste s'arrete a sa longueur.
        for _ in 0..self.0.len() {
            let Some(s) = self.0.iter().find(|(a, _)| *a == c).and_then(|(_, s)| *s) else { return false };
            if s == *nouvelle { return !self.retiree(nouveau); }
            c = s;
        }
        false
    }
}

/// Ce que `reconnait` conclut d'un fichier qui porte le nom d'une application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconnue { Connue, Nouvelle, Etrangere }

/// Dans le releve : `Retirable`, Permissions peut la desinstaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence { Absente = 0, Installee = 1, Retirable = 2 }

#[derive(Clone, Debug)]
struct Application { nom: String, droits: [Droit; PERMISSIONS.len()], editeur: Option<Editeur>, muette: bool }

impl Application {
    fn neuve(nom: &str) -> Self { Self { nom: nom.into(), droits: [DROIT_NEUF; PERMISSIONS.len()], editeur: None, muette: false } }
}

#[derive(Clone, Debug)]
pub struct Ligne {
    pub quand_ms: u64,
    pub application: String,
    pub permission: Permission,
    pub evenement: Evenement,
    pub objet: String,
    pub fois: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Demande { pub application: u16, pub nom: String, pub permission: Permission, pub objet: String, vue_ms: u64 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reponse { Permis, Refuse, Attendre }

/// Le numero d'une application est son rang plus un ; 0 : pas une application.
pub struct Registre { applications: Vec<Application>, journal: Vec<Ligne>, demandes: Vec<Demande> }

fn borne(texte: &str) -> String {
    texte.chars().map(|c| if c.is_control() { '?' } else { c }).take(OBJET_MAX).collect()
}

impl Registre {
    pub const fn neuf() -> Self { Self { applications: Vec::new(), journal: Vec::new(), demandes: Vec::new() } }

    pub fn numero(&mut self, nom: &str) -> u16 {
        if let Some(i) = self.applications.iter().position(|a| a.nom == nom) { return i as u16 + 1; }
        if self.applications.len() >= APPLICATIONS_MAX {
            // Table pleine : la derniere place, commune, dont on oublie les droits.
            let derniere = &mut self.applications[APPLICATIONS_MAX - 1];
            if derniere.nom != ILLISIBLE { *derniere = Application::neuve(ILLISIBLE); }
            return APPLICATIONS_MAX as u16;
        }
        self.applications.push(Application::neuve(nom));
        self.applications.len() as u16
    }

    fn droit(&mut self, application: u16, permission: Permission) -> Option<&mut Droit> {
        Some(&mut self.applications.get_mut((application as usize).checked_sub(1)?)?.droits[permission as usize])
    }

    pub fn nom(&self, application: u16) -> &str {
        (application as usize).checked_sub(1).and_then(|i| self.applications.get(i)).map_or(ILLISIBLE, |a| &a.nom)
    }

    pub fn decision(&self, application: u16, permission: Permission) -> Decision {
        (application as usize).checked_sub(1).and_then(|i| self.applications.get(i))
            .map_or(Decision::Refusee, |a| a.droits[permission as usize].decision)
    }

    fn note(&mut self, application: u16, permission: Permission, evenement: Evenement, objet: &str, maintenant: u64) {
        let nom = String::from(self.nom(application));
        let objet = borne(objet);
        // Le meme refus en boucle ne chasse pas le reste du journal.
        if let Some(l) = self.journal.iter_mut().rev().take(24).find(|l| l.evenement == evenement
            && l.permission == permission && l.application == nom && l.objet == objet && evenement == Evenement::Bloque)
        {
            l.fois = l.fois.saturating_add(1);
            l.quand_ms = maintenant;
            return;
        }
        if self.journal.len() >= JOURNAL_MAX { self.journal.remove(0); }
        self.journal.push(Ligne { quand_ms: maintenant, application: nom, permission, evenement, objet, fois: 1 });
    }

    /// Le controle, sans attente : seule une permission accordee passe.
    pub fn permise(&self, application: u16, permission: Permission) -> bool {
        application == 0 || self.decision(application, permission) == Decision::Permise
    }

    /// Un acces va avoir lieu : le noter, ou poser la question. `bureau` : une
    /// personne peut repondre. Rappele tant que la reponse est `Attendre`.
    pub fn demande(&mut self, application: u16, permission: Permission, objet: &str, bureau: bool, maintenant: u64) -> Reponse {
        let Some(droit) = self.droit(application, permission) else { return Reponse::Refuse };
        match droit.decision {
            Decision::Permise => {
                droit.fois = droit.fois.saturating_add(1);
                let nouveau = droit.fois == 1 || maintenant >= droit.usage.saturating_add(USAGE_MS);
                if nouveau {
                    droit.usage = maintenant;
                    self.note(application, permission, Evenement::Utilise, objet, maintenant);
                }
                Reponse::Permis
            }
            Decision::Demander if bureau && maintenant >= droit.repos_jusqu_a && droit.ignorees < QUESTIONS_IGNOREES_MAX => {
                match self.demandes.iter_mut().find(|d| d.application == application && d.permission == permission) {
                    Some(d) => d.vue_ms = d.vue_ms.max(maintenant),
                    None => {
                        let nom = String::from(self.nom(application));
                        self.demandes.push(Demande { application, nom, permission, objet: borne(objet), vue_ms: maintenant });
                    }
                }
                Reponse::Attendre
            }
            _ => {
                self.note(application, permission, Evenement::Bloque, objet, maintenant);
                Reponse::Refuse
            }
        }
    }

    /// L'application Permissions demande un acces de plus : le noyau pose la question lui-meme.
    /// Vrai : elle attend une reponse.
    pub fn propose(&mut self, application: u16, permission: Permission, objet: &str, maintenant: u64) -> bool {
        if application == 0 || application as usize > self.applications.len() || self.decision(application, permission) == Decision::Permise { return false; }
        let nom = String::from(self.nom(application));
        self.demandes.retain(|d| d.application != application || d.permission != permission);
        // Devant les autres : la personne vient de la demander.
        self.demandes.insert(0, Demande { application, nom, permission, objet: borne(objet), vue_ms: maintenant.saturating_add(PROPOSEE_MS) });
        true
    }

    /// Personne n'a repondu a temps : refuse pour cette fois.
    pub fn sans_reponse(&mut self, application: u16, permission: Permission, maintenant: u64) {
        let attendue = self.demandes.iter().position(|d| d.application == application && d.permission == permission);
        // Plusieurs fils peuvent attendre la meme reponse : une seule question ignoree.
        let Some(i) = attendue else { return };
        self.demandes.remove(i);
        if let Some(d) = self.droit(application, permission) {
            d.ignorees = d.ignorees.saturating_add(1);
            d.repos_jusqu_a = maintenant.saturating_add(REPOS_MS);
        }
        self.note(application, permission, Evenement::SansReponse, "", maintenant);
    }

    /// La personne a choisi `objet` pour elle, sans rien lui accorder d'autre.
    pub fn choisi(&mut self, application: u16, permission: Permission, objet: &str, maintenant: u64) {
        self.note(application, permission, Evenement::Choisi, objet, maintenant);
    }

    /// La personne decide. Vrai : quelque chose est a enregistrer.
    pub fn decide(&mut self, application: u16, permission: Permission, permise: bool, maintenant: u64) -> bool {
        self.demandes.retain(|d| d.application != application || d.permission != permission);
        let Some(droit) = self.droit(application, permission) else { return false };
        let avant = droit.decision;
        let neuve = if permise { Decision::Permise } else { Decision::Refusee };
        *droit = Droit { decision: neuve, ..DROIT_NEUF };
        if avant == neuve { return false; }
        let evenement = match (avant, permise) {
            (_, true) => Evenement::Autorise,
            (Decision::Permise, false) => Evenement::Retire,
            _ => Evenement::Refuse,
        };
        self.note(application, permission, evenement, "", maintenant);
        true
    }

    /// Un fichier va s'executer sous le nom de cette application. La premiere fois,
    /// son editeur est retenu. D'un autre editeur, il n'herite de rien : ni des
    /// donnees (`garde` : elle en a encore, il ne s'ouvre donc pas), ni des reponses.
    pub fn reconnait(&mut self, application: u16, editeur: Editeur, garde: bool) -> Reconnue {
        let Some(a) = (application as usize).checked_sub(1).and_then(|i| self.applications.get_mut(i)) else { return Reconnue::Etrangere };
        match a.editeur {
            Some(e) if e == editeur => return Reconnue::Connue,
            Some(_) if garde => return Reconnue::Etrangere,
            Some(_) => (a.droits, a.muette) = ([DROIT_NEUF; PERMISSIONS.len()], false),
            None => {}
        }
        a.editeur = Some(editeur);
        Reconnue::Nouvelle
    }

    /// BOUCHAUD_CLE_RETIREE_V1 : le meme editeur, sous sa nouvelle cle. Donnees,
    /// reponses et reglages restent.
    pub fn change_de_cle(&mut self, application: u16, editeur: Editeur) {
        if let Some(a) = (application as usize).checked_sub(1).and_then(|i| self.applications.get_mut(i)) { a.editeur = Some(editeur); }
    }

    /// Celui que `reconnait` a retenu.
    pub fn editeur(&self, application: u16) -> Option<Editeur> {
        self.applications.get((application as usize).checked_sub(1)?)?.editeur
    }

    /// BOUCHAUD_AVIS_V1 : la personne ne veut plus de ses avis. Ce n'est pas une
    /// permission : prevenir ne donne acces a rien, et rien ne se demande.
    pub fn muette(&self, application: u16) -> bool {
        (application as usize).checked_sub(1).and_then(|i| self.applications.get(i)).is_some_and(|a| a.muette)
    }

    /// Vrai : quelque chose est a enregistrer.
    pub fn rend_muette(&mut self, application: u16, muette: bool) -> bool {
        let Some(a) = (application as usize).checked_sub(1).and_then(|i| self.applications.get_mut(i)) else { return false };
        core::mem::replace(&mut a.muette, muette) != muette
    }

    /// L'application est desinstallee : une autre du meme nom n'herite de rien.
    pub fn oublie(&mut self, nom: &str) -> bool {
        let Some(a) = self.applications.iter_mut().find(|a| a.nom == nom) else { return false };
        let change = a.muette || a.droits.iter().any(|d| d.decision != Decision::Demander);
        (a.droits, a.muette) = ([DROIT_NEUF; PERMISSIONS.len()], false);
        change
    }

    /// Desinstallee avec ses donnees : son nom redevient libre, pour tout editeur.
    pub fn desinstalle(&mut self, nom: &str) {
        self.oublie(nom);
        if let Some(a) = self.applications.iter_mut().find(|a| a.nom == nom) { a.editeur = None; }
        self.demandes.retain(|d| d.nom != nom);
    }

    /// La question a montrer. Une demande abandonnee (programme ferme) s'efface.
    pub fn question(&mut self, maintenant: u64) -> Option<&Demande> {
        self.demandes.retain(|d| maintenant < d.vue_ms.saturating_add(ABANDON_MS));
        self.demandes.first()
    }

    /// Ce que le disque garde : les reponses de la personne, et de qui venait
    /// chaque application. Un systeme plus ancien saute les lignes en `=`.
    pub fn exporte(&self) -> String {
        let mut t = format!("{ENTETE}\n");
        for a in self.applications.iter().filter(|a| a.droits[..EN_SIGNES].iter().any(|d| d.decision != Decision::Demander)) {
            for d in &a.droits[..EN_SIGNES] {
                t.push(match d.decision { Decision::Demander => '?', Decision::Permise => '+', Decision::Refusee => '-' });
            }
            t.push(' ');
            t.push_str(&a.nom);
            t.push('\n');
        }
        for a in &self.applications {
            if let Some(e) = &a.editeur { t.push_str(&format!("= {} {}\n", e.texte(), a.nom)); }
            if a.muette { t.push_str(&format!("= {MUETTE} {}\n", a.nom)); }
            for (p, d) in PERMISSIONS.iter().zip(&a.droits).skip(EN_SIGNES) {
                let signe = match d.decision { Decision::Demander => continue, Decision::Permise => '+', Decision::Refusee => '-' };
                t.push_str(&format!("= {}{signe} {}\n", p.cle(), a.nom));
            }
        }
        t
    }

    /// Une ligne mal formee n'accorde rien. Rend le nombre d'applications lues.
    pub fn importe(&mut self, texte: &str) -> usize {
        let mut lignes = texte.lines();
        if lignes.next() != Some(ENTETE) { return 0; }
        let mut lues = 0;
        for ligne in lignes {
            let Some((signes, nom)) = ligne.split_once(' ') else { continue };
            if signes == "=" {
                let Some((e, nom)) = nom.split_once(' ') else { continue };
                if nom.is_empty() || nom.len() > NOM_MAX || nom.chars().any(char::is_control) { continue; }
                let suivante = PERMISSIONS.into_iter().skip(EN_SIGNES).find_map(|p| Some((p, match e.strip_prefix(p.cle())? {
                    "+" => Decision::Permise, "-" => Decision::Refusee, _ => return None })));
                if let Some((p, decision)) = suivante {
                    let numero = self.numero(nom);
                    if let Some(d) = self.droit(numero, p).filter(|d| d.decision == Decision::Demander) { d.decision = decision; }
                    continue;
                }
                let editeur = Editeur::lit(e);
                if editeur.is_none() && e != MUETTE { continue; }
                // Celui du disque est le plus ancien connu : il l'emporte.
                let i = self.numero(nom) as usize - 1;
                match editeur { Some(e) => self.applications[i].editeur = Some(e), None => self.applications[i].muette = true }
                continue;
            }
            if signes.len() != 4 || nom.is_empty() || nom.len() > NOM_MAX || nom.chars().any(char::is_control)
                || !signes.bytes().all(|c| matches!(c, b'?' | b'+' | b'-'))
            { continue; }
            let numero = self.numero(nom);
            for (p, c) in PERMISSIONS.into_iter().zip(signes.bytes()) {
                if let Some(d) = self.droit(numero, p) {
                    // Une reponse donnee depuis le demarrage est plus recente que le disque.
                    if d.decision != Decision::Demander { continue; }
                    d.decision = match c { b'+' => Decision::Permise, b'-' => Decision::Refusee, _ => Decision::Demander };
                }
            }
            lues += 1;
        }
        lues
    }

    /// Une application installee doit figurer dans la liste avant sa premiere demande.
    pub fn applications(&self) -> impl Iterator<Item = (u16, &str)> {
        self.applications.iter().enumerate().map(|(i, a)| (i as u16 + 1, a.nom.as_str()))
    }

    pub fn journal(&self) -> impl DoubleEndedIterator<Item = &Ligne> { self.journal.iter() }

    /// `/proc/bouchaud/permissions`. `present` : l'application est installee ;
    /// `donnees` : les octets qu'elle a ranges chez elle.
    pub fn releve(&self, maintenant: u64, present: impl Fn(&str) -> Presence, donnees: impl Fn(&str) -> u64) -> String {
        let mut t = String::new();
        for (i, a) in self.applications.iter().enumerate() {
            let decide = a.muette || a.droits.iter().any(|d| d.decision != Decision::Demander);
            let octets = donnees(&a.nom);
            let presence = present(&a.nom);
            if !decide && octets == 0 && presence == Presence::Absente { continue; }
            t.push_str(&format!("application={}\t{}\t{}", i + 1, presence as u8, a.nom));
            let ecrit = |t: &mut String, droits: &[Droit]| for d in droits {
                let e = match d.decision { Decision::Demander => "demander", Decision::Permise => "permise", Decision::Refusee => "refusee" };
                t.push_str(&format!("\t{}\t{}", e, d.fois));
            };
            ecrit(&mut t, &a.droits[..EN_SIGNES]);
            let editeur = a.editeur.as_ref().map_or(String::from("-"), |e| e.texte().chars().take(20).collect());
            t.push_str(&format!("\t{}\t{}\t{}", octets, editeur, a.muette as u8));
            ecrit(&mut t, &a.droits[EN_SIGNES..]);
            t.push('\n');
        }
        for l in self.journal.iter().rev() {
            t.push_str(&format!("journal={}\t{}\t{}\t{}\t{}\t{}\n", maintenant.saturating_sub(l.quand_ms) / 1000,
                l.permission.cle(), l.evenement.cle(), l.fois, l.application, l.objet));
        }
        t
    }
}
