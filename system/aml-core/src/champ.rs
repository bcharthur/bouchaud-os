//! Les champs : des bits nommes d'une region de la machine, ou d'un tampon.

use crate::{valeur::{octets, Octets, Valeur}, Chemin, Erreur, Espace, Machine, Materiel, Objet, Res};
use alloc::{rc::Rc, vec, vec::Vec};

pub enum Source {
    Region(Chemin),
    /// Un registre choisit la page, puis le champ se lit normalement.
    Page { region: Chemin, registre: Chemin, valeur: u64 },
    /// On ecrit ou lire dans un registre, et un second rend la donnee.
    Registre { index: Chemin, donnee: Chemin },
    Tampon(Octets),
}

pub struct Champ { pub source: Source, pub bit: usize, pub bits: usize, pub drapeaux: u8 }

impl Champ {
    /// Octets lus d'un coup.
    fn largeur(&self) -> usize { match self.drapeaux & 15 { 2 => 2, 3 => 4, 4 => 8, _ => 1 } }
}

impl<M: Materiel> Machine<M> {
    /// L'adresse PCI de l'appareil qui declare `region`.
    fn appareil_pci(&mut self, region: &Chemin) -> Res<u64> {
        let mut adresses: Vec<u64> = Vec::new();
        let mut ou = region.parent();
        while let Some(a) = ou {
            if self.porte_racine_pci(&a) {
                let mut bus = self.entier_libre(&a.plus("_BBN")).unwrap_or(0);
                while let Some(adr) = adresses.pop() {
                    let ici = bus << 20 | (adr >> 16 & 31) << 15 | (adr & 7) << 12;
                    if adresses.is_empty() { return Ok(ici); }
                    // Un pont : l'appareil est sur le bus qu'il porte.
                    bus = self.materiel.lit(Espace::Pci, ici | 0x19, 1).ok_or(Erreur::Refuse)?;
                }
                return Ok(bus << 20);
            }
            if let Some(adr) = self.entier_libre(&a.plus("_ADR")) { adresses.push(adr); }
            ou = a.parent();
        }
        Err(Erreur::Absent)
    }

    fn porte_racine_pci(&mut self, a: &Chemin) -> bool {
        ["_HID", "_CID"].iter().any(|n| {
            let c = a.plus(n);
            // 0x030AD041 : PNP0A03 ; 0x080AD041 : PNP0A08.
            self.entier_libre(&c).is_some_and(|n| [0x030A_D041, 0x080A_D041].contains(&n))
        })
    }

    /// Sans remettre a zero ce que l'appel en cours a deja depense.
    fn entier_libre(&mut self, c: &Chemin) -> Option<u64> {
        if !self.existe(c) { return None; }
        self.valeur_de(c, Vec::new()).ok()?.entier()
    }

    fn acces(&mut self, region: &Chemin, decalage: u64, octets: usize, ecrit: Option<u64>) -> Res<u64> {
        let Some(Objet::Region { espace, base, octets: taille }) = self.noms.get(region).cloned() else { return Err(Erreur::Genre) };
        // Un champ ne sort jamais de sa region, meme si la table le dit.
        if decalage.checked_add(octets as u64).is_none_or(|fin| fin > taille.next_multiple_of(octets as u64)) { return Err(Erreur::Abimee); }
        let base = if espace == Espace::Pci { self.appareil_pci(region)? | base } else { base };
        let adresse = base.checked_add(decalage).ok_or(Erreur::Abimee)?;
        match ecrit {
            Some(v) => if self.materiel.ecrit(espace, adresse, octets as u8, v) { Ok(0) } else { Err(Erreur::Refuse) },
            None => self.materiel.lit(espace, adresse, octets as u8).ok_or(Erreur::Refuse),
        }
    }

    /// Une unite d'acces du champ, lue ou ecrite.
    fn unite(&mut self, c: &Champ, rang: usize, ecrit: Option<u64>) -> Res<u64> {
        let l = c.largeur();
        match &c.source {
            Source::Region(r) => self.acces(r, (rang * l) as u64, l, ecrit),
            Source::Page { region, registre, valeur } => {
                self.ecrit_nom(registre, Valeur::Entier(*valeur))?;
                self.acces(region, (rang * l) as u64, l, ecrit)
            }
            Source::Registre { index, donnee } => {
                self.ecrit_nom(index, Valeur::Entier((rang * l) as u64))?;
                match ecrit {
                    Some(v) => self.ecrit_nom(donnee, Valeur::Entier(v)).map(|()| 0),
                    None => self.valeur_de(donnee, Vec::new())?.entier().ok_or(Erreur::Genre),
                }
            }
            Source::Tampon(o) => {
                let mut o = o.borrow_mut();
                let case = o.get_mut(rang).ok_or(Erreur::Abimee)?;
                if let Some(v) = ecrit { *case = v as u8; }
                Ok(*case as u64)
            }
        }
    }

    pub(crate) fn lit_champ(&mut self, c: &Champ) -> Res<Valeur> { self.plonge(|m| m.lit_les_bits(c)) }
    pub(crate) fn ecrit_champ(&mut self, c: &Champ, v: &Valeur) -> Res<()> { self.plonge(|m| m.ecrit_les_bits(c, v)) }

    fn lit_les_bits(&mut self, c: &Champ) -> Res<Valeur> {
        if c.bits > 8 * crate::valeur::TAILLE_MAX { return Err(Erreur::Trop); }
        let u = c.largeur() * 8;
        let mut r = vec![0u8; c.bits.div_ceil(8)];
        let mut fait = 0;
        while fait < c.bits {
            let (rang, dedans) = ((c.bit + fait) / u, (c.bit + fait) % u);
            let v = self.unite(c, rang, None)? >> dedans;
            let n = (u - dedans).min(c.bits - fait);
            for b in 0..n { if v >> b & 1 != 0 { r[(fait + b) / 8] |= 1 << ((fait + b) % 8); } }
            fait += n;
        }
        // Un champ de tampon large est un tampon ; un champ court, un nombre.
        if c.bits > 64 { return Ok(Valeur::Tampon(octets(r))); }
        Ok(Valeur::Entier(Valeur::Tampon(octets(r)).entier().unwrap_or(0)))
    }

    fn ecrit_les_bits(&mut self, c: &Champ, v: &Valeur) -> Res<()> {
        if c.bits > 8 * crate::valeur::TAILLE_MAX { return Err(Erreur::Trop); }
        let o = v.brut().ok_or(Erreur::Genre)?;
        let u = c.largeur() * 8;
        let mut fait = 0;
        while fait < c.bits {
            let (rang, dedans) = ((c.bit + fait) / u, (c.bit + fait) % u);
            let n = (u - dedans).min(c.bits - fait);
            let (mut neuf, mut masque) = (0u64, 0u64);
            for b in 0..n {
                masque |= 1 << (dedans + b);
                if o.get((fait + b) / 8).is_some_and(|x| x >> ((fait + b) % 8) & 1 != 0) { neuf |= 1 << (dedans + b); }
            }
            // Les voisins : gardes, mis a un ou mis a zero, selon la table.
            let autour = if n == u { 0 } else {
                match c.drapeaux >> 5 & 3 { 1 => u64::MAX, 2 => 0, _ => self.unite(c, rang, None)? }
            };
            let toute = if u == 64 { u64::MAX } else { (1 << u) - 1 };
            self.unite(c, rang, Some((autour & !masque | neuf) & toute))?;
            fait += n;
        }
        Ok(())
    }

    pub(crate) fn champ_de_tampon(&self, o: Octets, bit: usize, bits: usize) -> Res<Rc<Champ>> {
        if bits == 0 || bit.checked_add(bits).is_none_or(|fin| fin > o.borrow().len() * 8) { return Err(Erreur::Abimee); }
        Ok(Rc::new(Champ { source: Source::Tampon(o), bit, bits, drapeaux: 0 }))
    }
}
