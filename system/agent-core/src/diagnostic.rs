//! BOUCHAUD_DIAGNOSTIC_V1 -- la machine expliquee avec des mots, et la veille
//! qui previent avant la panne.
//!
//! Des regles ecrites, pas une devinette : chaque phrase s'appuie sur une mesure
//! citee, et une mesure absente ne produit aucune phrase. Pur : l'appelant
//! releve, ce module juge.
use alloc::{format, string::{String, ToString}, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gravite { Grave, Attention, Bien }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sujet { Processeur, Memoire, Chaleur, Graphique, Disque, Reseau, Systeme, Permissions, Applications, Materiel }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Constat { pub gravite: Gravite, pub sujet: Sujet, pub dit: String, pub conseil: String }

/// Un releve. `None` : non mesure.
#[derive(Clone, Debug, Default)]
pub struct Machine {
    pub coeurs: u32,
    pub cpu_pct: Option<u32>,
    /// Les programmes et leur part d'UN coeur, en pour cent (200 : deux coeurs).
    pub programmes: Vec<(String, u32)>,
    pub ram_utilisee_mo: u64,
    pub ram_totale_mo: u64,
    pub cpu_c: Option<u32>,
    pub gpu_c: Option<u32>,
    pub gpu_pct: Option<u32>,
    pub puissance_w: Option<u32>,
    /// La puce dit elle-meme se retenir, faute de puissance ou parce qu'elle est
    /// trop chaude. Sa puissance instantanee depasse souvent sa limite durable :
    /// les comparer ferait croire a un ralentissement qui n'existe pas.
    pub retenue_puissance: bool,
    pub retenue_chaleur: bool,
    pub ecran_hz: Option<u32>,
    pub images_par_s: Option<u32>,
    /// (occupes, total), en octets, du volume personnel.
    pub disque: Option<(u64, u64)>,
    pub reseau_present: bool,
    pub reseau_adresse: bool,
    pub mise_a_jour_saine: Option<bool>,
    /// (application, ce qui lui est refuse), le plus recent d'abord.
    pub refus: Vec<(String, String)>,
    /// (application, cause, il y a combien de secondes) : celles qui se sont
    /// arretees toutes seules depuis un jour, la plus recente d'abord.
    pub incidents: Vec<(String, String, i64)>,
    /// Les composants releves sur le bus (`materiel`).
    pub pieces: Vec<crate::materiel::Piece>,
}

const CPU_CHAUD: u32 = 88;
const CPU_BRULANT: u32 = 95;
const GPU_CHAUD: u32 = 88;

fn part(a: u64, b: u64) -> u64 { if b == 0 { 0 } else { a.saturating_mul(100) / b } }

fn go(mo: u64) -> String { format!("{},{} Go", mo / 1024, mo % 1024 * 10 / 1024) }

/// Le dernier morceau du chemin : ce que la personne reconnait.
fn court(nom: &str) -> &str { nom.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or(nom) }

/// Tous les constats, les plus graves d'abord.
pub fn examine(m: &Machine) -> Vec<Constat> {
    let mut c = Vec::new();
    let mut dit = |gravite, sujet, dit: String, conseil: &str| c.push(Constat { gravite, sujet, dit, conseil: conseil.to_string() });
    use Gravite::*;

    if let Some(pct) = m.cpu_pct {
        // Le fond d'ecran anime travaille sans cesse : c'est son metier.
        let premier = m.programmes.iter().filter(|p| court(&p.0) != "frame-fond").max_by_key(|p| p.1).filter(|p| p.1 >= 50);
        let qui = premier.map_or(String::new(), |(nom, part)| {
            let coeurs = part / 100;
            if coeurs >= 2 { format!(" Le plus gourmand : {}, qui occupe {} cœurs.", court(nom), coeurs) }
            else { format!(" Le plus gourmand : {}, {} % d'un cœur.", court(nom), part) }
        });
        match pct {
            90.. => dit(Grave, Sujet::Processeur, format!("Le processeur est saturé : {pct} %.{qui}"),
                "Si ce programme ne sert plus, arrêtez-le dans l'application Tâches."),
            60.. => dit(Attention, Sujet::Processeur, format!("Le processeur travaille beaucoup : {pct} %.{qui}"), "C'est normal pendant une compilation ou un jeu."),
            _ if premier.is_some_and(|p| p.1 >= 95) => dit(Attention, Sujet::Processeur, format!("Le processeur a de la marge ({pct} %), mais un programme en occupe un cœur entier.{qui}"),
                "S'il ne fait rien d'utile, il est peut-être bloqué."),
            _ => dit(Bien, Sujet::Processeur, format!("Le processeur est tranquille : {pct} % sur {} cœurs.", m.coeurs), ""),
        }
    }
    if m.ram_totale_mo != 0 {
        let pct = part(m.ram_utilisee_mo, m.ram_totale_mo);
        let texte = format!("{} utilisés sur {} ({pct} %)", go(m.ram_utilisee_mo), go(m.ram_totale_mo));
        match pct {
            92.. => dit(Grave, Sujet::Memoire, format!("La mémoire est presque pleine : {texte}."), "Fermez des onglets ou une application avant que le système n'en ferme une."),
            80.. => dit(Attention, Sujet::Memoire, format!("La mémoire se remplit : {texte}."), "Fermez ce qui ne sert plus."),
            _ => dit(Bien, Sujet::Memoire, format!("La mémoire a de la place : {texte}."), ""),
        }
    }
    if let Some(t) = m.cpu_c {
        let consomme = m.puissance_w.map_or(String::new(), |p| format!(" ({p} W)"));
        let watts = if m.retenue_chaleur { " La puce se ralentit pour ne pas chauffer davantage.".into() }
            else if m.retenue_puissance { format!(" La puce travaille au maximum de la puissance permise{consomme}.") }
            else { String::new() };
        if t >= CPU_BRULANT { dit(Grave, Sujet::Chaleur, format!("Le processeur est brûlant : {t} °C.{watts}"), "Dégagez les aérations et fermez le programme le plus gourmand."); }
        else if t >= CPU_CHAUD { dit(Attention, Sujet::Chaleur, format!("Le processeur chauffe : {t} °C.{watts}"), "C'est supportable un moment ; vérifiez que l'air circule."); }
        else { dit(Bien, Sujet::Chaleur, format!("La température est bonne : {t} °C.{watts}"), ""); }
    }
    if let Some(p) = m.gpu_pct {
        let chaud = m.gpu_c.is_some_and(|t| t >= GPU_CHAUD);
        let t = m.gpu_c.map_or(String::new(), |t| format!(", {t} °C"));
        let lent = m.images_par_s.zip(m.ecran_hz).filter(|(i, h)| *h >= 30 && p >= 90 && i * 100 < h * 80);
        if let Some((i, h)) = lent { dit(Attention, Sujet::Graphique, format!("La carte graphique est à fond ({p} %{t}) et ne suit plus l'écran : {i} images par seconde sur {h}."), "Fermez un jeu ou une vidéo, ou réduisez leur taille."); }
        else if chaud { dit(Attention, Sujet::Graphique, format!("La carte graphique chauffe : {p} %{t}."), "Vérifiez que l'air circule."); }
        else { dit(Bien, Sujet::Graphique, format!("La carte graphique est à l'aise : {p} %{t}."), ""); }
    }
    if let Some((occupes, total)) = m.disque.filter(|d| d.1 != 0) {
        let pct = part(occupes, total);
        let libres = go(total.saturating_sub(occupes) >> 20);
        match pct {
            95.. => dit(Grave, Sujet::Disque, format!("Le disque est presque plein : il reste {libres}."), "Supprimez ou déplacez des fichiers : un enregistrement pourrait échouer."),
            85.. => dit(Attention, Sujet::Disque, format!("Le disque se remplit : il reste {libres} ({pct} % occupés)."), "Pensez à faire de la place."),
            _ => dit(Bien, Sujet::Disque, format!("Le disque a de la place : {libres} libres."), ""),
        }
    }
    if m.reseau_present {
        if m.reseau_adresse { dit(Bien, Sujet::Reseau, "Le réseau est connecté.".into(), ""); }
        else { dit(Attention, Sujet::Reseau, "La carte réseau est là, mais aucune adresse n'a été obtenue.".into(), "Vérifiez le câble ou la box, puis tapez « dhcp » au terminal."); }
    }
    if m.mise_a_jour_saine == Some(false) {
        dit(Attention, Sujet::Systeme, "Cette version du système n'a pas encore été confirmée saine.".into(), "Sans confirmation, la version précédente reviendra au prochain démarrage.");
    }
    if let Some((appli, quoi)) = m.refus.first() {
        let autres = match m.refus.len() { 1 => String::new(), n => format!(" ({} refus au total)", n) };
        dit(Attention, Sujet::Permissions, format!("{appli} a été empêché d'accéder {quoi}{autres}."), "Si ce n'était pas voulu, permettez-le dans l'application Permissions.");
    }
    if let Some((appli, cause, age)) = m.incidents.iter().find(|i| i.1 != crate::incident::DEMANDEE) {
        let autres = match m.incidents.iter().filter(|i| i.0 == *appli && i.1 != crate::incident::DEMANDEE).count() { 1 => String::new(), n => format!(" C'est arrivé {n} fois depuis un jour.") };
        let quand = crate::incident::il_y_a(*age);
        if cause == crate::incident::DU_SYSTEME {
            dit(Attention, Sujet::Applications, format!("{appli} a eu une erreur {quand}, et s'est relancé tout seul.{autres}"),
                "Rien à faire ; si cela recommence, « diagnostic incidents », au terminal, donne de quoi réparer.");
        } else {
            dit(Attention, Sujet::Applications, format!("{appli} s'est arrêtée toute seule {quand} : {cause}.{autres}"),
                "Rouvrez-la ; si cela recommence, « diagnostic incidents », au terminal, donne de quoi la réparer.");
        }
    }
    for (manque, conseil) in crate::materiel::manques(&m.pieces) { dit(Attention, Sujet::Materiel, manque, conseil); }
    c.sort_by_key(|c| c.gravite);
    c
}

/// L'application ou la personne regle ce constat.
fn remede(c: &Constat) -> &'static str {
    match c.sujet {
        _ if c.gravite == Gravite::Bien => "",
        Sujet::Processeur | Sujet::Memoire => "Tâches",
        Sujet::Disque => "Stockage",
        Sujet::Permissions => "Permissions",
        _ => "",
    }
}

/// Les memes constats pour une application, une ligne chacun, champs separes par
/// des tabulations :
///   constat=GRAVITE phrase conseil application
///   composant=GRAVITE phrase conseil
///   incident=application cause quand
pub fn releve(m: &Machine) -> String {
    // Un nom de programme peut contenir n'importe quoi.
    let net = |s: &str| s.replace(|c: char| c.is_control(), " ");
    let mut t = String::new();
    for c in examine(m).iter().filter(|c| c.sujet != Sujet::Materiel) {
        let g = match c.gravite { Gravite::Grave => "grave", Gravite::Attention => "attention", Gravite::Bien => "bien" };
        t.push_str(&format!("constat={g}\t{}\t{}\t{}\n", net(&c.dit), net(&c.conseil), remede(c)));
    }
    for (pilote, dit, conseil) in crate::materiel::etats(&m.pieces) {
        use crate::materiel::Pilote::*;
        let g = match pilote { Aucun => "attention", JamaisEssaye => "inconnu", Oui => "bien" };
        t.push_str(&format!("composant={g}\t{}\t{conseil}\n", net(&dit)));
    }
    for (application, cause, age) in &m.incidents {
        t.push_str(&format!("incident={}\t{}\t{}\n", net(application), net(cause), crate::incident::il_y_a(*age)));
    }
    t
}

/// Ce que la question demande : tout, la lenteur, ou la chaleur.
pub fn concerne(theme: &str, sujet: Sujet) -> bool {
    use Sujet::*;
    match theme {
        "lenteur" => matches!(sujet, Processeur | Memoire | Graphique | Chaleur),
        "chaleur" => matches!(sujet, Chaleur | Processeur | Graphique),
        _ => true,
    }
}

/// Le texte rendu au terminal.
pub fn raconte(m: &Machine, theme: &str) -> String {
    let constats: Vec<Constat> = examine(m).into_iter().filter(|c| concerne(theme, c.sujet)).collect();
    if constats.is_empty() { return "Aucune mesure n'est encore disponible. Réessayez dans quelques secondes.".into(); }
    let soucis = constats.iter().filter(|c| c.gravite != Gravite::Bien).count();
    let mut t = String::from(match (theme, soucis) {
        ("lenteur", 0) => "Rien ne ralentit la machine en ce moment.",
        ("chaleur", 0) => "La machine ne chauffe pas anormalement.",
        (_, 0) => "Tout va bien.",
        ("lenteur", _) => "Voici ce qui peut la ralentir :",
        ("chaleur", _) => "Voici d'où vient la chaleur :",
        (_, 1) => "Un point mérite votre attention :",
        _ => "Plusieurs points méritent votre attention :",
    });
    for c in &constats {
        t.push_str(match c.gravite { Gravite::Grave => "\n  !! ", Gravite::Attention => "\n  !  ", Gravite::Bien => "\n  ok " });
        t.push_str(&c.dit);
        if !c.conseil.is_empty() { t.push_str("\n     -> "); t.push_str(&c.conseil); }
    }
    if m.cpu_c.is_none() && theme != "lenteur" { t.push_str("\n  --  La température n'est pas mesurable sur cette machine."); }
    t
}

// --- La veille ------------------------------------------------------------------

/// Ce que la veille surveille : combien de temps le probleme doit durer.
const VEILLES: [(Sujet, u64); 4] = [(Sujet::Chaleur, 20_000), (Sujet::Memoire, 10_000), (Sujet::Disque, 5_000), (Sujet::Reseau, 20_000)];
/// Un meme probleme n'est redit qu'apres ce calme.
const CALME_MS: u64 = 600_000;

#[derive(Clone, Copy, Default)]
struct Suivi { depuis: Option<u64>, dite: bool, calme_depuis: Option<u64> }

/// Previent UNE fois d'un probleme qui dure, puis se tait jusqu'a ce qu'il ait
/// disparu assez longtemps. Une alerte qui se repete finit par ne plus etre lue.
#[derive(Default)]
pub struct Veille { suivis: [Suivi; VEILLES.len()], reseau_vu: bool }

impl Veille {
    pub const fn neuve() -> Self {
        Self { suivis: [Suivi { depuis: None, dite: false, calme_depuis: None }; VEILLES.len()], reseau_vu: false }
    }

    pub fn observe(&mut self, m: &Machine, maintenant: u64) -> Option<Constat> {
        self.reseau_vu |= m.reseau_adresse;
        let constats = examine(m);
        for (suivi, (sujet, duree)) in self.suivis.iter_mut().zip(VEILLES) {
            let probleme = constats.iter().find(|c| c.sujet == sujet && match sujet {
                // Jamais connecte n'est pas une panne ; l'avoir ete et ne plus l'etre, si.
                Sujet::Reseau => self.reseau_vu && c.gravite != Gravite::Bien,
                _ => c.gravite == Gravite::Grave,
            });
            let Some(c) = probleme else {
                suivi.depuis = None;
                let calme = *suivi.calme_depuis.get_or_insert(maintenant);
                if maintenant.saturating_sub(calme) >= CALME_MS { suivi.dite = false; }
                continue;
            };
            suivi.calme_depuis = None;
            let depuis = *suivi.depuis.get_or_insert(maintenant);
            if !suivi.dite && maintenant.saturating_sub(depuis) >= duree {
                suivi.dite = true;
                return Some(c.clone());
            }
        }
        None
    }
}

/// Titre court d'une notification.
pub fn titre(sujet: Sujet) -> &'static str {
    match sujet {
        Sujet::Processeur => "Processeur saturé",
        Sujet::Memoire => "Mémoire presque pleine",
        Sujet::Chaleur => "La machine chauffe trop",
        Sujet::Graphique => "Carte graphique saturée",
        Sujet::Disque => "Disque presque plein",
        Sujet::Reseau => "Réseau perdu",
        Sujet::Systeme => "Système",
        Sujet::Permissions => "Accès refusé",
        Sujet::Applications => "Application arrêtée",
        Sujet::Materiel => "Composant sans pilote",
    }
}

/// « Nous sommes le vendredi 25 décembre 2026, il est 03:41. » `s` : secondes
/// locales depuis 1970.
pub fn date_en_francais(s: i64) -> String {
    const JOURS: [&str; 7] = ["jeudi", "vendredi", "samedi", "dimanche", "lundi", "mardi", "mercredi"];
    const MOIS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre",
        "novembre", "décembre"];
    let (jours, r) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    let mut reste = jours;
    let mut annee = 1970;
    let bissextile = |a: i64| a % 4 == 0 && (a % 100 != 0 || a % 400 == 0);
    loop {
        let n = if bissextile(annee) { 366 } else { 365 };
        if (0..n).contains(&reste) { break; }
        if reste < 0 { annee -= 1; reste += if bissextile(annee) { 366 } else { 365 }; } else { reste -= n; annee += 1; }
    }
    let mut mois = 0;
    loop {
        let n = match mois { 1 => 28 + bissextile(annee) as i64, 3 | 5 | 8 | 10 => 30, _ => 31 };
        if reste < n { break; }
        reste -= n;
        mois += 1;
    }
    let quantieme = if reste == 0 { String::from("1er") } else { format!("{}", reste + 1) };
    format!("Nous sommes le {} {} {} {}, il est {:02}:{:02}.", JOURS[jours.rem_euclid(7) as usize], quantieme, MOIS[mois], annee, r / 3600, r / 60 % 60)
}
