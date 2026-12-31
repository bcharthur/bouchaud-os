//! Les instructions (ACPI 6.5, chapitre 20).

use crate::{champ::{Champ, Source}, noms::{commence_un_nom, Ecrit}, valeur::{octets, Octets, TAILLE_MAX}};
use crate::{Chemin, Erreur, Espace, Machine, Materiel, Objet, Res, Valeur, PAS_MAX, PROFONDEUR_MAX};
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};

/// Une methode en cours, ou une table qu'on charge.
struct Cadre { code: Rc<[u8]>, table: usize, portee: Chemin, locaux: [Valeur; 8], args: [Valeur; 7], methode: bool, crees: Vec<Chemin> }

enum Flux { Suite, Retour(Valeur), Sort, Reprend }

/// Ou ranger un resultat.
enum Cible { Rien, Local(usize), Arg(usize), Nom(Chemin), Vers(Valeur) }

fn octet(code: &[u8], p: &mut usize) -> Res<u8> {
    let o = *code.get(*p).ok_or(Erreur::Abimee)?;
    *p += 1;
    Ok(o)
}

fn nombre(code: &[u8], p: &mut usize, n: usize) -> Res<u64> {
    let o = code.get(*p..*p + n).ok_or(Erreur::Abimee)?;
    *p += n;
    Ok(o.iter().rev().fold(0, |v, &b| v << 8 | b as u64))
}

/// `PkgLength`, tel quel.
fn taille(code: &[u8], p: &mut usize) -> Res<usize> {
    let tete = octet(code, p)? as usize;
    let n = tete >> 6;
    if n == 0 { return Ok(tete & 63); }
    Ok(tete & 15 | (nombre(code, p, n)? as usize) << 4)
}

/// `PkgLength`, rendu comme la fin du bloc.
fn fin_du_bloc(code: &[u8], p: &mut usize) -> Res<usize> {
    let debut = *p;
    let fin = debut + taille(code, p)?;
    if fin < *p || fin > code.len() { return Err(Erreur::Abimee); }
    Ok(fin)
}

fn nom(code: &[u8], p: &mut usize) -> Res<Ecrit> {
    let mut e = Ecrit { absolu: false, remonte: 0, segs: Vec::new() };
    if code.get(*p) == Some(&b'\\') { e.absolu = true; *p += 1; }
    while code.get(*p) == Some(&b'^') { e.remonte += 1; *p += 1; }
    let n = match *code.get(*p).ok_or(Erreur::Abimee)? {
        0 => { *p += 1; 0 }
        0x2E => { *p += 1; 2 }
        0x2F => { *p += 1; octet(code, p)? as usize }
        _ => 1,
    };
    for _ in 0..n {
        let s: [u8; 4] = code.get(*p..*p + 4).and_then(|s| s.try_into().ok()).ok_or(Erreur::Abimee)?;
        if !s.iter().all(|c| matches!(c, b'A'..=b'Z' | b'0'..=b'9' | b'_')) { return Err(Erreur::Abimee); }
        e.segs.push(s);
        *p += 4;
    }
    Ok(e)
}

fn neuf<const N: usize>() -> [Valeur; N] { core::array::from_fn(|_| Valeur::Rien) }

impl<M: Materiel> Machine<M> {
    pub(crate) fn plonge<T>(&mut self, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        if self.profondeur >= PROFONDEUR_MAX { return Err(Erreur::Trop); }
        self.profondeur += 1;
        let r = f(self);
        self.profondeur -= 1;
        r
    }

    fn pas(&mut self) -> Res<()> {
        self.pas += 1;
        if self.pas > PAS_MAX { Err(Erreur::Trop) } else { Ok(()) }
    }

    pub(crate) fn execute_table(&mut self, table: usize) -> Res<()> {
        let code = self.tables[table].clone();
        let fin = code.len();
        let mut c = Cadre { code, table, portee: Chemin::default(), locaux: neuf(), args: neuf(), methode: false, crees: Vec::new() };
        self.liste(&mut c, 0, fin).map(|_| ())
    }

    fn appelle(&mut self, chemin: &Chemin, table: usize, debut: usize, fin: usize, args: Vec<Valeur>) -> Res<Valeur> {
        let code = self.tables[table].clone();
        let mut c = Cadre { code, table, portee: chemin.clone(), locaux: neuf(), args: neuf(), methode: true, crees: Vec::new() };
        for (case, a) in c.args.iter_mut().zip(args) { *case = a; }
        let r = self.plonge(|m| m.liste(&mut c, debut, fin));
        // Ce qu'une methode nomme disparait avec elle.
        for n in &c.crees { self.noms.remove(n); }
        Ok(if let Flux::Retour(v) = r? { v } else { Valeur::Rien })
    }

    // --- Les noms --------------------------------------------------------------

    fn suit_alias(&self, chemin: &Chemin) -> Chemin {
        let mut c = chemin.clone();
        for _ in 0..8 { match self.noms.get(&c) { Some(Objet::Alias(v)) => c = v.clone(), _ => break } }
        c
    }

    pub(crate) fn valeur_de(&mut self, chemin: &Chemin, args: Vec<Valeur>) -> Res<Valeur> {
        let chemin = self.suit_alias(chemin);
        match self.noms.get(&chemin).cloned() {
            None => Err(Erreur::Absent),
            Some(Objet::Valeur(v)) => Ok(v),
            Some(Objet::Champ(c)) => self.lit_champ(&c),
            Some(Objet::Methode { table, debut, fin, .. }) => self.appelle(&chemin, table, debut, fin, args),
            Some(_) => Ok(Valeur::Nom(chemin)),
        }
    }

    /// Une reference, suivie jusqu'a ce qu'elle designe.
    pub(crate) fn suit(&mut self, mut v: Valeur) -> Res<Valeur> {
        for _ in 0..8 {
            v = match v {
                Valeur::Nom(c) => match self.valeur_de(&c, Vec::new())? { Valeur::Nom(d) if d == c => return Ok(Valeur::Nom(c)), v => v },
                Valeur::Case(l, i) => l.borrow().get(i).cloned().ok_or(Erreur::Abimee)?,
                Valeur::Octet(o, i) => return o.borrow().get(i).map(|&b| Valeur::Entier(b as u64)).ok_or(Erreur::Abimee),
                Valeur::Morceau(c) => return self.lit_champ(&c),
                Valeur::Variable(v) => v.borrow().clone(),
                v => return Ok(v),
            }
        }
        Err(Erreur::Trop)
    }

    /// `Store` dans un nom : la valeur prend le genre de ce qui y etait.
    pub(crate) fn ecrit_nom(&mut self, chemin: &Chemin, v: Valeur) -> Res<()> {
        let chemin = self.suit_alias(chemin);
        match self.noms.get(&chemin).cloned() {
            Some(Objet::Champ(c)) => self.ecrit_champ(&c, &v),
            Some(Objet::Valeur(avant)) => {
                let neuve = match avant {
                    Valeur::Entier(_) => Valeur::Entier(v.entier().ok_or(Erreur::Genre)? & self.masque),
                    Valeur::Tampon(o) if !o.borrow().is_empty() => {
                        // En place : les champs poses dessus restent valables.
                        let neuf = v.brut().ok_or(Erreur::Genre)?;
                        for (i, b) in o.borrow_mut().iter_mut().enumerate() { *b = neuf.get(i).copied().unwrap_or(0); }
                        return Ok(());
                    }
                    Valeur::Texte(_) => Valeur::texte(&v.chaine().ok_or(Erreur::Genre)?),
                    _ => v.copie(8)?,
                };
                self.noms.insert(chemin, Objet::Valeur(neuve));
                Ok(())
            }
            Some(_) => Err(Erreur::Genre),
            None => Err(Erreur::Absent),
        }
    }

    fn ecrit_vers(&mut self, r: &Valeur, v: Valeur) -> Res<()> {
        match r {
            Valeur::Nom(c) => self.ecrit_nom(c, v),
            Valeur::Octet(o, i) => {
                let n = v.entier().ok_or(Erreur::Genre)?;
                *o.borrow_mut().get_mut(*i).ok_or(Erreur::Abimee)? = n as u8;
                Ok(())
            }
            Valeur::Case(l, i) => {
                let v = v.copie(8)?;
                *l.borrow_mut().get_mut(*i).ok_or(Erreur::Abimee)? = v;
                Ok(())
            }
            Valeur::Morceau(c) => self.ecrit_champ(c, &v),
            Valeur::Variable(x) => { let v = v.copie(8)?; *x.borrow_mut() = v; Ok(()) }
            _ => Err(Erreur::Genre),
        }
    }

    fn pose(&mut self, c: &mut Cadre, e: &Ecrit, objet: Objet) -> Res<Chemin> {
        let chemin = e.pose(&c.portee).ok_or(Erreur::Absent)?;
        if self.noms.len() > 60_000 { return Err(Erreur::Trop); }
        if c.methode { c.crees.push(chemin.clone()); }
        self.noms.insert(chemin.clone(), objet);
        Ok(chemin)
    }

    fn trouve(&mut self, c: &Cadre, e: &Ecrit) -> Option<Chemin> {
        let r = e.cherche(&c.portee, |n| self.noms.contains_key(n));
        if r.is_none() { self.manque = format!("{} depuis {}", String::from_utf8_lossy(&e.segs.concat()), c.portee); }
        r
    }

    // --- Les cibles --------------------------------------------------------------

    fn cible(&mut self, c: &mut Cadre, p: &mut usize) -> Res<Cible> {
        let code = c.code.clone();
        let o = *code.get(*p).ok_or(Erreur::Abimee)?;
        Ok(match o {
            0 => { *p += 1; Cible::Rien }
            0x60..=0x67 => { *p += 1; Cible::Local(o as usize - 0x60) }
            0x68..=0x6E => { *p += 1; Cible::Arg(o as usize - 0x68) }
            0x5B if code.get(*p + 1) == Some(&0x31) => { *p += 2; Cible::Rien }
            0x83 => { *p += 1; Cible::Vers(self.expression(c, p)?) }
            _ if commence_un_nom(o) => Cible::Nom(self.trouve(c, &nom(&code, p)?).ok_or(Erreur::Absent)?),
            _ => Cible::Vers(self.expression(c, p)?),
        })
    }

    fn lit_cible(&mut self, c: &Cadre, cible: &Cible) -> Res<Valeur> {
        let v = match cible {
            Cible::Rien => Valeur::Rien,
            Cible::Local(n) => c.locaux[*n].clone(),
            Cible::Arg(n) => c.args[*n].clone(),
            Cible::Nom(n) => self.valeur_de(n, Vec::new())?,
            Cible::Vers(v) => v.clone(),
        };
        self.suit(v)
    }

    fn range(&mut self, c: &mut Cadre, cible: &Cible, v: Valeur) -> Res<()> {
        match cible {
            Cible::Rien => Ok(()),
            Cible::Local(n) => {
                let v = v.copie(8)?;
                if let Valeur::Variable(x) = &c.locaux[*n] { *x.borrow_mut() = v; } else { c.locaux[*n] = v; }
                Ok(())
            }
            // Un argument qui designe quelque chose ecrit dans ce quelque chose.
            Cible::Arg(n) => match c.args[*n].clone() {
                r @ (Valeur::Nom(_) | Valeur::Octet(..) | Valeur::Case(..) | Valeur::Morceau(_) | Valeur::Variable(_)) => self.ecrit_vers(&r, v),
                _ => { c.args[*n] = v.copie(8)?; Ok(()) }
            },
            Cible::Nom(n) => self.ecrit_nom(n, v),
            Cible::Vers(r) => self.ecrit_vers(r, v),
        }
    }

    // --- Les blocs -----------------------------------------------------------------

    fn liste(&mut self, c: &mut Cadre, mut p: usize, fin: usize) -> Res<Flux> {
        while p < fin {
            match self.plonge(|m| m.instruction(c, &mut p))? { Flux::Suite => {} f => return Ok(f) }
        }
        Ok(Flux::Suite)
    }

    /// Le corps d'un appareil ou d'une portee. Une faute dedans n'emporte pas le
    /// reste de la table : on reprend apres lui.
    fn etage(&mut self, c: &mut Cadre, portee: Chemin, p: &mut usize, fin: usize) -> Res<Flux> {
        let avant = core::mem::replace(&mut c.portee, portee);
        let r = self.liste(c, *p, fin);
        c.portee = avant;
        *p = fin;
        match r { Err(Erreur::Trop) => Err(Erreur::Trop), Err(_) if !c.methode => Ok(Flux::Suite), r => r }
    }

    fn vrai(&mut self, c: &mut Cadre, p: &mut usize) -> Res<bool> { Ok(self.entier_ici(c, p)? != 0) }

    fn instruction(&mut self, c: &mut Cadre, p: &mut usize) -> Res<Flux> {
        self.pas()?;
        let code = c.code.clone();
        let depart = *p;
        match octet(&code, p)? {
            0x06 => {
                let source = nom(&code, p)?;
                let ou = nom(&code, p)?;
                let vise = self.trouve(c, &source).or_else(|| source.pose(&c.portee)).ok_or(Erreur::Absent)?;
                self.pose(c, &ou, Objet::Alias(vise))?;
            }
            0x08 => {
                let n = nom(&code, p)?;
                let v = self.expression(c, p)?;
                let v = if matches!(v, Valeur::Paquet(_)) { v } else { self.suit(v)? }.copie(8)?;
                self.pose(c, &n, Objet::Valeur(v))?;
            }
            0x10 => {
                let fin = fin_du_bloc(&code, p)?;
                let n = nom(&code, p)?;
                let portee = self.trouve(c, &n).map(|n| self.suit_alias(&n)).or_else(|| n.pose(&c.portee)).ok_or(Erreur::Absent)?;
                return self.etage(c, portee, p, fin);
            }
            0x14 => {
                let fin = fin_du_bloc(&code, p)?;
                let n = nom(&code, p)?;
                let args = octet(&code, p)? & 7;
                self.pose(c, &n, Objet::Methode { table: c.table, debut: *p, fin, args })?;
                *p = fin;
            }
            0x15 => { nom(&code, p)?; nombre(&code, p, 2)?; }
            0x86 => {
                let quoi = self.cible(c, p)?;
                let n = self.entier_ici(c, p)?;
                let vise = match quoi { Cible::Nom(n) => Valeur::Nom(n), q => self.lit_cible(c, &q)? };
                if let Valeur::Nom(a) = vise { let a = self.suit_alias(&a); self.materiel.previent(&a, n); }
            }
            0x8A => self.cree_champ(c, p, 32)?,
            0x8B => self.cree_champ(c, p, 16)?,
            0x8C => self.cree_champ(c, p, 8)?,
            0x8D => self.cree_champ(c, p, 1)?,
            0x8F => self.cree_champ(c, p, 64)?,
            0x9F => return Ok(Flux::Reprend),
            0xA0 => {
                let fin = fin_du_bloc(&code, p)?;
                let oui = match self.vrai(c, p) {
                    // Hors d'une methode, une condition sur un nom absent ne cache
                    // que son bloc : le reste de la table se lit.
                    Err(e) if !c.methode && e != Erreur::Trop => {
                        *p = fin;
                        if code.get(*p) == Some(&0xA1) { *p += 1; *p = fin_du_bloc(&code, p)?; }
                        return Ok(Flux::Suite);
                    }
                    r => r?,
                };
                let mut f = if oui { self.liste(c, *p, fin)? } else { Flux::Suite };
                *p = fin;
                if code.get(*p) == Some(&0xA1) {
                    *p += 1;
                    let fin = fin_du_bloc(&code, p)?;
                    if !oui { f = self.liste(c, *p, fin)?; }
                    *p = fin;
                }
                return Ok(f);
            }
            0xA1 => *p = fin_du_bloc(&code, p)?,
            0xA2 => {
                let fin = fin_du_bloc(&code, p)?;
                let debut = *p;
                loop {
                    self.pas()?;
                    let mut q = debut;
                    if !self.vrai(c, &mut q)? { break; }
                    match self.liste(c, q, fin)? { Flux::Sort => break, f @ Flux::Retour(_) => return Ok(f), _ => {} }
                }
                *p = fin;
            }
            0xA3 | 0xCC => {}
            0xA4 => { let v = self.expression(c, p)?; return Ok(Flux::Retour(v)); }
            0xA5 => return Ok(Flux::Sort),
            0x5B => return self.instruction_etendue(c, p, depart),
            _ => { *p = depart; self.expression(c, p)?; }
        }
        Ok(Flux::Suite)
    }

    /// Les instructions precedees de 0x5B : surtout des declarations.
    fn instruction_etendue(&mut self, c: &mut Cadre, p: &mut usize, depart: usize) -> Res<Flux> {
        let code = c.code.clone();
        match octet(&code, p)? {
            0x01 => { let n = nom(&code, p)?; octet(&code, p)?; self.pose(c, &n, Objet::Autre)?; }
            0x02 => { let n = nom(&code, p)?; self.pose(c, &n, Objet::Autre)?; }
            0x13 => {
                let o = self.tampon_ici(c, p)?;
                let bit = self.entier_ici(c, p)? as usize;
                let bits = self.entier_ici(c, p)? as usize;
                let n = nom(&code, p)?;
                let champ = self.champ_de_tampon(o, bit, bits)?;
                self.pose(c, &n, Objet::Champ(champ))?;
            }
            // `Fatal` : le programme dit que la machine est en danger.
            0x32 => return Err(Erreur::Refuse),
            0x80 => {
                let n = nom(&code, p)?;
                let espace = match octet(&code, p)? { 0 => Espace::Memoire, 1 => Espace::Ports, 2 => Espace::Pci, 3 => Espace::Embarque, 5 => Espace::Cmos, e => Espace::Autre(e) };
                let (base, octets) = (self.entier_ici(c, p)?, self.entier_ici(c, p)?);
                self.pose(c, &n, Objet::Region { espace, base, octets })?;
            }
            0x81 => {
                let fin = fin_du_bloc(&code, p)?;
                let region = nom(&code, p)?;
                let region = self.trouve(c, &region);
                let drapeaux = octet(&code, p)?;
                // Une region inconnue rend ses champs inconnus, pas la table illisible.
                if let Some(r) = region { self.champs(c, *p, fin, drapeaux, &|| Source::Region(r.clone()))?; }
                *p = fin;
            }
            0x86 => {
                let fin = fin_du_bloc(&code, p)?;
                let (index, donnee) = (nom(&code, p)?, nom(&code, p)?);
                let (index, donnee) = (self.trouve(c, &index), self.trouve(c, &donnee));
                let drapeaux = octet(&code, p)?;
                if let (Some(i), Some(d)) = (index, donnee) {
                    self.champs(c, *p, fin, drapeaux, &|| Source::Registre { index: i.clone(), donnee: d.clone() })?;
                }
                *p = fin;
            }
            0x87 => {
                let fin = fin_du_bloc(&code, p)?;
                let (region, registre) = (nom(&code, p)?, nom(&code, p)?);
                let (region, registre) = (self.trouve(c, &region), self.trouve(c, &registre));
                let valeur = self.entier_ici(c, p)?;
                let drapeaux = octet(&code, p)?;
                if let (Some(region), Some(registre)) = (region, registre) {
                    self.champs(c, *p, fin, drapeaux, &|| Source::Page { region: region.clone(), registre: registre.clone(), valeur })?;
                }
                *p = fin;
            }
            o @ 0x82..=0x85 => {
                let fin = fin_du_bloc(&code, p)?;
                let n = nom(&code, p)?;
                nombre(&code, p, match o { 0x83 => 6, 0x84 => 3, _ => 0 })?;
                let portee = self.pose(c, &n, if o == 0x82 { Objet::Appareil } else { Objet::Autre })?;
                return self.etage(c, portee, p, fin);
            }
            0x88 => {
                let n = nom(&code, p)?;
                for _ in 0..3 { self.expression(c, p)?; }
                self.pose(c, &n, Objet::Autre)?;
            }
            _ => { *p = depart; self.expression(c, p)?; }
        }
        Ok(Flux::Suite)
    }

    fn champs(&mut self, c: &mut Cadre, mut p: usize, fin: usize, mut drapeaux: u8, source: &dyn Fn() -> Source) -> Res<()> {
        let code = c.code.clone();
        let mut bit = 0usize;
        while p < fin {
            self.pas()?;
            match code[p] {
                0 => { p += 1; bit += taille(&code, &mut p)?; }
                1 => { p += 1; drapeaux = drapeaux & 0xF0 | octet(&code, &mut p)? & 15; octet(&code, &mut p)?; }
                2 => {
                    p += 1;
                    if code.get(p) == Some(&0x11) { p += 1; p = fin_du_bloc(&code, &mut p)?; } else { nom(&code, &mut p)?; }
                }
                3 => { p += 1; nombre(&code, &mut p, 3)?; }
                _ => {
                    let n = nom(&code, &mut p)?;
                    let bits = taille(&code, &mut p)?;
                    // Un champ peut nommer toute une zone : seule sa lecture est bornee.
                    self.pose(c, &n, Objet::Champ(Rc::new(Champ { source: source(), bit, bits, drapeaux })))?;
                    bit += bits;
                }
            }
        }
        Ok(())
    }

    fn cree_champ(&mut self, c: &mut Cadre, p: &mut usize, bits: usize) -> Res<()> {
        let o = self.tampon_ici(c, p)?;
        let rang = self.entier_ici(c, p)? as usize;
        let n = nom(&c.code, p)?;
        let bit = if bits == 1 { rang } else { rang.checked_mul(8).ok_or(Erreur::Abimee)? };
        let champ = self.champ_de_tampon(o, bit, bits)?;
        self.pose(c, &n, Objet::Champ(champ)).map(|_| ())
    }

    // --- Les expressions --------------------------------------------------------------

    fn operande(&mut self, c: &mut Cadre, p: &mut usize) -> Res<Valeur> { let v = self.expression(c, p)?; self.suit(v) }
    fn entier_ici(&mut self, c: &mut Cadre, p: &mut usize) -> Res<u64> { Ok(self.operande(c, p)?.entier().ok_or(Erreur::Genre)? & self.masque) }
    fn tampon_ici(&mut self, c: &mut Cadre, p: &mut usize) -> Res<Octets> {
        match self.operande(c, p)? { Valeur::Tampon(o) | Valeur::Texte(o) => Ok(o), _ => Err(Erreur::Genre) }
    }

    fn expression(&mut self, c: &mut Cadre, p: &mut usize) -> Res<Valeur> { self.plonge(|m| m.evalue_ici(c, p)) }

    /// Deux nombres, une operation, une cible.
    fn calcul(&mut self, c: &mut Cadre, p: &mut usize, f: impl FnOnce(u64, u64) -> Res<u64>) -> Res<Valeur> {
        let (a, b) = (self.entier_ici(c, p)?, self.entier_ici(c, p)?);
        let v = f(a, b)?;
        self.rend(c, p, Valeur::Entier(v & self.masque))
    }

    /// Range dans la cible qui suit, et rend la meme valeur.
    fn rend(&mut self, c: &mut Cadre, p: &mut usize, v: Valeur) -> Res<Valeur> {
        let cible = self.cible(c, p)?;
        self.range(c, &cible, v.clone())?;
        Ok(v)
    }

    fn oui(&self, b: bool) -> Valeur { Valeur::Entier(if b { self.masque } else { 0 }) }

    fn compare(&mut self, c: &mut Cadre, p: &mut usize, f: fn(core::cmp::Ordering) -> bool) -> Res<Valeur> {
        let (a, b) = (self.operande(c, p)?, self.operande(c, p)?);
        let ordre = match (&a, &b) {
            (Valeur::Texte(a), Valeur::Texte(b)) | (Valeur::Tampon(a), Valeur::Tampon(b)) => a.borrow().cmp(&*b.borrow()),
            _ => (a.entier().ok_or(Erreur::Genre)? & self.masque).cmp(&(b.entier().ok_or(Erreur::Genre)? & self.masque)),
        };
        Ok(self.oui(f(ordre)))
    }

    fn evalue_ici(&mut self, c: &mut Cadre, p: &mut usize) -> Res<Valeur> {
        use core::cmp::Ordering::{Equal, Greater, Less};
        self.pas()?;
        let code = c.code.clone();
        let o = *code.get(*p).ok_or(Erreur::Abimee)?;
        if commence_un_nom(o) { return self.nomme(c, p); }
        *p += 1;
        let entier = Valeur::Entier;
        Ok(match o {
            0x00 => entier(0),
            0x01 => entier(1),
            0xFF => entier(self.masque),
            0x0A => entier(nombre(&code, p, 1)?),
            0x0B => entier(nombre(&code, p, 2)?),
            0x0C => entier(nombre(&code, p, 4)?),
            0x0E => entier(nombre(&code, p, 8)?),
            0x0D => {
                let n = code[*p..].iter().position(|&b| b == 0).ok_or(Erreur::Abimee)?;
                let t = code[*p..*p + n].to_vec();
                *p += n + 1;
                Valeur::Texte(octets(t))
            }
            0x60..=0x67 => match &c.locaux[o as usize - 0x60] { Valeur::Variable(v) => v.borrow().clone(), v => v.clone() },
            0x68..=0x6E => c.args[o as usize - 0x68].clone(),
            0x72 => self.calcul(c, p, |a, b| Ok(a.wrapping_add(b)))?,
            0x74 => self.calcul(c, p, |a, b| Ok(a.wrapping_sub(b)))?,
            0x77 => self.calcul(c, p, |a, b| Ok(a.wrapping_mul(b)))?,
            0x79 => self.calcul(c, p, |a, b| Ok(if b < 64 { a << b } else { 0 }))?,
            0x7A => self.calcul(c, p, |a, b| Ok(if b < 64 { a >> b } else { 0 }))?,
            0x7B => self.calcul(c, p, |a, b| Ok(a & b))?,
            0x7C => self.calcul(c, p, |a, b| Ok(!(a & b)))?,
            0x7D => self.calcul(c, p, |a, b| Ok(a | b))?,
            0x7E => self.calcul(c, p, |a, b| Ok(!(a | b)))?,
            0x7F => self.calcul(c, p, |a, b| Ok(a ^ b))?,
            0x85 => self.calcul(c, p, |a, b| a.checked_rem(b).ok_or(Erreur::Abimee))?,
            0x80 => { let n = self.entier_ici(c, p)?; self.rend(c, p, entier(!n & self.masque))? }
            0x81 => { let n = self.entier_ici(c, p)?; self.rend(c, p, entier(64 - n.leading_zeros() as u64))? }
            0x82 => { let n = self.entier_ici(c, p)?; self.rend(c, p, entier(if n == 0 { 0 } else { n.trailing_zeros() as u64 + 1 }))? }
            0x90 => { let (a, b) = (self.vrai(c, p)?, self.vrai(c, p)?); self.oui(a && b) }
            0x91 => { let (a, b) = (self.vrai(c, p)?, self.vrai(c, p)?); self.oui(a || b) }
            0x92 => { let a = self.vrai(c, p)?; self.oui(!a) }
            0x93 => self.compare(c, p, |o| o == Equal)?,
            0x94 => self.compare(c, p, |o| o == Greater)?,
            0x95 => self.compare(c, p, |o| o == Less)?,
            0x11..=0x13 | 0x73 | 0x84 | 0x96..=0x99 | 0x9C | 0x9E => self.assemble(c, p, o)?,
            0x5B => self.expression_etendue(c, p)?,
            _ => self.manipule(c, p, o)?,
        })
    }

    /// Tampons, paquets, textes : ce qui fabrique une donnee.
    fn assemble(&mut self, c: &mut Cadre, p: &mut usize, o: u8) -> Res<Valeur> {
        let code = c.code.clone();
        let v = match o {
            0x11 => {
                let fin = fin_du_bloc(&code, p)?;
                let n = self.entier_ici(c, p)? as usize;
                let initial = code.get(*p..fin).ok_or(Erreur::Abimee)?;
                if n > TAILLE_MAX || initial.len() > TAILLE_MAX { return Err(Erreur::Trop); }
                let mut v = vec![0; n.max(initial.len())];
                v[..initial.len()].copy_from_slice(initial);
                *p = fin;
                return Ok(Valeur::Tampon(octets(v)));
            }
            0x12 | 0x13 => {
                let fin = fin_du_bloc(&code, p)?;
                let n = if o == 0x12 { octet(&code, p)? as usize } else { self.entier_ici(c, p)? as usize };
                if n > 4096 { return Err(Erreur::Trop); }
                let mut v = Vec::new();
                while *p < fin && v.len() < n {
                    // Une donnee nommee entre par sa valeur du moment : son nom peut
                    // disparaitre avec la methode. Un appareil, une methode ou un
                    // nom encore inconnu entrent par leur nom.
                    v.push(if commence_un_nom(code[*p]) {
                        let e = nom(&code, p)?;
                        let n = self.trouve(c, &e).or_else(|| e.pose(&c.portee)).ok_or(Erreur::Absent)?;
                        match self.noms.get(&self.suit_alias(&n)) {
                            Some(Objet::Valeur(_) | Objet::Champ(_)) => self.valeur_de(&n, Vec::new()).and_then(|v| v.copie(8)).unwrap_or(Valeur::Nom(n)),
                            _ => Valeur::Nom(n),
                        }
                    } else { self.expression(c, p)? });
                }
                v.resize_with(n, || Valeur::Rien);
                *p = fin;
                return Ok(Valeur::paquet(v));
            }
            0x73 => {
                let (a, b) = (self.operande(c, p)?, self.operande(c, p)?);
                if matches!(a, Valeur::Texte(_)) {
                    Valeur::texte(&format!("{}{}", a.chaine().unwrap_or_default(), b.chaine().ok_or(Erreur::Genre)?))
                } else {
                    let n = if self.masque == u64::MAX { 8 } else { 4 };
                    let brut = |v: &Valeur| v.brut().map(|mut o| { if matches!(v, Valeur::Entier(_)) { o.truncate(n); } o }).ok_or(Erreur::Genre);
                    let mut t = brut(&a)?;
                    t.extend(brut(&b)?);
                    if t.len() > TAILLE_MAX { return Err(Erreur::Trop); }
                    Valeur::Tampon(octets(t))
                }
            }
            0x84 => {
                // Deux descriptions de ressources, une seule marque de fin.
                let (a, b) = (self.tampon_ici(c, p)?, self.tampon_ici(c, p)?);
                let sans = |o: &Octets| { let o = o.borrow(); o[..o.len() - if o.len() >= 2 && o[o.len() - 2] == 0x79 { 2 } else { 0 }].to_vec() };
                let mut t = sans(&a);
                t.extend(sans(&b));
                t.extend([0x79, 0]);
                if t.len() > TAILLE_MAX { return Err(Erreur::Trop); }
                Valeur::Tampon(octets(t))
            }
            0x96 => Valeur::Tampon(octets(self.operande(c, p)?.brut().ok_or(Erreur::Genre)?)),
            0x97 | 0x98 => {
                let v = self.operande(c, p)?;
                let ecrit = |n: u64| if o == 0x97 { format!("{n}") } else { format!("0x{n:X}") };
                let t = match &v {
                    Valeur::Entier(n) => ecrit(*n),
                    Valeur::Tampon(o) => { let l: Vec<String> = o.borrow().iter().map(|&b| ecrit(b as u64)).collect(); l.join(",") }
                    v => v.chaine().ok_or(Erreur::Genre)?,
                };
                Valeur::texte(&t)
            }
            0x99 => Valeur::Entier(self.entier_ici(c, p)?),
            0x9C => {
                let v = self.operande(c, p)?.brut().ok_or(Erreur::Genre)?;
                let n = (self.entier_ici(c, p)? as usize).min(v.len());
                let fin = v[..n].iter().position(|&b| b == 0).unwrap_or(n);
                Valeur::Texte(octets(v[..fin].to_vec()))
            }
            _ => {
                let v = self.operande(c, p)?;
                let (i, n) = (self.entier_ici(c, p)? as usize, self.entier_ici(c, p)? as usize);
                let b = v.brut().ok_or(Erreur::Genre)?;
                let debut = i.min(b.len());
                let t = octets(b[debut..debut.saturating_add(n).min(b.len())].to_vec());
                if matches!(v, Valeur::Texte(_)) { Valeur::Texte(t) } else { Valeur::Tampon(t) }
            }
        };
        self.rend(c, p, v)
    }

    /// Ranger, designer, mesurer.
    fn manipule(&mut self, c: &mut Cadre, p: &mut usize, o: u8) -> Res<Valeur> {
        let code = c.code.clone();
        let entier = Valeur::Entier;
        Ok(match o {
            0x70 => {
                let v = self.expression(c, p)?;
                let cible = self.cible(c, p)?;
                // Une reference ne se garde que dans une variable.
                let v = if matches!(cible, Cible::Local(_)) && matches!(v, Valeur::Case(..) | Valeur::Octet(..) | Valeur::Nom(_)) { v } else { self.suit(v)? };
                self.range(c, &cible, v.clone())?;
                v
            }
            0x71 => { let q = self.cible(c, p)?; self.reference(c, q) }
            0x75 | 0x76 => {
                let cible = self.cible(c, p)?;
                let n = self.lit_cible(c, &cible)?.entier().ok_or(Erreur::Genre)?;
                let v = entier(if o == 0x75 { n.wrapping_add(1) } else { n.wrapping_sub(1) } & self.masque);
                self.range(c, &cible, v.clone())?;
                v
            }
            0x78 => {
                let (a, b) = (self.entier_ici(c, p)?, self.entier_ici(c, p)?);
                if b == 0 { return Err(Erreur::Abimee); }
                self.rend(c, p, entier(a % b))?;
                self.rend(c, p, entier(a / b))?
            }
            0x83 => {
                let v = self.expression(c, p)?;
                match &v {
                    Valeur::Texte(_) => { let n = Chemin::lis(&v.chaine().unwrap_or_default()); self.valeur_de(&n, Vec::new())? }
                    _ => self.suit(v)?,
                }
            }
            0x87 => {
                let q = self.cible(c, p)?;
                entier(match self.lit_cible(c, &q)? {
                    Valeur::Texte(o) | Valeur::Tampon(o) => o.borrow().len(),
                    Valeur::Paquet(l) => l.borrow().len(),
                    _ => return Err(Erreur::Genre),
                } as u64)
            }
            0x88 => {
                let v = self.operande(c, p)?;
                let i = self.entier_ici(c, p)? as usize;
                let (r, n) = match v {
                    Valeur::Texte(o) | Valeur::Tampon(o) => { let n = o.borrow().len(); (Valeur::Octet(o, i), n) }
                    Valeur::Paquet(l) => { let n = l.borrow().len(); (Valeur::Case(l, i), n) }
                    _ => return Err(Erreur::Genre),
                };
                if i >= n { return Err(Erreur::Abimee); }
                match self.cible(c, p)? {
                    Cible::Rien => {}
                    Cible::Local(n) => c.locaux[n] = r.clone(),
                    q => self.range(c, &q, r.clone())?,
                }
                r
            }
            0x89 => {
                let l = self.operande(c, p)?.liste().ok_or(Erreur::Genre)?;
                let mut tests = [(0, 0); 2];
                for t in &mut tests { *t = (octet(&code, p)?, self.entier_ici(c, p)?); }
                let debut = self.entier_ici(c, p)? as usize;
                let passe = |v: u64, (op, n): (u8, u64)| match op { 0 => true, 1 => v == n, 2 => v <= n, 3 => v < n, 4 => v >= n, _ => v > n };
                let trouve = l.iter().enumerate().skip(debut).find(|(_, v)| v.entier().is_some_and(|v| tests.iter().all(|&t| passe(v, t))));
                entier(trouve.map_or(self.masque, |(i, _)| i as u64))
            }
            0x8E => {
                let q = self.cible(c, p)?;
                let n = match &q { Cible::Nom(n) | Cible::Vers(Valeur::Nom(n)) => Some(self.suit_alias(n)), _ => None };
                entier(match n.and_then(|n| self.noms.get(&n).cloned()) {
                    Some(Objet::Appareil) => 6,
                    Some(Objet::Methode { .. }) => 8,
                    Some(Objet::Region { .. }) => 10,
                    Some(Objet::Champ(_)) => 5,
                    Some(Objet::Autre) => 9,
                    Some(Objet::Valeur(v)) => v.genre(),
                    _ => self.lit_cible(c, &q)?.genre(),
                })
            }
            0x9D => {
                let v = self.operande(c, p)?;
                match self.cible(c, p)? {
                    // `CopyObject` change jusqu'au genre de ce qu'il remplace.
                    Cible::Nom(n) if matches!(self.noms.get(&n), Some(Objet::Valeur(_))) => { let v = v.copie(8)?; self.noms.insert(n, Objet::Valeur(v)); }
                    q => self.range(c, &q, v.clone())?,
                }
                v
            }
            o => return Err(Erreur::Inconnue(o as u16)),
        })
    }

    fn expression_etendue(&mut self, c: &mut Cadre, p: &mut usize) -> Res<Valeur> {
        let code = c.code.clone();
        let entier = Valeur::Entier;
        Ok(match octet(&code, p)? {
            0x12 => {
                let r = if commence_un_nom(*code.get(*p).ok_or(Erreur::Abimee)?) {
                    let e = nom(&code, p)?;
                    self.trouve(c, &e).map(Valeur::Nom)
                } else { let q = self.cible(c, p)?; Some(self.reference(c, q)) };
                let cible = self.cible(c, p)?;
                let existe = r.is_some();
                if let Some(r) = r { if let Cible::Local(n) = cible { c.locaux[n] = r } else { self.range(c, &cible, r)? } }
                self.oui(existe)
            }
            0x1F => { for _ in 0..6 { self.expression(c, p)?; } entier(0) }
            // Charger une table de plus : rien de ce qu'on lit ici n'en depend.
            0x20 => { nom(&code, p)?; self.cible(c, p)?; entier(0) }
            0x21 => { let n = self.entier_ici(c, p)?; self.materiel.dort(n.min(100)); Valeur::Rien }
            0x22 => { let n = self.entier_ici(c, p)?; self.materiel.dort(n.min(100) * 1000); Valeur::Rien }
            // Un seul fil execute ce programme : un verrou est toujours libre.
            0x23 => { self.cible(c, p)?; nombre(&code, p, 2)?; entier(0) }
            0x24 | 0x26 | 0x27 => { self.cible(c, p)?; Valeur::Rien }
            0x25 => { self.cible(c, p)?; self.expression(c, p)?; entier(0) }
            0x28 => {
                let n = self.entier_ici(c, p)?;
                let v = (0..16).rev().fold(0u64, |v, i| v.wrapping_mul(10).wrapping_add(n >> (4 * i) & 15));
                self.rend(c, p, entier(v))?
            }
            0x29 => {
                let mut n = self.entier_ici(c, p)?;
                let mut v = 0;
                for i in 0..16 { v |= (n % 10) << (4 * i); n /= 10; }
                self.rend(c, p, entier(v & self.masque))?
            }
            0x30 => entier(2),
            0x31 => Valeur::Rien,
            0x33 => entier(self.materiel.horloge()),
            o => return Err(Erreur::Inconnue(0x5B00 | o as u16)),
        })
    }

    /// `RefOf` d'une variable : ce qu'elle partage deja avec d'autres suffit.
    fn reference(&mut self, c: &mut Cadre, q: Cible) -> Valeur {
        match q {
            // La variable et sa reference partagent desormais la meme case.
            Cible::Local(n) => {
                if !matches!(c.locaux[n], Valeur::Variable(_)) { c.locaux[n] = Valeur::Variable(Rc::new(core::cell::RefCell::new(c.locaux[n].clone()))); }
                c.locaux[n].clone()
            }
            Cible::Arg(n) => c.args[n].clone(), Cible::Nom(n) => Valeur::Nom(n), Cible::Vers(v) => v, Cible::Rien => Valeur::Rien,
        }
    }

    /// Un nom dans une expression : une valeur, ou l'appel d'une methode.
    fn nomme(&mut self, c: &mut Cadre, p: &mut usize) -> Res<Valeur> {
        let e = nom(&c.code, p)?;
        let Some(chemin) = self.trouve(c, &e) else {
            if e.segs == [*b"_OSI"] {
                // Les tables ne connaissent que Windows ; toute autre reponse
                // laisse la moitie des portables dans un mode degrade.
                let quoi = self.operande(c, p)?.chaine().unwrap_or_default();
                return Ok(self.oui(quoi.starts_with("Windows 20")));
            }
            return Err(Erreur::Absent);
        };
        let chemin = self.suit_alias(&chemin);
        let n = if let Some(Objet::Methode { args, .. }) = self.noms.get(&chemin) { *args as usize } else { 0 };
        let mut args = Vec::with_capacity(n);
        for _ in 0..n { args.push(self.expression(c, p)?); }
        self.valeur_de(&chemin, args)
    }
}
