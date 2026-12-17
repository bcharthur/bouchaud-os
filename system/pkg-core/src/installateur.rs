//! Installation TRANSACTIONNELLE, desinstallation et reprise, au-dessus d'un
//! `Stockage` abstrait (le vrai systeme de fichiers en anneau 3, une memoire
//! avec pannes injectees dans les tests).
//!
//! # La transaction
//!
//!   racine/.tmp/<id>/      1. tout est ecrit ici d'abord (charge + `.manifeste`
//!                             + `.signature`), puis synchronise ;
//!   racine/.old/<id>/      2. l'ancienne version, s'il y en a une, y est deplacee ;
//!   racine/<id>/           3. la nouvelle y est deplacee (un renommage) ;
//!   etat (renommage de       4. POINT DE VALIDATION : l'etat est ecrit a cote puis
//!   etat.tmp)                   renomme par-dessus l'ancien ;
//!   racine/.old            5. nettoyage.
//!
//! Un arret n'importe ou laisse l'etat ancien OU le nouveau, jamais un melange :
//! `recupere` -- appelee avant toute operation -- relit l'etat (qui fait foi),
//! efface `.tmp`, restaure `.old` quand la nouvelle version n'a pas ete
//! validee, et supprime tout dossier que l'etat ne connait pas. Le test
//! `panne_a_chaque_operation` rejoue l'installation en coupant apres CHAQUE
//! operation de stockage.
use crate::charge;
use crate::depot::{plan_desinstallation, Erreur};
use crate::etat::Etat;
use crate::manifeste::{Paquet, Refus};
use crate::paquet;
use crate::CleDeConfiance;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Espace que les applications installees peuvent occuper (de la zone
/// persistante, qui porte aussi les donnees de l'utilisateur).
pub const QUOTA_OCTETS: u64 = 48 * 1024 * 1024;

pub trait Stockage {
    /// Ecrit un fichier (parents crees).
    fn ecrit(&mut self, chemin: &str, octets: &[u8], executable: bool) -> Result<(), ()>;
    fn lit(&self, chemin: &str) -> Option<Vec<u8>>;
    /// Renomme un fichier (ecrase l'existant) ou un dossier (refuse si la destination existe).
    fn renomme(&mut self, de: &str, vers: &str) -> Result<(), ()>;
    /// Supprime un fichier ou un arbre ; reussit s'il n'existe pas.
    fn supprime(&mut self, chemin: &str) -> Result<(), ()>;
    fn existe(&self, chemin: &str) -> bool;
    /// Noms (sans chemin) des entrees directes d'un dossier.
    fn liste(&self, dossier: &str) -> Vec<String>;
    /// Rend durable tout ce qui a ete ecrit.
    fn synchronise(&mut self) -> Result<(), ()>;
}

#[derive(Clone, Copy)]
pub struct Emplacements<'a> {
    /// Ex. `/persist/apps`.
    pub racine: &'a str,
    /// Ex. `/persist/.bouchaud/paquets`.
    pub etat: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Echec {
    /// Pas assez de place dans le quota des applications (`QUOTA_OCTETS`).
    Espace { requis: u64, libre: u64 },
    Paquet(Refus),
    Charge(&'static str),
    Plan(Erreur),
    Stockage(&'static str),
}

impl From<Erreur> for Echec {
    fn from(e: Erreur) -> Self { Echec::Plan(e) }
}

fn s<T>(r: Result<T, ()>, quoi: &'static str) -> Result<T, Echec> {
    r.map_err(|_| Echec::Stockage(quoi))
}

/// Lit l'etat. Absent = vide ; illisible = erreur (on n'ecrase jamais ce qu'on ne comprend pas).
pub fn lit_etat<S: Stockage>(st: &S, e: &Emplacements) -> Result<Etat, Echec> {
    match st.lit(e.etat) {
        None => Ok(Etat::default()),
        Some(b) => core::str::from_utf8(&b).ok().and_then(Etat::analyse).ok_or(Echec::Stockage("etat illisible")),
    }
}

fn ecrit_etat<S: Stockage>(st: &mut S, e: &Emplacements, etat: &Etat) -> Result<(), Echec> {
    let tmp = format!("{}.tmp", e.etat);
    s(st.ecrit(&tmp, etat.serialise().as_bytes(), false), "ecriture de l'etat")?;
    s(st.synchronise(), "synchronisation")?;
    s(st.renomme(&tmp, e.etat), "validation de l'etat")?;
    s(st.synchronise(), "synchronisation")
}

/// Ramene la racine a ce que l'etat dit (voir l'en-tete).
pub fn recupere<S: Stockage>(st: &mut S, e: &Emplacements) -> Result<(), Echec> {
    let etat = lit_etat(st, e)?;
    let (tmp, old) = (format!("{}/.tmp", e.racine), format!("{}/.old", e.racine));
    s(st.supprime(&tmp), "nettoyage")?;
    s(st.supprime(&format!("{}.tmp", e.etat)), "nettoyage")?;
    for nom in st.liste(e.racine) {
        if nom == ".tmp" || nom == ".old" { continue; }
        let dir = format!("{}/{}", e.racine, nom);
        let valide = st.lit(&format!("{dir}/.manifeste")).and_then(|m| crate::manifeste::analyse(&m).ok())
            .map_or(false, |p| p.id == nom && etat.get(&nom).map_or(false, |i| i.version == p.version));
        if valide { continue; }
        s(st.supprime(&dir), "retrait d'un dossier non valide")?;
    }
    for nom in st.liste(&old) {
        let (dir, ancien) = (format!("{}/{}", e.racine, nom), format!("{old}/{nom}"));
        if !st.existe(&dir) && etat.get(&nom).is_some() {
            s(st.renomme(&ancien, &dir), "restauration de l'ancienne version")?;
        }
    }
    s(st.supprime(&old), "nettoyage")?;
    s(st.synchronise(), "synchronisation")
}

/// Installe (ou met a jour) le paquet `octets`. Rend le paquet installe.
pub fn installe<S: Stockage>(st: &mut S, e: &Emplacements, octets: &[u8], cles: &[CleDeConfiance]) -> Result<Paquet, Echec> {
    recupere(st, e)?;
    let ouvert = paquet::ouvre(octets, cles).map_err(Echec::Paquet)?;
    let p = &ouvert.paquet;
    let entrees = charge::analyse(ouvert.charge, p.taille).map_err(Echec::Charge)?;
    for (nom, ce) in [("icone", &p.icone), ("lance", &p.lance)] {
        if let Some(c) = ce {
            let e = entrees.iter().find(|x| &x.chemin == c).ok_or(Echec::Charge(nom))?;
            if nom == "lance" && !e.executable { return Err(Echec::Charge("lance n'est pas executable")); }
        }
    }
    let mut etat = lit_etat(st, e)?;
    if let Some(i) = etat.get(&p.id) {
        if p.version < i.version { return Err(Erreur::Retour(p.id.clone()).into()); }
        if p.version == i.version { return Err(Erreur::DejaAJour(p.id.clone()).into()); }
    }
    let requis = p.taille.saturating_sub(etat.get(&p.id).map_or(0, |i| i.taille));
    let libre = QUOTA_OCTETS.saturating_sub(etat.taille_totale());
    if requis > libre { return Err(Echec::Espace { requis, libre }); }
    for d in &p.dependances {
        let ok = etat.get(&d.id).map_or(false, |i| d.minimum.as_ref().map_or(true, |m| i.version >= *m));
        if !ok { return Err(Erreur::Absent(d.id.clone()).into()); }
    }
    let (dir, tmp, old) = (format!("{}/{}", e.racine, p.id), format!("{}/.tmp/{}", e.racine, p.id), format!("{}/.old/{}", e.racine, p.id));
    s(st.supprime(&tmp), "nettoyage")?;
    for x in &entrees {
        s(st.ecrit(&format!("{tmp}/{}", x.chemin), x.contenu, x.executable), "ecriture de la charge")?;
    }
    s(st.ecrit(&format!("{tmp}/.manifeste"), ouvert.manifeste, false), "ecriture du manifeste")?;
    s(st.ecrit(&format!("{tmp}/.signature"), ouvert.signature, false), "ecriture de la signature")?;
    s(st.synchronise(), "synchronisation")?;
    if st.existe(&dir) {
        s(st.supprime(&old), "nettoyage")?;
        s(st.renomme(&dir, &old), "mise de cote de l'ancienne version")?;
    }
    s(st.renomme(&tmp, &dir), "mise en place")?;
    etat.ajoute(p, true);
    ecrit_etat(st, e, &etat)?;
    s(st.supprime(&format!("{}/.old", e.racine)), "nettoyage")?;
    s(st.synchronise(), "synchronisation")?;
    Ok(ouvert.paquet)
}

/// Desinstalle `id` et les dependances automatiques devenues orphelines.
/// L'etat est valide D'ABORD : un arret ensuite laisse des dossiers que
/// `recupere` supprime.
pub fn retire<S: Stockage>(st: &mut S, e: &Emplacements, id: &str) -> Result<Vec<String>, Echec> {
    recupere(st, e)?;
    let mut etat = lit_etat(st, e)?;
    let ids = plan_desinstallation(&etat, id)?;
    for i in &ids { etat.retire(i); }
    ecrit_etat(st, e, &etat)?;
    for i in &ids { s(st.supprime(&format!("{}/{}", e.racine, i)), "suppression")?; }
    s(st.synchronise(), "synchronisation")?;
    Ok(ids)
}

/// Chemin absolu de l'executable d'un paquet installe, s'il en a un.
pub fn chemin_lancement<S: Stockage>(st: &S, e: &Emplacements, id: &str) -> Option<String> {
    let m = st.lit(&format!("{}/{}/.manifeste", e.racine, id))?;
    let p = crate::manifeste::analyse(&m).ok()?;
    Some(format!("{}/{}/{}", e.racine, id, p.lance?))
}
