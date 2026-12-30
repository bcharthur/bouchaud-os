//! Dossiers et fichiers, sans chemin : on ouvre un NOM dans un dossier qu'on
//! detient. Rien a remonter, rien a detourner.

use crate::abi::{numbers as nr, types::Rights};
use crate::capacite::{appel, Capability, Error, Result};

const LECTURE: u64 = 1;
const ECRITURE: u64 = 2;
const CREE: u64 = 4;
const NEUF: u64 = 8;
const SOUS_DOSSIER: u64 = 32;

pub struct Folder(Capability);
pub struct File(Capability);

/// UN fichier que la personne a choisi dans le panneau du bureau. Le choisir est
/// l'accord : ni annonce au manifeste, ni question, et rien d'autre n'est ouvert.
///
/// Les trois facons d'en obtenir un ATTENDENT la personne : dans une
/// [`crate::Task`]. `None` : elle a renonce. [`Error::Delai`] : la fenetre de
/// l'application n'est pas au premier plan, ou un autre panneau est ouvert.
pub struct Document {
    dossier: Folder,
    nom: String,
}

impl Document {
    /// Un fichier a lire.
    pub fn ouvre() -> Result<Option<Document>> { Document::demande(1, "") }
    /// Un fichier a lire et modifier.
    pub fn modifie() -> Result<Option<Document>> { Document::demande(2, "") }
    /// Un fichier a ecrire ; la personne garde ou change ce nom. S'il est pris,
    /// elle a accepte de le remplacer.
    pub fn enregistre(nom: &str) -> Result<Option<Document>> { Document::demande(3, nom) }

    fn demande(genre: u64, propose: &str) -> Result<Option<Document>> {
        let mut nom = [0u8; 256];
        // SAFETY : `propose` et `nom` vivent pendant l'appel, qui ecrit au plus 256 octets.
        let r = unsafe { appel(nr::ACCES_CHOISIT, [genre, propose.as_ptr() as u64, propose.len() as u64,
            nom.as_mut_ptr() as u64, nom.len() as u64, 0]) };
        match r {
            Ok(id) => {
                let n = nom.iter().position(|&o| o == 0).ok_or(Error::Invalide)?;
                Ok(Some(Document { dossier: Folder(Capability::depuis(id)), nom: String::from_utf8_lossy(&nom[..n]).into_owned() }))
            }
            Err(Error::Annule) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn nom(&self) -> &str { &self.nom }
    pub fn lis(&self) -> Result<Vec<u8>> { self.dossier.lis(&self.nom) }
    /// Comme [`Folder::remplace`] : tout l'ancien contenu, ou tout le nouveau.
    pub fn remplace(&self, contenu: &[u8]) -> Result<()> { self.dossier.remplace(&self.nom, contenu) }
    /// Pour lire par morceaux.
    pub fn fichier(&self) -> Result<File> { self.dossier.fichier(&self.nom) }
    /// Pour l'ecrire par morceaux : trop gros pour [`Document::remplace`].
    pub fn a_ecrire(&self) -> Result<File> { self.dossier.modifie(&self.nom) }
    pub fn capacite(&self) -> &Capability { &self.dossier.0 }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entree {
    pub nom: String,
    pub dossier: bool,
    pub taille: u64,
}

impl Folder {
    /// Le dossier de cette application, que nulle autre n'ouvre. Sans question.
    pub fn prive() -> Result<Folder> { Capability::obtient(1, "").map(Folder) }
    /// Les documents de la personne : elle est interrogee la premiere fois.
    pub fn documents() -> Result<Folder> { Capability::obtient(2, "").map(Folder) }
    /// Les cles USB : de meme.
    pub fn cles() -> Result<Folder> { Capability::obtient(3, "").map(Folder) }

    fn ouvre(&self, nom: &str, mode: u64) -> Result<Capability> {
        // SAFETY : `nom` vit pendant l'appel.
        unsafe { appel(nr::DOSSIER_OUVRE, [self.0.id(), nom.as_ptr() as u64, nom.len() as u64, mode, 0, 0]) }
            .map(Capability::depuis)
    }
    /// Un fichier qui existe, en lecture seule.
    pub fn fichier(&self, nom: &str) -> Result<File> { self.ouvre(nom, LECTURE).map(File) }
    /// Un fichier a lire et ecrire, cree s'il manque.
    pub fn modifie(&self, nom: &str) -> Result<File> { self.ouvre(nom, LECTURE | ECRITURE | CREE).map(File) }
    /// Un fichier neuf ; [`Error::ExisteDeja`] si le nom est pris.
    pub fn cree(&self, nom: &str) -> Result<File> { self.ouvre(nom, LECTURE | ECRITURE | CREE | NEUF).map(File) }
    pub fn dossier(&self, nom: &str) -> Result<Folder> { self.ouvre(nom, LECTURE | SOUS_DOSSIER).map(Folder) }
    /// Un sous-dossier a modifier, cree s'il manque.
    pub fn cree_dossier(&self, nom: &str) -> Result<Folder> {
        self.ouvre(nom, LECTURE | ECRITURE | CREE | SOUS_DOSSIER).map(Folder)
    }

    /// Tout le contenu d'un fichier.
    pub fn lis(&self, nom: &str) -> Result<Vec<u8>> {
        let f = self.fichier(nom)?;
        let mut o = vec![0; f.taille()? as usize];
        let n = f.lis_a(0, &mut o)?;
        o.truncate(n);
        Ok(o)
    }
    /// Remplace TOUT le fichier (8 Mio au plus) : l'ancien contenu ou le
    /// nouveau, jamais un melange. Au retour, le nouveau est sur le disque.
    pub fn remplace(&self, nom: &str, contenu: &[u8]) -> Result<()> {
        // SAFETY : `nom` et `contenu` vivent pendant l'appel.
        unsafe { appel(nr::DOSSIER_REMPLACE, [self.0.id(), nom.as_ptr() as u64, nom.len() as u64,
            contenu.as_ptr() as u64, contenu.len() as u64, 0]) }.map(|_| ())
    }
    /// Retire un fichier, ou un dossier vide.
    pub fn retire(&self, nom: &str) -> Result<()> {
        // SAFETY : `nom` vit pendant l'appel.
        unsafe { appel(nr::DOSSIER_RETIRE, [self.0.id(), nom.as_ptr() as u64, nom.len() as u64, 0, 0, 0]) }.map(|_| ())
    }

    pub fn liste(&self) -> Result<Vec<Entree>> {
        let mut entrees = Vec::new();
        let mut tampon = vec![0u8; 64 * 1024];
        loop {
            // SAFETY : le noyau ecrit au plus `tampon.len()` octets.
            let n = unsafe { appel(nr::DOSSIER_LISTE, [self.0.id(), entrees.len() as u64, tampon.as_mut_ptr() as u64,
                tampon.len() as u64, 0, 0]) }? as usize;
            if n == 0 { return Ok(entrees); }
            decode(&tampon[..n], &mut entrees).ok_or(Error::Invalide)?;
        }
    }

    pub fn capacite(&self) -> &Capability { &self.0 }
    /// Le meme dossier, qu'on ne peut plus modifier : a preter sans risque.
    pub fn lecture_seule(&self) -> Result<Folder> {
        self.0.reduite(Rights::READ | Rights::INSPECT | Rights::DUP | Rights::TRANSFER).map(Folder)
    }
    /// Un dossier recu par [`crate::Channel`].
    pub fn recu(c: Capability) -> Folder { Folder(c) }
}

fn decode(mut o: &[u8], entrees: &mut Vec<Entree>) -> Option<()> {
    while !o.is_empty() {
        let n = u16::from_le_bytes(o.get(2..4)?.try_into().ok()?) as usize;
        entrees.push(Entree {
            dossier: u16::from_le_bytes(o.get(..2)?.try_into().ok()?) == 2,
            taille: u64::from_le_bytes(o.get(8..16)?.try_into().ok()?),
            nom: String::from_utf8_lossy(o.get(16..16 + n)?).into_owned(),
        });
        o = &o[16 + n..];
    }
    Some(())
}

impl File {
    /// Lit a cette position ; moins que demande seulement en fin de fichier.
    pub fn lis_a(&self, position: u64, tampon: &mut [u8]) -> Result<usize> {
        let mut lus = 0;
        while lus < tampon.len() {
            let reste = &mut tampon[lus..];
            // SAFETY : le noyau ecrit au plus `reste.len()` octets.
            match unsafe { appel(nr::FICHIER_LIT, [self.0.id(), position + lus as u64, reste.as_mut_ptr() as u64,
                reste.len() as u64, 0, 0]) }? {
                0 => break,
                n => lus += n as usize,
            }
        }
        Ok(lus)
    }
    /// Ecrit TOUT a cette position, ou rend une erreur.
    pub fn ecris_a(&self, position: u64, octets: &[u8]) -> Result<()> {
        let mut faits = 0;
        while faits < octets.len() {
            let reste = &octets[faits..];
            // SAFETY : `reste` vit pendant l'appel.
            match unsafe { appel(nr::FICHIER_ECRIT, [self.0.id(), position + faits as u64, reste.as_ptr() as u64,
                reste.len() as u64, 0, 0]) }? {
                0 => return Err(Error::PlusDePlace),
                n => faits += n as usize,
            }
        }
        Ok(())
    }
    pub fn taille(&self) -> Result<u64> { self.simple(nr::FICHIER_TAILLE, 0) }
    pub fn retaille(&self, taille: u64) -> Result<()> { self.simple(nr::FICHIER_RETAILLE, taille).map(|_| ()) }
    /// Au retour, le contenu est sur le disque.
    pub fn durable(&self) -> Result<()> { self.simple(nr::FICHIER_DURABLE, 0).map(|_| ()) }
    fn simple(&self, numero: u64, a: u64) -> Result<u64> {
        // SAFETY : aucun pointeur.
        unsafe { appel(numero, [self.0.id(), a, 0, 0, 0, 0]) }
    }
    pub fn capacite(&self) -> &Capability { &self.0 }
    pub fn recu(c: Capability) -> File { File(c) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_liste_se_decode_et_un_reste_coupe_est_refuse() {
        let mut o = Vec::new();
        for (genre, taille, nom) in [(1u16, 5u64, "été.txt"), (2, 0, "sous")] {
            o.extend(genre.to_le_bytes());
            o.extend((nom.len() as u16).to_le_bytes());
            o.extend([0; 4]);
            o.extend(taille.to_le_bytes());
            o.extend(nom.as_bytes());
        }
        let mut e = Vec::new();
        assert_eq!(decode(&o, &mut e), Some(()));
        assert_eq!(e, [Entree { nom: "été.txt".into(), dossier: false, taille: 5 }, Entree { nom: "sous".into(), dossier: true, taille: 0 }]);
        for n in 1..o.len() - 4 {
            if n != 16 + "été.txt".len() { assert_eq!(decode(&o[..n], &mut Vec::new()), None, "{n}"); }
        }
    }
}
