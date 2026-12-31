//! Le registre en texte : ce que `/proc/bouchaud/services` donne a Insights.
//!
//! Le noyau ecrit, l'application lit, et les deux moities sont ici : le format
//! ne peut pas diverger. Pur, teste sur l'hote (`tools/services/test_texte.rs`).
//!
//! ```text
//! systeme <TAB> 10 nombres
//! service <TAB> identifiant parent genre etat reprises relances erreurs transition raison <TAB> 15 mesures
//! fin
//! ```
//!
//! Une mesure absente est un tiret, jamais un zero.

use super::registre::{Entree, Etat, Genre, Id, Kpi};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

/// Ce qui concerne la machine entiere.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Systeme {
    pub maintenant_ns: u64,
    /// PID du navigateur, zero s'il est arrete.
    pub navigateur: u64,
    pub tas_utilise: u64,
    pub tas_total: u64,
    pub processus: u64,
    pub pci: u64,
    pub fichiers_ram: u64,
    pub touches_client: u64,
    pub touches_bureau: u64,
    pub plein_ecran: u64,
}

const ETATS: [Etat; 10] = [
    Etat::Inconnu, Etat::Demarrage, Etat::Actif, Etat::Repos, Etat::Attente,
    Etat::Degrade, Etat::Reprise, Etat::Arrete, Etat::Panne, Etat::Indisponible,
];
const GENRES: [Genre; 7] = [
    Genre::Noyau, Genre::Pilote, Genre::Protocole, Genre::Service, Genre::Processus, Genre::Etape, Genre::Groupe,
];

fn mesures(k: &Kpi) -> [Option<u64>; 15] {
    [
        k.cpu_pour_mille.map(u64::from), k.rss_octets, k.vss_octets, k.disque_lu, k.disque_ecrit,
        k.rx_octets, k.tx_octets, k.latence_us, k.latence_max_us, k.operations,
        k.pid.map(u64::from), k.instances.map(u64::from), k.fautes_nombre, k.fautes_total_us, k.fautes_pire_us,
    ]
}

/// Une tabulation dans un nom ou une raison decalerait toute la ligne.
fn champ(s: &mut String, id: &Id) {
    s.extend(id.texte().chars().map(|c| if c.is_control() { ' ' } else { c }));
    s.push('\t');
}

pub fn ecris(entrees: &[Entree], s: &Systeme) -> String {
    let mut o = String::with_capacity(entrees.len() * 128 + 256);
    let _ = writeln!(
        o, "systeme\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        s.maintenant_ns, s.navigateur, s.tas_utilise, s.tas_total, s.processus, s.pci, s.fichiers_ram,
        s.touches_client, s.touches_bureau, s.plein_ecran,
    );
    for e in entrees {
        o.push_str("service\t");
        champ(&mut o, &e.id);
        champ(&mut o, &e.parent);
        let _ = write!(
            o, "{}\t{}\t{}\t{}\t{}\t{}\t",
            e.genre as u8, e.etat as u8, e.reprises, e.redemarrages, e.erreurs, e.derniere_transition_ns,
        );
        champ(&mut o, &e.raison);
        for (i, m) in mesures(&e.kpi).iter().enumerate() {
            if i != 0 { o.push('\t'); }
            let _ = match m { Some(v) => write!(o, "{v}"), None => write!(o, "-") };
        }
        o.push('\n');
    }
    o.push_str("fin\n");
    o
}

/// `None` si le texte est coupe ou d'un autre format : rien n'est devine.
pub fn lis(texte: &str) -> Option<(Systeme, Vec<Entree>)> {
    let mut lignes = texte.lines();
    let mut tete = lignes.next()?.strip_prefix("systeme\t")?.split('\t').map(|n| n.parse::<u64>().ok());
    let mut n = || tete.next().flatten();
    let systeme = Systeme {
        maintenant_ns: n()?, navigateur: n()?, tas_utilise: n()?, tas_total: n()?, processus: n()?, pci: n()?,
        fichiers_ram: n()?, touches_client: n()?, touches_bureau: n()?, plein_ecran: n()?,
    };
    let mut entrees = Vec::new();
    for l in lignes {
        if l == "fin" { return Some((systeme, entrees)); }
        entrees.push(entree(l)?);
    }
    None
}

fn entree(ligne: &str) -> Option<Entree> {
    let mut c = ligne.strip_prefix("service\t")?.split('\t');
    let mut e = Entree::vide();
    e.id = Id::depuis(c.next()?);
    e.parent = Id::depuis(c.next()?);
    e.genre = *GENRES.get(c.next()?.parse::<usize>().ok()?)?;
    e.etat = *ETATS.get(c.next()?.parse::<usize>().ok()?)?;
    e.reprises = c.next()?.parse().ok()?;
    e.redemarrages = c.next()?.parse().ok()?;
    e.erreurs = c.next()?.parse().ok()?;
    e.derniere_transition_ns = c.next()?.parse().ok()?;
    e.raison = Id::depuis(c.next()?);
    let mut m = [None; 15];
    for place in &mut m {
        *place = match c.next()? { "-" => None, v => Some(v.parse::<u64>().ok()?) };
    }
    if c.next().is_some() { return None; }
    let petit = |v: Option<u64>| v.map(|v| v.min(u32::MAX as u64) as u32);
    let k = &mut e.kpi;
    k.cpu_pour_mille = petit(m[0]);
    [k.rss_octets, k.vss_octets, k.disque_lu, k.disque_ecrit, k.rx_octets] = [m[1], m[2], m[3], m[4], m[5]];
    [k.tx_octets, k.latence_us, k.latence_max_us, k.operations] = [m[6], m[7], m[8], m[9]];
    [k.pid, k.instances] = [petit(m[10]), petit(m[11])];
    [k.fautes_nombre, k.fautes_total_us, k.fautes_pire_us] = [m[12], m[13], m[14]];
    Some(e)
}
