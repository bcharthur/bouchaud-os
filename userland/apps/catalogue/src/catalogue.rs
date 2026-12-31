//! Le catalogue : un texte signe, relu ligne a ligne (BOUCHAUD_CATALOGUE_V1).
//!
//! La signature est celle des applications (`update-core::editeur`) : les deux
//! cles, dont une qui resiste a un ordinateur quantique. Le numero ne redescend
//! pas : une copie ancienne, meme bien signee, cacherait un retrait.

use bouchaud_update_core::{application::plus_recente, ed25519::Sha512, editeur::{self, Signataire}};

pub const ENTETE: &str = "bouchaud-catalogue 1";
const APPLICATIONS_MAX: usize = 500;
/// Au-dela, `Site` refuserait la page.
pub const OCTETS_MAX: usize = 8 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fiche {
    pub nom: String,
    pub version: String,
    pub auteur: String,
    pub resume: String,
    pub acces: String,
    pub chemin: String,
    pub octets: usize,
    pub sha512: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalogue { pub numero: u64, pub fiches: Vec<Fiche> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faute { Signature, Ancien, Illisible }

pub fn empreinte(o: &[u8]) -> [u8; 64] {
    let mut h = Sha512::new();
    h.update(o);
    h.finalize()
}

/// Un SHA-512, 128 chiffres hexadecimaux.
fn hexa(s: &str) -> Option<Vec<u8>> {
    if s.len() != 128 || !s.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    (0..64).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect()
}

/// Le texte signe par `cle`, sans sa signature.
fn authentique<'a>(o: &'a [u8], cle: &Signataire) -> Option<&'a [u8]> {
    let fin = &o[o.len().saturating_sub(editeur::OCTETS_2)..];
    let texte = &o[..o.len() - editeur::longueur(fin)];
    (editeur::signataire(fin, &empreinte(texte)).as_ref() == Some(cle)).then_some(texte)
}

/// `connu` : le plus grand numero deja vu.
pub fn lis(o: &[u8], cle: &Signataire, connu: u64) -> Result<Catalogue, Faute> {
    let texte = authentique(o, cle).ok_or(Faute::Signature)?;
    let c = std::str::from_utf8(texte).ok().and_then(comprend).ok_or(Faute::Illisible)?;
    if c.numero < connu { return Err(Faute::Ancien); }
    Ok(c)
}

fn comprend(t: &str) -> Option<Catalogue> {
    let mut lignes = t.lines();
    if lignes.next()? != ENTETE { return None; }
    let mut c = Catalogue { numero: lignes.next()?.strip_prefix("numero ")?.parse().ok()?, fiches: Vec::new() };
    for l in lignes.filter(|l| !l.is_empty()) {
        let (cle, v) = l.split_once(' ')?;
        if v.chars().any(char::is_control) { return None; }
        if cle == "nom" {
            if c.fiches.len() == APPLICATIONS_MAX { return None; }
            c.fiches.push(Fiche::default());
        }
        let f = c.fiches.last_mut()?;
        match cle {
            "nom" => f.nom = v.into(),
            "version" => f.version = v.into(),
            "auteur" => f.auteur = v.into(),
            "resume" => f.resume = v.into(),
            "acces" => f.acces = v.into(),
            "chemin" => f.chemin = v.into(),
            "octets" => f.octets = v.parse().ok()?,
            "sha512" => f.sha512 = hexa(v)?,
            // Une ligne d'une version suivante : le reste se lit quand meme.
            _ => {}
        }
    }
    c.fiches.iter().all(Fiche::complete).then_some(c)
}

impl Fiche {
    fn complete(&self) -> bool {
        // Le nom devient un fichier du dossier prive, le chemin une adresse du
        // MEME serveur.
        !self.nom.is_empty() && self.nom.len() <= 60 && !self.nom.contains('/') && !self.nom.starts_with('.') && !self.version.is_empty()
            && self.chemin.ends_with(".bo") && !self.chemin.contains("..")
            && self.chemin.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
            && (1..=OCTETS_MAX).contains(&self.octets) && !self.sha512.is_empty()
    }

    /// Ce qui arrive est exactement ce que le catalogue decrit.
    pub fn est(&self, o: &[u8]) -> bool { o.len() == self.octets && empreinte(o)[..] == self.sha512[..] }

    /// Ce que propose son bouton, d'apres la version installee.
    pub fn bouton(&self, installee: Option<&str>) -> Bouton {
        match installee {
            None => Bouton::Obtenir,
            Some(v) if plus_recente(&self.version, v) => Bouton::MettreAJour,
            Some(_) => Bouton::Ouvrir,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bouton { Obtenir, MettreAJour, Ouvrir }

impl Bouton {
    pub fn mot(self) -> &'static str {
        match self { Bouton::Obtenir => "Obtenir", Bouton::MettreAJour => "Mettre à jour", Bouton::Ouvrir => "Ouvrir" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FICHE: &str = "nom Convertisseur\nversion 1.0\nauteur Atelier\nresume Des unités.\nacces aucun\nchemin a/convertisseur.bo\noctets 3\n";

    fn texte() -> String {
        let h: String = empreinte(b"abc").iter().map(|o| format!("{o:02x}")).collect();
        format!("{ENTETE}\nnumero 4\n\n{FICHE}sha512 {h}\ninconnu plus tard\n")
    }

    #[test]
    fn une_fiche_se_relit_et_reconnait_son_fichier() {
        let c = comprend(&texte()).unwrap();
        assert_eq!((c.numero, c.fiches.len(), c.fiches[0].nom.as_str()), (4, 1, "Convertisseur"));
        assert!(c.fiches[0].est(b"abc") && !c.fiches[0].est(b"abd") && !c.fiches[0].est(b"abcd"));
    }

    #[test]
    fn ce_qui_sort_de_la_forme_est_refuse() {
        let t = texte();
        for (avant, apres) in [("catalogue 1", "catalogue 2"), ("numero 4", "numero x"), ("nom Convertisseur", "nom ../x"), ("nom Convertisseur", "nom .x"),
            ("a/convertisseur.bo", "../x.bo"), ("a/convertisseur.bo", "x.bo?a"), ("a/convertisseur.bo", "x.exe"), ("octets 3", "octets 0"),
            ("octets 3", "octets 99999999"), ("sha512 ", "sha512 z"), ("version 1.0\n", "")] {
            assert!(t.contains(avant) && comprend(&t.replacen(avant, apres, 1)).is_none(), "{avant} -> {apres}");
        }
        assert!(comprend("version 1\n").is_none() && comprend("").is_none());
    }

    #[test]
    fn sans_la_bonne_signature_rien_ne_se_lit() {
        assert_eq!(lis(texte().as_bytes(), &Signataire::Cle([7; 32]), 0), Err(Faute::Signature));
        assert_eq!(lis(texte().as_bytes(), &crate::service::cle(), 0), Err(Faute::Signature));
    }

    #[test]
    fn le_vrai_catalogue_est_bien_signe_et_ne_redescend_pas() {
        let o = include_bytes!("../../../../catalogue/catalogue.txt");
        let c = lis(o, &crate::service::cle(), 0).unwrap();
        assert!(!c.fiches.is_empty());
        assert_eq!(lis(o, &crate::service::cle(), c.numero + 1), Err(Faute::Ancien));
        let mut faux = o.to_vec();
        faux[30] ^= 1;
        assert_eq!(lis(&faux, &crate::service::cle(), 0), Err(Faute::Signature));
    }

    #[test]
    fn le_bouton_dit_ce_qu_il_fera() {
        let f = Fiche { version: "1.10".into(), ..Fiche::default() };
        assert_eq!((f.bouton(None), f.bouton(Some("1.9")), f.bouton(Some("1.10")), f.bouton(Some("2.0"))),
            (Bouton::Obtenir, Bouton::MettreAJour, Bouton::Ouvrir, Bouton::Ouvrir));
    }
}
