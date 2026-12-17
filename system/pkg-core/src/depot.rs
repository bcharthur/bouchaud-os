//! Depot (manifestes DEJA verifies) : recherche, statut, plans d'installation,
//! de desinstallation et de mise a jour. Aucune E/S : un plan est une liste
//! d'ids ordonnee, que l'installateur execute.
use crate::etat::Etat;
use crate::manifeste::Paquet;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Erreur {
    Inconnu(String),
    /// Dependance absente du depot et non installee.
    Absent(String),
    /// Une version trop ancienne est la seule disponible.
    VersionInsuffisante(String),
    Cycle(String),
    /// Le depot propose plus ancien que ce qui est installe : refuse (anti-retour).
    Retour(String),
    DejaAJour(String),
    /// Desinstallation refusee : ces paquets installes en dependent.
    Requis(Vec<String>),
    NonInstalle(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Statut {
    NonInstalle,
    Installe,
    MiseAJourDisponible,
}

#[derive(Default)]
pub struct Depot {
    paquets: Vec<Paquet>,
}

impl Depot {
    /// Ajoute un manifeste verifie ; garde seulement la plus haute version d'un id.
    pub fn ajoute(&mut self, p: Paquet) {
        match self.paquets.iter().position(|q| q.id == p.id) {
            Some(i) if self.paquets[i].version >= p.version => {}
            Some(i) => self.paquets[i] = p,
            None => self.paquets.push(p),
        }
    }
    pub fn get(&self, id: &str) -> Option<&Paquet> {
        self.paquets.iter().find(|p| p.id == id)
    }
    pub fn tous(&self) -> &[Paquet] {
        &self.paquets
    }

    /// Recherche insensible a la casse (ASCII) sur l'id et le nom : les
    /// correspondances en DEBUT de mot passent avant les autres, puis ordre alphabetique.
    pub fn cherche(&self, requete: &str) -> Vec<&Paquet> {
        let q = requete.trim().to_ascii_lowercase();
        let mut r: Vec<(u8, &Paquet)> = self.paquets.iter().filter_map(|p| {
            let (id, nom) = (p.id.to_ascii_lowercase(), p.nom.to_ascii_lowercase());
            if q.is_empty() { Some((1, p)) }
            else if id.starts_with(&q) || nom.starts_with(&q) { Some((0, p)) }
            else if id.contains(&q) || nom.contains(&q) { Some((1, p)) }
            else { None }
        }).collect();
        r.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        r.into_iter().map(|x| x.1).collect()
    }

    pub fn statut(&self, etat: &Etat, id: &str) -> Statut {
        match (etat.get(id), self.get(id)) {
            (None, _) => Statut::NonInstalle,
            (Some(i), Some(p)) if p.version > i.version => Statut::MiseAJourDisponible,
            _ => Statut::Installe,
        }
    }

    /// `(id, installee, disponible)` pour chaque mise a jour possible.
    pub fn mises_a_jour(&self, etat: &Etat) -> Vec<(String, String, String)> {
        etat.tous().iter().filter_map(|i| {
            let p = self.get(&i.id)?;
            (p.version > i.version).then(|| (i.id.clone(), i.version_texte.clone(), p.version_texte.clone()))
        }).collect()
    }

    /// Ids a installer, DEPENDANCES D'ABORD, la cible en dernier. Installer
    /// un paquet installe plus ancien = le mettre a jour.
    pub fn plan_installation(&self, etat: &Etat, id: &str) -> Result<Vec<String>, Erreur> {
        let cible = self.get(id).ok_or_else(|| Erreur::Inconnu(id.to_string()))?;
        if let Some(i) = etat.get(id) {
            if cible.version < i.version { return Err(Erreur::Retour(id.to_string())); }
            if cible.version == i.version { return Err(Erreur::DejaAJour(id.to_string())); }
        }
        let mut plan = Vec::new();
        let mut en_cours = Vec::new();
        self.visite(etat, cible, &mut plan, &mut en_cours)?;
        Ok(plan)
    }

    fn visite(&self, etat: &Etat, p: &Paquet, plan: &mut Vec<String>, en_cours: &mut Vec<String>) -> Result<(), Erreur> {
        if plan.contains(&p.id) { return Ok(()); }
        if en_cours.contains(&p.id) { return Err(Erreur::Cycle(p.id.clone())); }
        en_cours.push(p.id.clone());
        for d in &p.dependances {
            let satisfaite = etat.get(&d.id).map_or(false, |i| d.minimum.as_ref().map_or(true, |m| i.version >= *m));
            if satisfaite { continue; }
            let dp = self.get(&d.id).ok_or_else(|| Erreur::Absent(d.id.clone()))?;
            if d.minimum.as_ref().map_or(false, |m| dp.version < *m) {
                return Err(Erreur::VersionInsuffisante(d.id.clone()));
            }
            self.visite(etat, dp, plan, en_cours)?;
        }
        en_cours.pop();
        plan.push(p.id.clone());
        Ok(())
    }
}

/// Ids a retirer pour desinstaller `id` : lui, puis les dependances tirees
/// AUTOMATIQUEMENT que plus rien d'installe ne requiert. Refuse si un autre
/// paquet installe en depend encore.
pub fn plan_desinstallation(etat: &Etat, id: &str) -> Result<Vec<String>, Erreur> {
    etat.get(id).ok_or_else(|| Erreur::NonInstalle(id.to_string()))?;
    let requis_par: Vec<String> = etat.tous().iter()
        .filter(|i| i.id != id && i.dependances.iter().any(|d| d == id)).map(|i| i.id.clone()).collect();
    if !requis_par.is_empty() { return Err(Erreur::Requis(requis_par)); }
    let mut retires = alloc::vec![id.to_string()];
    // Point fixe : un orphelin automatique en libere d'autres.
    loop {
        let suivant = etat.tous().iter().find(|i| {
            !i.explicite && !retires.contains(&i.id)
                && etat.tous().iter().any(|r| retires.contains(&r.id) && r.dependances.contains(&i.id))
                && !etat.tous().iter().any(|a| !retires.contains(&a.id) && a.dependances.contains(&i.id))
        });
        match suivant { Some(i) => retires.push(i.id.clone()), None => break }
    }
    Ok(retires)
}
