//! Un volume FAT32 deja rempli : lister, lire, ajouter, remplacer, renommer,
//! supprimer (BOUCHAUD_CLE_FICHIERS_V1).
//!
//! `fat32.rs` ne sait que formater et ajouter a un volume neuf : c'est ce que
//! demande l'installation. Une cle USB arrive pleine, ecrite par une autre
//! machine. Ce module s'en charge, sur le meme `Volume`.
//!
//! # L'ordre des ecritures
//!
//! Une cle s'arrache. A chaque instant, ce qui est sur le support doit rester
//! un volume lisible :
//!   * les donnees, puis la table d'allocation, puis SEULEMENT l'entree du
//!     repertoire : un arrachage laisse au pire des amas perdus, jamais un nom
//!     qui designe les octets d'un autre fichier ;
//!   * un remplacement ecrit le nouveau contenu en entier avant de rediriger
//!     l'entree vers lui : l'ancien fichier reste lisible jusque-la ;
//!   * une suppression retire le nom avant de liberer les amas.
//! Le volume est marque « en cours d'ecriture » pendant l'operation (bit 27 de
//! FAT[1]) : une autre machine sait alors qu'elle doit le verifier.
//!
//! Pur : `tools/fs/test_fat32_fichiers.rs` l'eprouve sur l'hote, `fsck.fat`
//! juge le resultat.

use super::*;
use alloc::string::String;

/// Une entree d'un repertoire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub nom: String,
    pub dossier: bool,
    pub premier: u32,
    pub octets: u32,
    /// Rang de la premiere fiche de 32 octets (nom long compris), et combien.
    rang: usize,
    fiches: usize,
}

/// Fenetre de la table d'allocation tenue en memoire : suivre une chaine ne
/// relit pas un secteur par amas.
struct Table {
    premier_secteur: u32,
    octets: Vec<u8>,
    sale: bool,
}

const SECTEURS_FENETRE: u32 = 128;
/// Au-dela, un repertoire FAT n'est plus conforme (65 536 fiches).
const REPERTOIRE_MAX: usize = 65_536 * 32;
const PROFONDEUR_MAX: usize = 32;
const PROPRE: u32 = 0x0800_0000;

/// Un volume ouvert pour y travailler.
pub struct Fichiers<'a, S: Support> {
    v: Volume<'a, S>,
    table: Table,
    /// Date et heure FAT posees sur ce qui est cree.
    pub horodatage: (u16, u16),
}

/// Date et heure au format FAT.
pub fn horodatage(annee: u16, mois: u8, jour: u8, heure: u8, minute: u8, seconde: u8) -> (u16, u16) {
    let a = annee.clamp(1980, 2107) - 1980;
    let date = (a << 9) | ((mois.clamp(1, 12) as u16) << 5) | jour.clamp(1, 31) as u16;
    let heure = ((heure.min(23) as u16) << 11) | ((minute.min(59) as u16) << 5) | (seconde.min(59) as u16 / 2);
    (date, heure)
}

/// Le nom qu'un fichier peut porter sur la cle : les caracteres interdits par
/// FAT deviennent `_`, les points et espaces de fin tombent.
pub fn nom_permis(nom: &str) -> Option<String> {
    let mut n: String = nom.chars()
        .map(|c| if c.is_control() || matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|') { '_' } else { c })
        .collect();
    while n.ends_with('.') || n.ends_with(' ') { n.pop(); }
    (!n.is_empty() && n.encode_utf16().count() <= 255).then_some(n)
}

fn meme_nom(a: &str, b: &str) -> bool {
    a == b || a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

fn suite(valeur: u32) -> bool {
    (PREMIER_AMAS..0x0FFF_FFF7).contains(&valeur)
}

impl<'a, S: Support> Fichiers<'a, S> {
    /// Ouvre le volume qui commence au bloc `decalage` et tient dans `blocs`.
    pub fn ouvre(support: &'a mut S, decalage: u64, blocs: u64) -> Result<Self, Erreur> {
        let bloc = support.taille_bloc();
        let mut s = vec![0u8; bloc];
        if !support.lit(decalage, &mut s) { return Err(Erreur::LectureRefusee); }
        // FAT non dupliquees (bit 7) : une seule est a jour, ce que personne
        // n'emploie sur une cle. Version non nulle : format inconnu.
        if s[510] != 0x55 || s[511] != 0xAA || s[40] & 0x80 != 0 || s[42] != 0 || s[43] != 0 {
            return Err(Erreur::SecteurInvalide);
        }
        let v = ouvre(support, decalage)?;
        let p = v.params;
        let entrees = p.secteurs_par_fat as u64 * (p.octets_par_secteur as u64 / 4);
        if p.octets_par_secteur as usize != bloc
            || p.secteurs_total as u64 > blocs
            || p.fats > 2
            || p.amas as u64 + PREMIER_AMAS as u64 > entrees
            || p.amas >= 0x0FFF_FFF5
        {
            return Err(Erreur::SecteurInvalide);
        }
        Ok(Self {
            v,
            table: Table { premier_secteur: u32::MAX, octets: Vec::new(), sale: false },
            horodatage: horodatage(2026, 1, 1, 0, 0, 0),
        })
    }

    pub fn racine(&self) -> u32 { self.v.params.amas_racine }
    pub fn octets_par_amas(&self) -> u32 { self.v.params.octets_par_amas() }
    pub fn total(&self) -> u64 { self.v.params.amas as u64 * self.octets_par_amas() as u64 }

    // --- La table d'allocation ------------------------------------------------

    fn pose_fenetre(&mut self) -> Result<(), Erreur> {
        if !self.table.sale { return Ok(()); }
        for copie in 0..self.v.params.fats {
            let s = self.v.params.secteurs_reserves + copie * self.v.params.secteurs_par_fat + self.table.premier_secteur;
            let octets = core::mem::take(&mut self.table.octets);
            let r = self.v.ecrit_secteur(s, &octets);
            self.table.octets = octets;
            r?;
        }
        self.table.sale = false;
        Ok(())
    }

    /// Rang de l'entree `amas` dans la fenetre, chargee au besoin.
    fn fenetre(&mut self, amas: u32) -> Result<usize, Erreur> {
        let p = self.v.params;
        if amas >= p.amas + PREMIER_AMAS { return Err(Erreur::SecteurInvalide); }
        let secteur = amas / (p.octets_par_secteur / 4);
        let debut = secteur - secteur % SECTEURS_FENETRE;
        if self.table.premier_secteur != debut {
            self.pose_fenetre()?;
            let n = SECTEURS_FENETRE.min(p.secteurs_par_fat - debut);
            let mut octets = core::mem::take(&mut self.table.octets);
            octets.clear();
            octets.resize((n * p.octets_par_secteur) as usize, 0);
            self.table.premier_secteur = u32::MAX;
            self.v.lit_secteur(p.secteurs_reserves + debut, &mut octets)?;
            self.table.octets = octets;
            self.table.premier_secteur = debut;
        }
        Ok((amas as usize) * 4 - (debut * p.octets_par_secteur) as usize)
    }

    fn lit_table(&mut self, amas: u32) -> Result<u32, Erreur> {
        let o = self.fenetre(amas)?;
        let t = &self.table.octets;
        Ok(u32::from_le_bytes([t[o], t[o + 1], t[o + 2], t[o + 3]]) & 0x0FFF_FFFF)
    }

    fn ecrit_table(&mut self, amas: u32, valeur: u32) -> Result<(), Erreur> {
        let o = self.fenetre(amas)?;
        let t = &mut self.table.octets;
        let ancien = u32::from_le_bytes([t[o], t[o + 1], t[o + 2], t[o + 3]]);
        // Les quatre bits hauts sont reserves : ils se conservent.
        let v = (ancien & 0xF000_0000) | (valeur & 0x0FFF_FFFF);
        t[o..o + 4].copy_from_slice(&v.to_le_bytes());
        self.table.sale = true;
        Ok(())
    }

    /// Les amas d'une chaine. Une chaine qui boucle ou sort du volume est une
    /// erreur, jamais une boucle sans fin.
    fn chaine(&mut self, premier: u32) -> Result<Vec<u32>, Erreur> {
        let mut amas = Vec::new();
        let mut courant = premier;
        while suite(courant) {
            if amas.len() > self.v.params.amas as usize { return Err(Erreur::SecteurInvalide); }
            amas.push(courant);
            courant = self.lit_table(courant)?;
            if courant == 0 { return Err(Erreur::SecteurInvalide); }
        }
        Ok(amas)
    }

    /// Prend `n` amas libres et les chaine. La table n'est posee sur le
    /// support que par `pose_fenetre`.
    fn reserve(&mut self, n: usize) -> Result<Vec<u32>, Erreur> {
        let fin = self.v.params.amas + PREMIER_AMAS;
        let mut pris: Vec<u32> = Vec::new();
        if n == 0 { return Ok(pris); }
        let depart = self.v.curseur.clamp(PREMIER_AMAS, fin - 1);
        for amas in (depart..fin).chain(PREMIER_AMAS..depart) {
            if self.lit_table(amas)? == 0 {
                pris.push(amas);
                if pris.len() == n { break; }
            }
        }
        // Compter avant d'ecrire : un volume trop plein ne change pas.
        if pris.len() < n { return Err(Erreur::PlusDAmas); }
        for (i, &a) in pris.iter().enumerate() {
            self.ecrit_table(a, pris.get(i + 1).copied().unwrap_or(FIN_DE_CHAINE))?;
        }
        self.v.curseur = pris[n - 1] + 1;
        self.v.libres = self.v.libres.map(|l| l.saturating_sub(n as u32));
        Ok(pris)
    }

    fn libere(&mut self, amas: &[u32]) -> Result<(), Erreur> {
        for &a in amas { self.ecrit_table(a, 0)?; }
        self.v.libres = self.v.libres.map(|l| l + amas.len() as u32);
        if let Some(&m) = amas.iter().min() { self.v.curseur = self.v.curseur.min(m); }
        self.pose_fenetre()
    }

    /// Amas libres, comptes une fois.
    pub fn libres(&mut self) -> Result<u32, Erreur> {
        if let Some(l) = self.v.libres { return Ok(l); }
        let mut l = 0;
        for amas in PREMIER_AMAS..self.v.params.amas + PREMIER_AMAS {
            l += (self.lit_table(amas)? == 0) as u32;
        }
        self.v.libres = Some(l);
        Ok(l)
    }

    pub fn octets_libres(&mut self) -> Result<u64, Erreur> {
        Ok(self.libres()? as u64 * self.octets_par_amas() as u64)
    }

    // --- Debut et fin d'une operation -------------------------------------------

    /// A appeler avant d'ecrire : le volume est marque en cours d'ecriture.
    pub fn commence(&mut self) -> Result<(), Erreur> {
        self.libres()?;
        let v = self.lit_table(1)?;
        self.ecrit_table(1, v & !PROPRE)?;
        self.pose_fenetre()
    }

    /// A appeler apres : table, compte des amas libres, marque propre, et le
    /// cache du support. Rend `Err` si le support refuse la derniere vidange.
    pub fn acheve(&mut self) -> Result<(), Erreur> {
        self.pose_fenetre()?;
        let libres = self.libres()?;
        let info = secteur_info(&self.v.params, libres, self.v.curseur);
        // Le secteur d'information n'est qu'un indice ; s'il est ailleurs que
        // la ou nous le posons, on ne l'ecrit pas a sa place.
        let mut amorce = vec![0u8; self.v.params.octets_par_secteur as usize];
        self.v.lit_secteur(0, &mut amorce)?;
        if u16::from_le_bytes([amorce[48], amorce[49]]) as u32 == SECTEUR_INFO {
            self.v.ecrit_secteur(SECTEUR_INFO, &info)?;
        }
        if !self.v.vidange() { return Err(Erreur::EcritureRefusee); }
        let v = self.lit_table(1)?;
        self.ecrit_table(1, v | PROPRE)?;
        self.pose_fenetre()?;
        if self.v.vidange() { Ok(()) } else { Err(Erreur::EcritureRefusee) }
    }

    // --- Les repertoires ----------------------------------------------------------

    fn lit_amas(&mut self, amas: u32, sortie: &mut [u8]) -> Result<(), Erreur> {
        let s = self.v.params.secteur_de_l_amas(amas);
        self.v.lit_secteur(s, sortie)
    }

    fn lit_repertoire(&mut self, premier: u32) -> Result<(Vec<u32>, Vec<u8>), Erreur> {
        let amas = self.chaine(premier)?;
        let taille = self.octets_par_amas() as usize;
        if amas.is_empty() || amas.len() * taille > REPERTOIRE_MAX.max(taille) { return Err(Erreur::SecteurInvalide); }
        let mut octets = vec![0u8; amas.len() * taille];
        for (i, &a) in amas.iter().enumerate() {
            self.lit_amas(a, &mut octets[i * taille..(i + 1) * taille])?;
        }
        Ok((amas, octets))
    }

    /// Repose les secteurs d'un repertoire que touche la plage de fiches.
    fn pose_fiches(&mut self, amas: &[u32], octets: &[u8], rang: usize, fiches: usize) -> Result<(), Erreur> {
        let secteur = self.v.params.octets_par_secteur as usize;
        let par_amas = self.v.params.secteurs_par_amas as usize;
        for s in rang * 32 / secteur..((rang + fiches) * 32).div_ceil(secteur) {
            let ou = self.v.params.secteur_de_l_amas(amas[s / par_amas]) + (s % par_amas) as u32;
            self.v.ecrit_secteur(ou, &octets[s * secteur..(s + 1) * secteur])?;
        }
        Ok(())
    }

    /// Le contenu d'un repertoire, sans `.`, `..` ni etiquette.
    pub fn liste(&mut self, repertoire: u32) -> Result<Vec<Element>, Erreur> {
        let (_, octets) = self.lit_repertoire(repertoire)?;
        let (racine, amas) = (self.racine(), self.v.params.amas);
        let mut sortie = Vec::new();
        let mut long: Option<(Vec<u16>, u8, u8, usize)> = None; // unites, attendu, somme, rang
        for (rang, e) in octets.chunks_exact(32).enumerate() {
            if e[0] == 0 { break; }
            if e[0] == 0xE5 { long = None; continue; }
            if e[11] & 0x3F == ATTR_NOM_LONG {
                let numero = e[0] & 0x1F;
                if numero == 0 || numero > 20 { long = None; continue; }
                if e[0] & 0x40 != 0 {
                    long = Some((vec![0xFFFF; numero as usize * 13], numero, e[13], rang));
                }
                let bon = matches!(&long, Some((_, attendu, somme, _)) if *attendu == numero && *somme == e[13]);
                if !bon { long = None; continue; }
                if let Some((unites, attendu, _, _)) = &mut long {
                    const P: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
                    for (i, p) in P.iter().enumerate() {
                        unites[(numero as usize - 1) * 13 + i] = u16::from_le_bytes([e[*p], e[p + 1]]);
                    }
                    *attendu -= 1;
                }
                continue;
            }
            let precede = long.take();
            if e[11] & ATTR_ETIQUETTE != 0 || e[0] == b'.' { continue; }
            let mut court = [0u8; 11];
            court.copy_from_slice(&e[..11]);
            let (nom, debut) = match precede {
                Some((unites, 0, somme, debut)) if somme == somme_nom_court(&court) => {
                    let fin = unites.iter().position(|u| *u == 0 || *u == 0xFFFF).unwrap_or(unites.len());
                    (String::from_utf16_lossy(&unites[..fin]), debut)
                }
                _ => (nom_lisible(&court, e[12]), rang),
            };
            // Un nom venu d'une autre machine ne sort pas de son dossier.
            if nom.is_empty() || nom == "." || nom == ".." || nom.contains(['/', '\0']) { continue; }
            let premier = (u16::from_le_bytes([e[20], e[21]]) as u32) << 16 | u16::from_le_bytes([e[26], e[27]]) as u32;
            let dossier = e[11] & ATTR_REPERTOIRE != 0;
            let hors = premier >= amas + PREMIER_AMAS || premier == 1 || (dossier && (premier == 0 || premier == racine));
            if hors { continue; }
            sortie.push(Element {
                nom, dossier, premier,
                octets: if dossier { 0 } else { u32::from_le_bytes([e[28], e[29], e[30], e[31]]) },
                rang: debut, fiches: rang + 1 - debut,
            });
        }
        Ok(sortie)
    }

    pub fn cherche_element(&mut self, repertoire: u32, nom: &str) -> Result<Option<Element>, Erreur> {
        Ok(self.liste(repertoire)?.into_iter().find(|e| meme_nom(&e.nom, nom)))
    }

    /// L'element designe par un chemin relatif a la racine. `None` : la racine.
    pub fn element(&mut self, chemin: &str) -> Result<Option<Element>, Erreur> {
        let mut courant: Option<Element> = None;
        for s in chemin.split('/').filter(|s| !s.is_empty()) {
            let dans = match &courant {
                None => self.racine(),
                Some(e) if e.dossier => e.premier,
                Some(_) => return Err(Erreur::CheminIntrouvable),
            };
            courant = Some(self.cherche_element(dans, s)?.ok_or(Erreur::CheminIntrouvable)?);
        }
        Ok(courant)
    }

    /// Le repertoire designe par un chemin.
    pub fn repertoire(&mut self, chemin: &str) -> Result<u32, Erreur> {
        match self.element(chemin)? {
            None => Ok(self.racine()),
            Some(e) if e.dossier => Ok(e.premier),
            Some(_) => Err(Erreur::CheminIntrouvable),
        }
    }

    fn ajoute_nom(&mut self, repertoire: u32, nom: &str, attributs: u8, premier: u32, octets: u32) -> Result<(), Erreur> {
        let (mut amas, mut contenu) = self.lit_repertoire(repertoire)?;
        // Un nom court unique : deux entrees qui le partagent sont une
        // incoherence que `fsck` signale.
        let mut courts: Vec<[u8; 11]> = Vec::new();
        for e in contenu.chunks_exact(32) {
            if e[0] == 0 { break; }
            if e[0] != 0xE5 && e[11] & 0x3F != ATTR_NOM_LONG {
                let mut c = [0u8; 11];
                c.copy_from_slice(&e[..11]);
                courts.push(c);
            }
        }
        let court = (1..100_000u32).map(|i| nom_court(nom, i)).find(|c| !courts.contains(c)).ok_or(Erreur::NomInvalide)?;
        let mut fiches = if tient_en_8_3(nom) && court == nom_court(nom, 1) { Vec::new() } else { entrees_nom_long(nom, &court) };
        let mut e = entree_courte(&court, attributs, premier, octets);
        let (date, heure) = self.horodatage;
        for (o, v) in [(14, heure), (16, date), (18, date), (22, heure), (24, date)] {
            e[o..o + 2].copy_from_slice(&v.to_le_bytes());
        }
        fiches.push(e);

        let total = contenu.len() / 32;
        let mut suite_libre = 0;
        let mut trouve = None;
        let mut fini = false;
        for i in 0..total {
            fini |= contenu[i * 32] == 0;
            suite_libre = if fini || contenu[i * 32] == 0xE5 { suite_libre + 1 } else { 0 };
            if suite_libre == fiches.len() { trouve = Some(i + 1 - fiches.len()); break; }
        }
        let rang = match trouve {
            Some(r) => r,
            None => {
                let taille = self.octets_par_amas() as usize;
                let debut = total - suite_libre;
                while contenu.len() / 32 - debut < fiches.len() {
                    if contenu.len() + taille > REPERTOIRE_MAX { return Err(Erreur::RepertoirePlein); }
                    let neuf = self.reserve(1)?[0];
                    self.v.efface_amas(neuf)?;
                    self.ecrit_table(*amas.last().ok_or(Erreur::SecteurInvalide)?, neuf)?;
                    amas.push(neuf);
                    contenu.resize(contenu.len() + taille, 0);
                }
                debut
            }
        };
        // Apres le marqueur de fin, des restes d'octets peuvent suivre : la
        // fiche qui suit les notres doit redevenir la fin.
        let apres = rang + fiches.len();
        let etait_fin = (0..apres).any(|i| contenu[i * 32] == 0);
        for (i, f) in fiches.iter().enumerate() {
            contenu[(rang + i) * 32..(rang + i + 1) * 32].copy_from_slice(f);
        }
        let mut touchees = fiches.len();
        if etait_fin && apres < contenu.len() / 32 {
            contenu[apres * 32..(apres + 1) * 32].fill(0);
            touchees += 1;
        }
        // Donnees et table d'abord, le nom en dernier.
        self.pose_fenetre()?;
        self.pose_fiches(&amas, &contenu, rang, touchees)
    }

    fn retire_nom(&mut self, repertoire: u32, e: &Element) -> Result<(), Erreur> {
        let (amas, mut contenu) = self.lit_repertoire(repertoire)?;
        for i in e.rang..e.rang + e.fiches { contenu[i * 32] = 0xE5; }
        self.pose_fiches(&amas, &contenu, e.rang, e.fiches)
    }

    // --- Lire -----------------------------------------------------------------------

    /// Ou sont les octets d'un fichier : (premier bloc du support, blocs), dans
    /// l'ordre, les amas voisins reunis.
    pub fn etendues(&mut self, e: &Element) -> Result<Vec<(u64, u32)>, Erreur> {
        let amas = self.chaine(e.premier)?;
        let p = self.v.params;
        if (amas.len() as u64) * (p.octets_par_amas() as u64) < e.octets as u64 { return Err(Erreur::SecteurInvalide); }
        let mut sortie: Vec<(u64, u32)> = Vec::new();
        for a in amas {
            let debut = self.v.decalage + p.secteur_de_l_amas(a) as u64;
            match sortie.last_mut() {
                Some((d, n)) if *d + *n as u64 == debut => *n += p.secteurs_par_amas,
                _ => sortie.push((debut, p.secteurs_par_amas)),
            }
        }
        Ok(sortie)
    }

    /// Les blocs `lba..lba + n` du support, tels quels.
    pub fn brut(&mut self, lba: u64, n: u32) -> Result<Vec<u8>, Erreur> {
        let mut v = vec![0u8; n as usize * self.v.params.octets_par_secteur as usize];
        if self.v.support.lit(lba, &mut v) { Ok(v) } else { Err(Erreur::LectureRefusee) }
    }

    // --- Ecrire ---------------------------------------------------------------------

    /// Pose un fichier de `octets` octets, lus par `source(position, tampon)`.
    /// Un fichier du meme nom est remplace ; un dossier du meme nom, non.
    /// `progres(faits)` rend `false` pour abandonner.
    pub fn pose_fichier(
        &mut self, repertoire: u32, nom: &str, octets: u64,
        source: &mut dyn FnMut(u64, &mut [u8]) -> bool,
        progres: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), Erreur> {
        let nom = nom_permis(nom).ok_or(Erreur::NomInvalide)?;
        // La taille d'un fichier FAT32 tient sur 32 bits.
        let taille = u32::try_from(octets).map_err(|_| Erreur::VolumeTropGrand)?;
        let ancien = self.cherche_element(repertoire, &nom)?;
        if ancien.as_ref().is_some_and(|a| a.dossier) { return Err(Erreur::NomInvalide); }
        let par_amas = self.octets_par_amas() as usize;
        let amas = self.reserve((octets as usize).div_ceil(par_amas))?;
        if let Err(e) = self.pose_donnees(&amas, octets, source, progres) {
            // Rien ne designe encore ces amas : les rendre suffit.
            let _ = self.libere(&amas);
            return Err(e);
        }
        let premier = amas.first().copied().unwrap_or(0);
        match ancien {
            None => self.ajoute_nom(repertoire, &nom, ATTR_ARCHIVE, premier, taille).inspect_err(|_| {
                let _ = self.libere(&amas);
            }),
            Some(a) => {
                self.pose_fenetre()?;
                if !self.v.vidange() { return Err(Erreur::EcritureRefusee); }
                // Rediriger l'entree existante est une seule ecriture d'un
                // secteur : l'ancien fichier, ou le nouveau, jamais un entre-deux.
                let (rep, mut contenu) = self.lit_repertoire(repertoire)?;
                let rang = a.rang + a.fiches - 1;
                let f = &mut contenu[rang * 32..(rang + 1) * 32];
                f[20..22].copy_from_slice(&((premier >> 16) as u16).to_le_bytes());
                f[26..28].copy_from_slice(&(premier as u16).to_le_bytes());
                f[28..32].copy_from_slice(&taille.to_le_bytes());
                f[22..24].copy_from_slice(&self.horodatage.1.to_le_bytes());
                f[24..26].copy_from_slice(&self.horodatage.0.to_le_bytes());
                self.pose_fiches(&rep, &contenu, rang, 1)?;
                let vieux = self.chaine(a.premier)?;
                self.libere(&vieux)
            }
        }
    }

    fn pose_donnees(
        &mut self, amas: &[u32], octets: u64,
        source: &mut dyn FnMut(u64, &mut [u8]) -> bool,
        progres: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), Erreur> {
        const LOT: usize = 1 << 20;
        let par_amas = self.octets_par_amas() as usize;
        let par_lot = (LOT / par_amas).max(1);
        let mut tampon = vec![0u8; par_lot * par_amas];
        let (mut i, mut faits) = (0usize, 0u64);
        while i < amas.len() {
            let n = amas[i..].iter().take(par_lot).enumerate().take_while(|(k, a)| **a == amas[i] + *k as u32).count();
            let utile = ((octets - faits) as usize).min(n * par_amas);
            if !source(faits, &mut tampon[..utile]) { return Err(Erreur::LectureRefusee); }
            tampon[utile..n * par_amas].fill(0);
            let s = self.v.params.secteur_de_l_amas(amas[i]);
            self.v.ecrit_secteur(s, &tampon[..n * par_amas])?;
            i += n;
            faits += utile as u64;
            if !progres(faits) { return Err(Erreur::Abandon); }
        }
        Ok(())
    }

    /// Cree un dossier, ou rend celui qui existe.
    pub fn pose_dossier(&mut self, parent: u32, nom: &str) -> Result<u32, Erreur> {
        let nom = nom_permis(nom).ok_or(Erreur::NomInvalide)?;
        if let Some(e) = self.cherche_element(parent, &nom)? {
            return if e.dossier { Ok(e.premier) } else { Err(Erreur::NomInvalide) };
        }
        let amas = self.reserve(1)?[0];
        self.v.efface_amas(amas)?;
        let (mut un, mut deux) = ([b' '; 11], [b' '; 11]);
        un[0] = b'.';
        deux[..2].copy_from_slice(b"..");
        let mut bloc = vec![0u8; self.v.params.octets_par_secteur as usize];
        bloc[..32].copy_from_slice(&entree_courte(&un, ATTR_REPERTOIRE, amas, 0));
        let haut = if parent == self.racine() { 0 } else { parent };
        bloc[32..64].copy_from_slice(&entree_courte(&deux, ATTR_REPERTOIRE, haut, 0));
        let s = self.v.params.secteur_de_l_amas(amas);
        self.v.ecrit_secteur(s, &bloc)?;
        self.ajoute_nom(parent, &nom, ATTR_REPERTOIRE, amas, 0)?;
        Ok(amas)
    }

    /// Change le nom d'un element, dans le meme dossier.
    pub fn renomme(&mut self, repertoire: u32, ancien: &str, nouveau: &str) -> Result<(), Erreur> {
        let nouveau = nom_permis(nouveau).ok_or(Erreur::NomInvalide)?;
        let e = self.cherche_element(repertoire, ancien)?.ok_or(Erreur::CheminIntrouvable)?;
        if e.nom == nouveau { return Ok(()); }
        if self.cherche_element(repertoire, &nouveau)?.is_some_and(|autre| autre.rang != e.rang) {
            return Err(Erreur::NomInvalide);
        }
        // Le nouveau nom avant de retirer l'ancien : un arrachage entre les
        // deux laisse deux noms, jamais aucun.
        self.ajoute_nom(repertoire, &nouveau, if e.dossier { ATTR_REPERTOIRE } else { ATTR_ARCHIVE }, e.premier, e.octets)?;
        self.retire_nom(repertoire, &e)
    }

    /// Supprime un element, et tout ce qu'il contient si c'est un dossier.
    pub fn supprime(&mut self, repertoire: u32, nom: &str) -> Result<usize, Erreur> {
        let e = self.cherche_element(repertoire, nom)?.ok_or(Erreur::CheminIntrouvable)?;
        self.supprime_element(repertoire, &e, 0)
    }

    fn supprime_element(&mut self, repertoire: u32, e: &Element, profondeur: usize) -> Result<usize, Erreur> {
        if profondeur > PROFONDEUR_MAX { return Err(Erreur::SecteurInvalide); }
        let mut n = 1;
        if e.dossier {
            for enfant in self.liste(e.premier)? { n += self.supprime_element(e.premier, &enfant, profondeur + 1)?; }
        }
        let amas = self.chaine(e.premier)?;
        self.retire_nom(repertoire, e)?;
        self.libere(&amas)?;
        Ok(n)
    }

    /// Le nom du volume : l'entree de la racine, sinon celui de l'amorce.
    pub fn etiquette(&mut self) -> Result<String, Erreur> {
        let racine = self.racine();
        let (_, octets) = self.lit_repertoire(racine)?;
        for e in octets.chunks_exact(32) {
            if e[0] == 0 { break; }
            if e[0] != 0xE5 && e[11] & 0x3F != ATTR_NOM_LONG && e[11] & ATTR_ETIQUETTE != 0 {
                return Ok(etiquette_lisible(&e[..11]));
            }
        }
        let mut s = vec![0u8; self.v.params.octets_par_secteur as usize];
        self.v.lit_secteur(0, &mut s)?;
        let nom = etiquette_lisible(&s[71..82]);
        Ok(if nom == "NO NAME" { String::new() } else { nom })
    }
}

fn etiquette_lisible(octets: &[u8]) -> String {
    let s: String = octets.iter().map(|&c| if (0x20..0x7F).contains(&c) && c != b'/' { c as char } else { '_' }).collect();
    String::from(s.trim())
}

/// Un nom 8.3 sans nom long. `casse` : octet 12, minuscules a la Windows NT.
fn nom_lisible(court: &[u8; 11], casse: u8) -> String {
    let partie = |o: &[u8], minuscule: bool| -> String {
        let fin = o.iter().rposition(|c| *c != b' ').map_or(0, |i| i + 1);
        o[..fin].iter().map(|&c| {
            let c = if (0x20..0x7F).contains(&c) { c as char } else { '_' };
            if minuscule { c.to_ascii_lowercase() } else { c }
        }).collect()
    };
    let mut nom = partie(&court[..8], casse & 0x08 != 0);
    let ext = partie(&court[8..], casse & 0x10 != 0);
    if !ext.is_empty() {
        nom.push('.');
        nom.push_str(&ext);
    }
    nom
}
