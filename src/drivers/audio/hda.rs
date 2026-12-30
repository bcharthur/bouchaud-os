// SPDX-License-Identifier: MIT
// Derive du flux du pilote HDA de Haiku (MIT, Haiku Inc.) : voir THIRD_PARTY_LICENSES/haiku-hda-MIT.txt.
//! Pilote Intel High Definition Audio (BOUCHAUD_HDA_V1).
//!
//! Sortie PCM sur le Trigkey (codec Realtek, controleur AMD/Intel HDA) et sur
//! `-device intel-hda -device hda-duplex` de QEMU.
//!
//! # Provenance
//!
//! Le deroulement -- reset du controleur, anneaux CORB/RIRB, enumeration des
//! widgets du codec, recherche d'un chemin DAC -> broche de sortie, mise sous
//! tension et demutage, flux de sortie sur une liste de descripteurs cyclique --
//! suit le pilote HDA de Haiku (`src/add-ons/kernel/drivers/audio/hda/`,
//! Copyright 2007-2012 Haiku, Inc., MIT ; auteurs Ithamar Adema, Axel Doerfler),
//! reecrit en Rust `no_std` et reduit a la lecture PCM. Aucun code n'est copie
//! tel quel. Les constantes de registres et de verbes sont celles de la
//! specification Intel HDA 1.0a. Notice : `THIRD_PARTY_NOTICES.md`.
//!
//! # Ce que ce pilote fait, et ne fait pas
//!
//! Il fait : un flux de sortie 48 kHz, 16 bits, stereo, en tampon CYCLIQUE
//! (contrairement a l'AC'97, qui s'arrete au dernier descripteur valide) ; le
//! silence est ecrit dans ce qui a ete joue, de sorte qu'une panne du
//! producteur ne rejoue pas de son perime plus d'un tour d'anneau.
//! Il ne fait pas : entree (micro), interruptions (la position se lit par
//! `LPIB`), le son numerique (HDMI/DisplayPort), le changement de sortie quand
//! on branche une prise apres l'initialisation.

use core::ptr::{read_volatile, write_volatile};

use alloc::{collections::VecDeque, vec::Vec};

use crate::arch::x86_64::pci::{self, Bar};
use crate::kernel::sync::SleepMutex;
use crate::kernel::{dmesg, memory};

// --- Registres du controleur (BAR0, memoire) ---------------------------------
const GCAP: usize = 0x00;
const GCTL: usize = 0x08;
const STATESTS: usize = 0x0E;
const CORBLBASE: usize = 0x40;
const CORBUBASE: usize = 0x44;
const CORBWP: usize = 0x48;
const CORBRP: usize = 0x4A;
const CORBCTL: usize = 0x4C;
const CORBSIZE: usize = 0x4E;
const RIRBLBASE: usize = 0x50;
const RIRBUBASE: usize = 0x54;
const RIRBWP: usize = 0x58;
const RINTCNT: usize = 0x5A;
const RIRBCTL: usize = 0x5C;
const RIRBSIZE: usize = 0x5E;
const SD_BASE: usize = 0x80;
const SD_TAILLE: usize = 0x20;

// Registres d'un descripteur de flux (relatifs a son debut).
const SD_CTL: usize = 0x00;
const SD_CTL_TAG: usize = 0x02;
const SD_LPIB: usize = 0x04;
const SD_CBL: usize = 0x08;
const SD_LVI: usize = 0x0C;
const SD_FMT: usize = 0x12;
const SD_BDPL: usize = 0x18;
const SD_BDPU: usize = 0x1C;

// --- Verbes (specification HDA, 12 bits sauf indication) ----------------------
const V_PARAM: u32 = 0xF00;
const V_CONN_SEL_GET: u32 = 0xF01;
const V_CONN_LIST: u32 = 0xF02;
const V_CONN_SEL: u32 = 0x701;
const V_POWER: u32 = 0x705;
const V_STREAM: u32 = 0x706;
const V_PIN_CTL: u32 = 0x707;
const V_EAPD: u32 = 0x70C;
/// Convertisseur numerique : bit 0, emission activee.
const V_NUMERIQUE: u32 = 0x70D;
const V_PIN_CONFIG: u32 = 0xF1C;
const V_PIN_SENSE: u32 = 0xF09;
/// Demande a la broche de mesurer sa prise.
const V_PIN_SENSE_LANCE: u32 = 0x709;
// Verbes a 4 bits et charge de 16 bits.
const V_FORMAT: u32 = 0x2;
const V_AMP: u32 = 0x3;

// Parametres.
const P_NOEUDS: u32 = 0x04;
const P_TYPE_FG: u32 = 0x05;
const P_CAPS_WIDGET: u32 = 0x09;
const P_CAPS_BROCHE: u32 = 0x0C;
const P_AMP_ENTREE: u32 = 0x0D;
const P_LONGUEUR_CONN: u32 = 0x0E;
const P_AMP_SORTIE: u32 = 0x12;

// Types de widget.
const W_SORTIE: u8 = 0x0;
const W_MIXEUR: u8 = 0x2;
const W_SELECTEUR: u8 = 0x3;
const W_BROCHE: u8 = 0x4;

// --- Format et anneau ---------------------------------------------------------

/// Frequence native du pilote.
pub const FREQUENCE_NATIVE: u32 = 48000;
/// Octets par fragment : 1024 trames (~21 ms).
const OCTETS_PAR_FRAGMENT: usize = 4096;
const FRAGMENTS: usize = 32;
const OCTETS_ANNEAU: usize = OCTETS_PAR_FRAGMENT * FRAGMENTS;
const OCTETS_PAR_TRAME: usize = 4;
/// Avance donnee au materiel au demarrage et apres un sous-debit : ~21 ms.
const MARGE_TRAMES: usize = 1024;
/// Format 48 kHz, 16 bits, 2 voies.
const FORMAT_48K_16B_STEREO: u16 = 0x0011;
/// Numero de flux affecte a la sortie.
const TAG_FLUX: u8 = 1;

struct Widget {
    nid: u8,
    typ: u8,
    connexions: Vec<u8>,
    caps: u32,
}

use crate::drivers::ac97::SILENCE;
use crate::drivers::hda_choix::{self as choix, Broche, Genre};

struct Hda {
    widgets: Vec<Widget>,
    prises: Vec<(u8, Broche)>,
    preference: Option<u8>,
    phase: u8,
    candidat: Option<u8>,
    pret: bool,
    mmio: *mut u8,
    /// Adresse du codec (0..15) et noeud du DAC choisi.
    codec: u8,
    dac: u8,
    /// Broche de sortie choisie, et identite PCI du controleur.
    broche: u8,
    pci: (u16, u16),
    /// Noeud dont l'amplificateur de sortie regle le volume, et sa course
    /// (nombre de pas) ; 0 pas = aucun amplificateur reglable.
    noeud_volume: u8,
    pas_volume: u32,
    /// Volume 0..=100 et sourdine.
    volume: u8,
    muet: bool,
    corb: *mut u32,
    rirb: *mut u64,
    rirb_rp: u16,
    bdl: *mut u32,
    anneau: *mut u8,
    sd: usize,
    // Etat du producteur (octets absolus depuis le debut du flux).
    ecrit_abs: u64,
    joue_abs: u64,
    zero_abs: u64,
    lpib_precedent: u32,
    en_lecture: bool,
    frequence: u32,
    voies: u8,
    bits: u8,
    echantillons_joues: u64,
    miroir: Option<Miroir>,
}

/// BOUCHAUD_SON_ENCEINTE_V1 : le son part vers une enceinte Bluetooth. La carte
/// joue du silence et reste l'horloge ; ce qu'elle aurait joue, a l'instant ou
/// elle l'aurait joue, attend l'enceinte.
struct Miroir { anneau: Vec<u8>, joues: VecDeque<u8> }

/// Une enceinte qui ne suit plus perd du son, elle ne prend pas de retard.
const MIROIR_MAX: usize = FREQUENCE_NATIVE as usize * OCTETS_PAR_TRAME / 4;

unsafe impl Send for Hda {}

static ETAT: SleepMutex<Hda> = SleepMutex::new(Hda {
    pret: false,
    mmio: core::ptr::null_mut(),
    codec: 0,
    dac: 0,
    broche: 0,
    widgets: Vec::new(),
    prises: Vec::new(),
    phase: 0,
    preference: None,
    candidat: None,
    pci: (0, 0),
    noeud_volume: 0,
    pas_volume: 0,
    volume: 75,
    muet: false,
    corb: core::ptr::null_mut(),
    rirb: core::ptr::null_mut(),
    rirb_rp: 0,
    bdl: core::ptr::null_mut(),
    anneau: core::ptr::null_mut(),
    sd: 0,
    ecrit_abs: 0,
    joue_abs: 0,
    zero_abs: 0,
    lpib_precedent: 0,
    en_lecture: false,
    frequence: 48000,
    voies: 2,
    bits: 16,
    echantillons_joues: 0,
    miroir: None,
});

fn attend_us(us: u64) {
    let fin = crate::kernel::timer::monotonic_ns() + us * 1000;
    while crate::kernel::timer::monotonic_ns() < fin {
        core::hint::spin_loop();
    }
}

impl Hda {
    unsafe fn r8(&self, o: usize) -> u8 { read_volatile(self.mmio.add(o)) }
    unsafe fn r16(&self, o: usize) -> u16 { read_volatile(self.mmio.add(o) as *const u16) }
    unsafe fn r32(&self, o: usize) -> u32 { read_volatile(self.mmio.add(o) as *const u32) }
    unsafe fn w8(&self, o: usize, v: u8) { write_volatile(self.mmio.add(o), v) }
    unsafe fn w16(&self, o: usize, v: u16) { write_volatile(self.mmio.add(o) as *mut u16, v) }
    unsafe fn w32(&self, o: usize, v: u32) { write_volatile(self.mmio.add(o) as *mut u32, v) }

    /// Attend qu'un registre 32 bits masque vaille `attendu` (au plus 100 ms).
    unsafe fn attend_bit(&self, o: usize, masque: u32, attendu: u32) -> bool {
        let fin = crate::kernel::timer::monotonic_ns() + 100_000_000;
        while crate::kernel::timer::monotonic_ns() < fin {
            if self.r32(o) & masque == attendu {
                return true;
            }
            core::hint::spin_loop();
        }
        false
    }

    /// Envoie un verbe au codec et rend sa reponse (CORB -> RIRB, par scrutation).
    unsafe fn verbe(&mut self, nid: u8, verbe20: u32) -> Option<u32> {
        let mot = ((self.codec as u32) << 28) | ((nid as u32) << 20) | (verbe20 & 0xF_FFFF);
        let wp = ((self.r16(CORBWP) & 0xFF) + 1) & 0xFF;
        write_volatile(self.corb.add(wp as usize), mot);
        self.w16(CORBWP, wp);
        let fin = crate::kernel::timer::monotonic_ns() + 100_000_000;
        loop {
            let rwp = self.r16(RIRBWP) & 0xFF;
            if rwp != self.rirb_rp {
                self.rirb_rp = (self.rirb_rp + 1) & 0xFF;
                self.w8(0x5D, 0x05); // RIRBSTS : acquitte RINTFL/RIRBOIS
                self.w8(0x4D, 0x01); // CORBSTS : acquitte CMEI
                let r = read_volatile(self.rirb.add(self.rirb_rp as usize));
                // Bit 4 de la partie haute : reponse non sollicitee, ignoree.
                if (r >> 32) & 0x10 != 0 {
                    continue;
                }
                return Some(r as u32);
            }
            if crate::kernel::timer::monotonic_ns() > fin {
                crate::serial_println!("[kernel] hda: verbe {:#010x} sans reponse (corbwp={:#x} corbrp={:#x} rirbwp={:#x} corbctl={:#x} rirbctl={:#x} corbsts={:#x} rirbsts={:#x})",
                    mot, self.r16(CORBWP), self.r16(CORBRP), self.r16(RIRBWP), self.r8(CORBCTL), self.r8(RIRBCTL), self.r8(0x4D), self.r8(0x5D));
                return None;
            }
            core::hint::spin_loop();
        }
    }

    unsafe fn param(&mut self, nid: u8, p: u32) -> u32 {
        self.verbe(nid, (V_PARAM << 8) | p).unwrap_or(0)
    }

    unsafe fn v12(&mut self, nid: u8, verbe: u32, charge: u32) {
        let _ = self.verbe(nid, (verbe << 8) | (charge & 0xFF));
    }

    unsafe fn v16(&mut self, nid: u8, verbe: u32, charge: u32) {
        let _ = self.verbe(nid, (verbe << 16) | (charge & 0xFFFF));
    }

    /// Liste de connexions d'un widget (entrees possibles), plages developpees.
    unsafe fn connexions(&mut self, nid: u8) -> Vec<u8> {
        let mut liste = Vec::new();
        let lg = self.param(nid, P_LONGUEUR_CONN);
        let longue = lg & 0x80 != 0;
        let n = (lg & 0x7F) as usize;
        let par_mot = if longue { 2 } else { 4 };
        let mut i = 0;
        let mut precedent = 0u32;
        while i < n {
            let mot = self.verbe(nid, (V_CONN_LIST << 8) | i as u32).unwrap_or(0);
            for k in 0..par_mot {
                if i + k >= n {
                    break;
                }
                let (valeur, plage) = if longue {
                    ((mot >> (16 * k)) & 0x7FFF, (mot >> (16 * k)) & 0x8000 != 0)
                } else {
                    ((mot >> (8 * k)) & 0x7F, (mot >> (8 * k)) & 0x80 != 0)
                };
                if plage {
                    for x in (precedent + 1)..=valeur {
                        if liste.len() < 32 {
                            liste.push(x as u8);
                        }
                    }
                } else if liste.len() < 32 {
                    liste.push(valeur as u8);
                }
                precedent = valeur;
            }
            i += par_mot;
        }
        liste
    }

    /// Enumere les widgets du groupe de fonction audio du codec.
    unsafe fn enumere(&mut self) -> Option<(u8, Vec<Widget>)> {
        let noeuds = self.param(0, P_NOEUDS);
        // RINTCNT doit etre > 1 : a 1, le controleur emule suspend le CORB apres
        // la premiere reponse tant que l'interruption n'est pas acquittee.
        let vendeur = self.param(0, 0);
        crate::serial_println!("[kernel] hda: codec {} vendeur {:#010x}", self.codec, vendeur);
        let (debut, nb) = (((noeuds >> 16) & 0xFF) as u8, (noeuds & 0xFF) as u8);
        for fg in debut..debut.saturating_add(nb) {
            if self.param(fg, P_TYPE_FG) & 0xFF != 1 {
                continue;
            }
            let sous = self.param(fg, P_NOEUDS);
            let (d, n) = (((sous >> 16) & 0xFF) as u8, (sous & 0xFF) as u8);
            let mut widgets = Vec::new();
            for nid in d..d.saturating_add(n) {
                let caps = self.param(nid, P_CAPS_WIDGET);
                let typ = ((caps >> 20) & 0xF) as u8;
                let connexions = if matches!(typ, W_BROCHE | W_MIXEUR | W_SELECTEUR | W_SORTIE)
                    && caps & (1 << 8) != 0 {
                    self.connexions(nid)
                } else {
                    Vec::new()
                };
                widgets.push(Widget { nid, typ, connexions, caps });
            }
            return Some((fg, widgets));
        }
        None
    }
}

/// Cherche un chemin de `nid` vers un DAC : la liste des `(noeud, index de
/// connexion choisi)` de la broche au DAC (DAC compris, index 0).
fn chemin(widgets: &[Widget], nid: u8, profondeur: u8) -> Option<Vec<(u8, usize)>> {
    let w = widgets.iter().find(|w| w.nid == nid)?;
    if w.typ == W_SORTIE {
        let mut v = Vec::new();
        v.push((nid, 0));
        return Some(v);
    }
    if profondeur == 0 {
        return None;
    }
    for (i, &c) in w.connexions.iter().enumerate() {
        if let Some(mut v) = chemin(widgets, c, profondeur - 1) {
            v.insert(0, (nid, i));
            return Some(v);
        }
    }
    None
}

impl Hda {
    /// Reset du controleur dont les registres sont en `mmio`, puis anneaux de
    /// commandes dans la page DMA `phys`/`virt`. Rend le masque des codecs.
    unsafe fn ouvre(&mut self, mmio: *mut u8, phys: u64, virt: *mut u8) -> Option<u16> {
        self.mmio = mmio;
        // Reset du controleur : CRST a 0, puis a 1.
        self.w32(GCTL, self.r32(GCTL) & !1);
        if !self.attend_bit(GCTL, 1, 0) {
            dmesg::log("hda: reset (CRST=0) sans effet");
            return None;
        }
        attend_us(200);
        self.w32(GCTL, self.r32(GCTL) | 1);
        if !self.attend_bit(GCTL, 1, 1) {
            dmesg::log("hda: sortie de reset (CRST=1) sans effet");
            return None;
        }
        // Les codecs signalent leur presence au plus tard 521 us apres.
        attend_us(2000);
        let presents = self.r16(STATESTS) & 0x7FFF;

        let gcap = self.r16(GCAP);
        let iss = ((gcap >> 8) & 0xF) as usize;
        let oss = ((gcap >> 12) & 0xF) as usize;
        if oss == 0 {
            dmesg::log("hda: aucun flux de sortie");
            return None;
        }
        self.sd = SD_BASE + iss * SD_TAILLE;
        if gcap & 1 == 0 && phys >= (1 << 32) {
            dmesg::log("hda: controleur 32 bits, DMA au-dessus de 4 Gio");
            return None;
        }
        // CORB (1 Kio) + RIRB (2 Kio) + BDL (512 o) dans une page DMA.
        self.corb = virt as *mut u32;
        self.rirb = virt.add(1024) as *mut u64;
        self.bdl = virt.add(3072) as *mut u32;
        let (corb_p, rirb_p) = (phys, phys + 1024);

        // Arret des moteurs, 256 entrees chacun, bases.
        self.w8(CORBCTL, 0);
        self.w8(RIRBCTL, 0);
        self.attend_bit(CORBCTL, 2, 0);
        self.w8(CORBSIZE, 0x02);
        self.w8(RIRBSIZE, 0x02);
        self.w32(CORBLBASE, corb_p as u32);
        self.w32(CORBUBASE, (corb_p >> 32) as u32);
        self.w32(RIRBLBASE, rirb_p as u32);
        self.w32(RIRBUBASE, (rirb_p >> 32) as u32);
        // Remise a zero des pointeurs de lecture (sequence imposee par la spec).
        self.w16(CORBRP, 0x8000);
        let fin = crate::kernel::timer::monotonic_ns() + 50_000_000;
        while self.r16(CORBRP) & 0x8000 == 0 && crate::kernel::timer::monotonic_ns() < fin {}
        self.w16(CORBRP, 0);
        let fin = crate::kernel::timer::monotonic_ns() + 50_000_000;
        while self.r16(CORBRP) & 0x8000 != 0 && crate::kernel::timer::monotonic_ns() < fin {}
        self.w16(CORBWP, 0);
        self.w16(RIRBWP, 0x8000);
        self.w16(RINTCNT, 0xFF);
        self.rirb_rp = 0;
        self.w8(CORBCTL, 0x02);
        self.w8(RIRBCTL, 0x02);
        Some(presents)
    }

    /// Arrete les moteurs de commandes : la page DMA va servir a un autre.
    unsafe fn ferme_commandes(&mut self) {
        self.w8(CORBCTL, 0);
        self.w8(RIRBCTL, 0);
        self.attend_bit(CORBCTL, 2, 0);
    }

    unsafe fn init(&mut self) -> bool {
        if self.pret {
            return true;
        }
        let controleurs = pci::liste_hda();
        if controleurs.is_empty() {
            dmesg::log("hda: aucun controleur Intel HDA");
            return false;
        }
        let (phys, virt) = match memory::alloc_dma(4096) {
            Some(v) => v,
            None => return false,
        };
        let bdl_p = phys + 3072;

        // BOUCHAUD_HDA_CHOIX_V1 : inventaire de TOUS les controleurs et codecs,
        // ecrit au journal ; la meilleure sortie analogique l'emporte.
        // (note, controleur, mmio, codec, broche)
        let mut meilleur: Option<(u32, usize, *mut u8, u8, u8)> = None;
        for (rang, dev) in controleurs.iter().enumerate() {
            pci::enable_bus_master(dev);
            let bar = match pci::bar_decode(dev, 0) {
                Bar::Memoire32 { adresse, .. } => adresse as u64,
                Bar::Memoire64 { adresse, .. } => adresse,
                _ => continue,
            };
            let mmio = match memory::mappe_mmio(bar, 0x4000) {
                Ok(p) => p,
                Err(e) => {
                    crate::serial_println!("[kernel] hda: mappe_mmio refuse : {}", e);
                    continue;
                }
            };
            let Some(presents) = self.ouvre(mmio, phys, virt) else { continue };
            crate::serial_println!("BOUCHAUD_HDA_CONTROLEUR rang={} pci={:04x}:{:04x} codecs={:#06x}",
                rang, dev.vendor, dev.device, presents);
            for codec in (0..15u8).filter(|c| presents & (1 << c) != 0) {
                self.codec = codec;
                let Some((fg, widgets)) = self.enumere() else { continue };
                self.v12(fg, V_POWER, 0);
                attend_us(1000);
                // Toutes les mesures de prise d'abord, une seule attente ensuite.
                for w in widgets.iter().filter(|w| w.typ == W_BROCHE) {
                    if crate::drivers::hda_choix::detection_sur_demande(
                        self.param(w.nid, P_CAPS_BROCHE))
                    {
                        self.v12(w.nid, V_PIN_SENSE_LANCE, 0);
                    }
                }
                attend_us(100_000);
                for w in widgets.iter().filter(|w| w.typ == W_BROCHE) {
                    let b = crate::drivers::hda_choix::Broche {
                        config: self.verbe(w.nid, V_PIN_CONFIG << 8).unwrap_or(0),
                        capacites: self.param(w.nid, P_CAPS_BROCHE),
                        detection: self.verbe(w.nid, V_PIN_SENSE << 8).unwrap_or(0),
                    };
                    let relie = chemin(&widgets, w.nid, 4).is_some();
                    let note = crate::drivers::hda_choix::note(b).filter(|_| relie);
                    crate::serial_println!(
                        "BOUCHAUD_HDA_BROCHE rang={} codec={} nid={} genre={:?} branchee={:?} dac={} note={:?}",
                        rang, codec, w.nid, crate::drivers::hda_choix::genre(b),
                        crate::drivers::hda_choix::branchee(b), relie as u8, note);
                    if let Some(n) = note {
                        if meilleur.map_or(true, |m| n < m.0) {
                            meilleur = Some((n, rang, mmio, codec, w.nid));
                        }
                    }
                }
            }
            self.ferme_commandes();
        }
        let Some((_, rang, mmio, codec, broche)) = meilleur else {
            dmesg::log("hda: aucune sortie utilisable reliee a un DAC");
            return false;
        };
        let dev = controleurs[rang];
        if self.ouvre(mmio, phys, virt).is_none() {
            return false;
        }
        self.codec = codec;
        let Some((fg, widgets)) = self.enumere() else {
            dmesg::log("hda: aucun groupe de fonction audio");
            return false;
        };
        self.v12(fg, V_POWER, 0);
        attend_us(1000);
        self.pci = (dev.vendor, dev.device);
        self.widgets = widgets;
        self.prises.clear();
        self.preference = None;
        self.candidat = None;
        self.phase = 0;
        for i in 0..self.widgets.len() {
            let w = &self.widgets[i];
            if w.typ != W_BROCHE { continue; }
            let nid = w.nid;
            let Some(config) = self.verbe(nid, V_PIN_CONFIG << 8) else { continue };
            let b = Broche { config, capacites: self.param(nid, P_CAPS_BROCHE),
                detection: self.verbe(nid, V_PIN_SENSE << 8).unwrap_or(0) };
            if choix::note(b).is_some() && chemin(&self.widgets, nid, 4).is_some() {
                self.prises.push((nid,b));
            }
        }
        if !self.route(broche) { return false; }
        let dac = self.dac;
        let peripherique = self.verbe(broche, V_PIN_CONFIG << 8).unwrap_or(0) >> 20 & 15;
        // Anneau de PCM et liste de descripteurs (32 entrees, sans interruption).
        let (anneau_p, anneau_v) = match memory::alloc_dma(OCTETS_ANNEAU) {
            Some(v) => v,
            None => return false,
        };
        self.anneau = anneau_v;
        for i in 0..FRAGMENTS {
            let a = anneau_p + (i * OCTETS_PAR_FRAGMENT) as u64;
            write_volatile(self.bdl.add(i * 4), a as u32);
            write_volatile(self.bdl.add(i * 4 + 1), (a >> 32) as u32);
            write_volatile(self.bdl.add(i * 4 + 2), OCTETS_PAR_FRAGMENT as u32);
            write_volatile(self.bdl.add(i * 4 + 3), 0);
        }
        self.prepare_flux(bdl_p);

        self.pret = true;
        crate::serial_println!(
            "[kernel] hda: {:04x}:{:04x} codec {} fg {} dac {} broche {} (peripherique {}) flux {}",
            dev.vendor, dev.device, self.codec, fg, dac, broche, peripherique, self.sd
        );
        dmesg::log("hda: sortie audio prete (48 kHz, 16 bits, stereo)");
        true
    }

    unsafe fn route(&mut self, broche: u8) -> bool {
        let Some(c) = chemin(&self.widgets, broche, 4) else { return false };
        let config = self.verbe(broche, V_PIN_CONFIG << 8).unwrap_or(0);
        let peripherique = (config >> 20) & 0xF;
        let dac = c.last().map(|x| x.0).unwrap_or(0);
        self.dac = dac;
        self.broche = broche;
        self.pas_volume = 0;

        // Mise sous tension, selection de connexion et demutage du chemin.
        for &(nid, idx) in &c {
            self.v12(nid, V_POWER, 0);
            let w = self.widgets.iter().find(|w| w.nid == nid);
            if let Some(w) = w {
                if w.connexions.len() > 1 {
                    self.v12(nid, V_CONN_SEL, idx as u32);
                }
            }
            for (param_amp, sortie) in [(P_AMP_SORTIE, true), (P_AMP_ENTREE, false)] {
                let caps = self.param(nid, param_amp);
                let pas = (caps >> 8) & 0x7F;
                if caps == 0 {
                    continue;
                }
                // 3/4 de la course : audible sans saturer.
                if sortie && self.pas_volume == 0 && pas > 0 {
                    self.noeud_volume = nid;
                    self.pas_volume = pas;
                }
                let gain = (pas * 3 / 4).min(0x7F);
                let mut charge = 0xA000 | 0x1000 | 0x2000 | gain; // gauche+droite, regle
                charge = if sortie { (charge & !0x4000) | 0x8000 } else { (charge & !0x8000) | 0x4000 };
                if !sortie {
                    charge |= (idx as u32 & 0xF) << 8;
                }
                self.v16(nid, V_AMP, charge);
            }
        }
        self.applique_volume();
        // Sortie numerique : le convertisseur doit etre mis en mode numerique.
        if self.param(broche, P_CAPS_BROCHE) & ((1 << 7) | (1 << 24)) != 0 {
            self.v12(dac, V_NUMERIQUE, 0x01);
            self.branche_voies_amd(broche, dac);
        }
        // Broche : sortie active (casque : amplificateur actif), EAPD si present.
        let ctl = if peripherique == 2 { 0xC0 } else { 0x40 };
        self.v12(broche, V_PIN_CTL, ctl);
        let broche_caps = self.param(broche, P_CAPS_BROCHE);
        if broche_caps & (1 << 16) != 0 {
            self.v12(broche, V_EAPD, 0x02);
        }
        let _ = V_CONN_SEL_GET;

        // Convertisseur : flux et format.
        self.v12(dac, V_STREAM, (TAG_FLUX as u32) << 4);
        self.v16(dac, V_FORMAT, FORMAT_48K_16B_STEREO as u32);

        true
    }

    unsafe fn bascule(&mut self, nid: u8) -> bool {
        let ancien = self.broche;
        if nid == ancien { return true; }
        let dac = self.dac;
        self.v12(ancien, V_PIN_CTL, 0);
        if self.route(nid) && self.verbe(nid, 0xf07 << 8).is_some_and(|v| v & 0x40 != 0) {
            if dac != self.dac { self.v12(dac, V_STREAM, 0); }
            crate::serial_println!("BOUCHAUD_HDA_ROUTE broche={} dac={}", nid, self.dac);
            true
        } else {
            self.v12(nid, V_PIN_CTL, 0);
            self.route(ancien);
            false
        }
    }

    // Le service appelle entretien toutes les 100 ms. Lancer les mesures et
    // les lire au tour suivant sans attendre sous le verrou du flux PCM.
    unsafe fn surveille(&mut self) {
        if !self.pret || self.prises.len() < 2 { return; }
        self.phase = (self.phase + 1) % 5;
        if self.phase > 1 { return; }
        for i in 0..self.prises.len() {
            let (nid,b) = self.prises[i];
            if choix::branchee(b).is_none() || b.config >> 30 == 2 { continue; }
            if self.phase == 0 {
                if choix::detection_sur_demande(b.capacites) {
                    self.v12(nid, V_PIN_SENSE_LANCE, 0);
                }
            } else if let Some(v) = self.verbe(nid, V_PIN_SENSE << 8) {
                self.prises[i].1.detection = v;
            } else { self.candidat = None; return; }
        }
        if self.phase != 1 { return; }
        let cible = choix::cible(&self.prises, self.preference);
        if cible == self.candidat {
            if let Some(nid) = cible {
                if self.bascule(nid) && self.preference != cible { self.preference = None; }
            }
        }
        self.candidat = cible;
    }

    /// BOUCHAUD_HDMI_VOIES_AMD_V1 : le codec HDMI d'AMD (1002:aa01) part avec
    /// toutes ses voies COUPEES ; sans ces verbes propres au constructeur, le
    /// flux est lu en entier et rien n'arrive a l'ecran. Numeros de verbes de
    /// la specification AMD, tels que les documente le pilote Linux.
    unsafe fn branche_voies_amd(&mut self, broche: u8, dac: u8) {
        if self.verbe(0, 0xF0000).unwrap_or(0) != 0x1002_aa01 {
            return;
        }
        let revision = self.verbe(0, 0xF0002).unwrap_or(0);
        // Ni mixage reducteur, ni disposition autre que stereo.
        self.v12(broche, 0x772, 0);
        self.v12(broche, 0x771, 0);
        // Chaque voie : bits 7:4 = voie du flux, bit 0 = active.
        if revision & 0xff00 >= 0x0300 {
            self.v12(broche, 0x789, 1); // une commande par voie
            self.v12(broche, 0x777, 0x01); // sortie 0 <- voie gauche
            self.v12(broche, 0x785, 0x11); // sortie 1 <- voie droite
            self.v12(dac, 0x770, 180); // montee du volume, valeur d'AMD
        } else {
            self.v12(broche, 0x777, 0x01); // la paire 0/1 d'un coup
        }
        let gauche = self.verbe(broche, 0xF77 << 8).unwrap_or(0);
        let droite = self.verbe(broche, 0xF85 << 8).unwrap_or(0);
        crate::serial_println!("BOUCHAUD_HDMI_VOIES revision={:#x} gauche={:#x} droite={:#x}",
            revision, gauche, droite);
    }

    /// Ecrit le volume sur l'amplificateur de sortie du chemin : gain
    /// proportionnel, bit de sourdine a 0 volume ou en sourdine.
    unsafe fn applique_volume(&mut self) {
        if self.pas_volume == 0 {
            return;
        }
        let gain = if self.muet { 0 } else { self.pas_volume * self.volume as u32 / 100 };
        let sourdine = if self.muet || self.volume == 0 { 0x80 } else { 0 };
        // sortie (bit 15) + gauche (13) + droite (12) + regle gain/mute.
        let charge = 0x8000 | 0x2000 | 0x1000 | sourdine | (gain & 0x7F);
        let nid = self.noeud_volume;
        self.v16(nid, V_AMP, charge);
    }

    /// (Re)initialise le descripteur de flux : reset, liste, format, etiquette.
    unsafe fn prepare_flux(&mut self, bdl_p: u64) {
        let sd = self.sd;
        self.w32(sd + SD_CTL, self.r32(sd + SD_CTL) & !0x2); // RUN=0
        self.w32(sd + SD_CTL, self.r32(sd + SD_CTL) | 1); // SRST
        self.attend_bit(sd + SD_CTL, 1, 1);
        self.w32(sd + SD_CTL, self.r32(sd + SD_CTL) & !1);
        self.attend_bit(sd + SD_CTL, 1, 0);
        self.w32(sd + SD_BDPL, bdl_p as u32);
        self.w32(sd + SD_BDPU, (bdl_p >> 32) as u32);
        self.w32(sd + SD_CBL, OCTETS_ANNEAU as u32);
        self.w16(sd + SD_LVI, (FRAGMENTS - 1) as u16);
        self.w16(sd + SD_FMT, FORMAT_48K_16B_STEREO);
        self.w8(sd + SD_CTL_TAG, TAG_FLUX << 4);
        self.lpib_precedent = 0;
    }

    fn bdl_phys(&self) -> u64 {
        // Le BDL est a `corb + 3072` : recalcule depuis le pointeur virtuel.
        (self.bdl as u64).wrapping_sub(memory::phys_offset())
    }

    // --- Producteur / consommateur -------------------------------------------

    /// Met a jour `joue_abs` depuis LPIB (a appeler au moins une fois par tour d'anneau).
    unsafe fn recolte(&mut self) {
        if !self.pret || !self.en_lecture {
            return;
        }
        let lpib = self.r32(self.sd + SD_LPIB) % OCTETS_ANNEAU as u32;
        let delta = (lpib + OCTETS_ANNEAU as u32 - self.lpib_precedent) % OCTETS_ANNEAU as u32;
        self.lpib_precedent = lpib;
        self.joue_abs += delta as u64;
        self.echantillons_joues = self.joue_abs / OCTETS_PAR_TRAME as u64;
        // Ce qui a ete joue est remis a zero : jamais de son perime.
        while self.zero_abs + 64 <= self.joue_abs {
            let n = ((self.joue_abs - self.zero_abs) as usize).min(OCTETS_ANNEAU / 2);
            let debut = (self.zero_abs % OCTETS_ANNEAU as u64) as usize;
            let n1 = n.min(OCTETS_ANNEAU - debut);
            if let Some(m) = &mut self.miroir {
                for morceau in [debut..debut + n1, 0..n - n1] {
                    m.joues.extend(&m.anneau[morceau.clone()]);
                    m.anneau[morceau].fill(0);
                }
                let trop = m.joues.len().saturating_sub(MIROIR_MAX);
                m.joues.drain(..trop);
            }
            core::ptr::write_bytes(self.anneau.add(debut), 0, n1);
            if n > n1 {
                core::ptr::write_bytes(self.anneau, 0, n - n1);
            }
            self.zero_abs += n as u64;
        }
        // Tout joue : on arrete (la prochaine ecriture redemarre proprement).
        if self.joue_abs >= self.ecrit_abs {
            self.arrete_flux();
        }
    }

    unsafe fn arrete_flux(&mut self) {
        let sd = self.sd;
        self.w32(sd + SD_CTL, self.r32(sd + SD_CTL) & !0x2);
        self.en_lecture = false;
        // Le flux repart de zero au prochain demarrage : positions remises a plat.
        self.ecrit_abs = 0;
        self.joue_abs = 0;
        self.zero_abs = 0;
        core::ptr::write_bytes(self.anneau, 0, OCTETS_ANNEAU);
        if let Some(m) = &mut self.miroir { m.anneau.fill(0); }
        let bdl_p = self.bdl_phys();
        self.prepare_flux(bdl_p);
    }

    fn en_vol_octets(&self) -> usize {
        self.ecrit_abs.saturating_sub(self.joue_abs) as usize
    }

    fn libres_octets(&self) -> usize {
        OCTETS_ANNEAU.saturating_sub(self.en_vol_octets()).saturating_sub(OCTETS_PAR_FRAGMENT)
    }

    fn vers_octets_programme(&self, octets_natifs: usize) -> usize {
        let trames = octets_natifs / OCTETS_PAR_TRAME;
        trames * self.voies as usize * (self.bits as usize / 8) * self.frequence as usize
            / FREQUENCE_NATIVE as usize
    }

    fn lit_trame(&self, source: &[u8], base: usize) -> (i16, i16) {
        if self.bits == 8 {
            let g = ((source[base] as i16) - 128) << 8;
            let d = if self.voies == 2 && base + 1 < source.len() {
                ((source[base + 1] as i16) - 128) << 8
            } else { g };
            return (g, d);
        }
        let g = i16::from_le_bytes([source[base], source[base + 1]]);
        let d = if self.voies == 2 && base + 3 < source.len() {
            i16::from_le_bytes([source[base + 2], source[base + 3]])
        } else { g };
        (g, d)
    }

    unsafe fn ecrit(&mut self, donnees: &[u8]) -> usize {
        if !self.pret || donnees.is_empty() {
            return 0;
        }
        let par_trame = self.voies as usize * (self.bits as usize / 8);
        if par_trame == 0 {
            return 0;
        }
        self.recolte();
        // Sous-debit : le materiel a rattrape l'ecriture. On reprend avec de
        // l'avance (le trou est du silence, deja ecrit).
        if self.en_lecture && self.ecrit_abs < self.joue_abs + 64 {
            self.ecrit_abs = self.joue_abs + (MARGE_TRAMES * OCTETS_PAR_TRAME) as u64;
        }
        if !self.en_lecture && self.ecrit_abs == 0 {
            self.ecrit_abs = (MARGE_TRAMES * OCTETS_PAR_TRAME) as u64;
        }
        let libre_natif = self.libres_octets();
        let trames_max = libre_natif / OCTETS_PAR_TRAME;
        let trames_source = donnees.len() / par_trame;
        let pas = ((self.frequence as u64) << 16) / FREQUENCE_NATIVE as u64;
        let mut position: u64 = 0;
        let mut ecrites = 0usize;
        let mut voix = crate::drivers::voix::pour_melanger();
        while ecrites < trames_max {
            let t = (position >> 16) as usize;
            if t >= trames_source {
                break;
            }
            // BOUCHAUD_REECHANTILLONNAGE_V1 : entre deux echantillons source,
            // interpolation lineaire (recopier le plus proche deforme tout son
            // qui n'est pas a 48 kHz). A 48 kHz, `part` vaut toujours zero.
            let (g0, d0) = self.lit_trame(donnees, t * par_trame);
            let (g1, d1) = self.lit_trame(donnees, (t + 1).min(trames_source - 1) * par_trame);
            let part = (position & 0xffff) as i64;
            let entre = |a: i16, b: i16| (a as i64 + (((b as i64 - a as i64) * part) >> 16)) as i16;
            let (mut g, mut d) = voix.mele(entre(g0, g1), entre(d0, d1));
            // Sans amplificateur dans le codec (HDMI), ou vers une enceinte, le
            // volume se regle ici.
            if self.pas_volume == 0 || self.miroir.is_some() {
                let v = if self.muet { 0 } else { self.volume as i32 };
                g = (g as i32 * v / 100) as i16;
                d = (d as i32 * v / 100) as i16;
            }
            let off = ((self.ecrit_abs % OCTETS_ANNEAU as u64) as usize) + ecrites * OCTETS_PAR_TRAME;
            let off = off % OCTETS_ANNEAU;
            if let Some(m) = &mut self.miroir {
                m.anneau[off..off + 2].copy_from_slice(&g.to_le_bytes());
                m.anneau[off + 2..off + 4].copy_from_slice(&d.to_le_bytes());
                (g, d) = (0, 0);
            }
            write_volatile(self.anneau.add(off) as *mut i16, g);
            write_volatile(self.anneau.add(off + 2) as *mut i16, d);
            ecrites += 1;
            position += pas;
        }
        if ecrites == 0 {
            return 0;
        }
        // Le controleur HDMI d'AMD lit la memoire sans consulter les caches du
        // processeur : les echantillons doivent y etre avant la lecture.
        let debut = (self.ecrit_abs % OCTETS_ANNEAU as u64) as usize;
        for pos in (0..ecrites * OCTETS_PAR_TRAME + 64).step_by(64) {
            core::arch::x86_64::_mm_clflush(self.anneau.add((debut + pos) % OCTETS_ANNEAU));
        }
        core::arch::x86_64::_mm_mfence();
        self.ecrit_abs += (ecrites * OCTETS_PAR_TRAME) as u64;
        if !self.en_lecture {
            let sd = self.sd;
            self.lpib_precedent = 0;
            self.w32(sd + SD_CTL, self.r32(sd + SD_CTL) | 0x2);
            self.en_lecture = true;
        }
        (((position >> 16) as usize).min(trames_source)) * par_trame
    }
}

// --- Interface publique (meme forme que `ac97`) -----------------------------

pub fn pret() -> bool {
    ETAT.lock().pret
}

/// Present dans la machine ? (controleur Intel HDA, sous-classe 0x03)
pub fn present() -> bool {
    !pci::liste_hda().is_empty()
}

pub fn init() -> bool {
    let mut e = ETAT.lock();
    unsafe { e.init() }
}

/// Choisit de nouveau la sortie (apres l'ouverture ou la fermeture du son
/// HDMI). Les reglages de volume et de format sont conserves.
pub fn reinit() -> bool {
    let mut e = ETAT.lock();
    unsafe {
        if e.pret {
            e.arrete_flux();
            e.pret = false;
        }
        e.pas_volume = 0;
        e.noeud_volume = 0;
        e.init()
    }
}

/// L'etat de la sortie, lu du materiel : ce que le pilote a ecrit, ou en est
/// le DMA (LPIB), et ce que la broche choisie detecte.
pub fn releve_json(t: &mut impl core::fmt::Write) {
    let mut e = ETAT.lock();
    let pret = e.pret;
    let (lpib, controle, detection) = if pret {
        unsafe {
            e.recolte();
            let broche = e.broche;
            (e.r32(e.sd + SD_LPIB), e.r32(e.sd + SD_CTL) & 0x00ff_ffff,
             e.verbe(broche, V_PIN_SENSE << 8).unwrap_or(0))
        }
    } else {
        (0, 0, 0)
    };
    let _ = write!(t, ",\"hda_pret\":{},\"controleur\":\"{:04x}:{:04x}\",\"broche\":{},\"dac\":{},\"detection\":{},\"flux_controle\":{},\"lpib\":{},\"en_lecture\":{},\"trames_jouees\":{},\"volume\":{},\"sourdine\":{},\"frequence\":{}",
        pret, e.pci.0, e.pci.1, e.broche, e.dac, detection >> 31, controle, lpib, e.en_lecture,
        e.echantillons_joues, e.volume, e.muet, e.frequence);
}

/// BOUCHAUD_LAB_REGISTRES_AUDIO_V1 : un verbe au codec de la sortie active.
pub fn lab_verbe(nid: u8, verbe20: u32) -> Option<u32> {
    let mut e = ETAT.lock();
    if !e.pret {
        return None;
    }
    unsafe { e.verbe(nid, verbe20) }
}

pub fn configure(frequence: Option<u32>, voies: Option<u8>, bits: Option<u8>) -> (u32, u8, u8) {
    let mut e = ETAT.lock();
    if let Some(f) = frequence { e.frequence = f.clamp(4000, 96000); }
    if let Some(v) = voies { e.voies = if v >= 2 { 2 } else { 1 }; }
    if let Some(b) = bits { e.bits = if b >= 16 { 16 } else { 8 }; }
    (e.frequence, e.voies, e.bits)
}

pub fn format() -> (u32, u8, u8) {
    let e = ETAT.lock();
    (e.frequence, e.voies, e.bits)
}

/// Fragments libres (`SNDCTL_DSP_GETOSPACE`).
pub fn libres() -> usize {
    let mut e = ETAT.lock();
    unsafe { e.recolte(); }
    e.libres_octets() / OCTETS_PAR_FRAGMENT
}

pub fn place_disponible() -> usize {
    let mut e = ETAT.lock();
    unsafe { e.recolte(); }
    let n = e.libres_octets();
    e.vers_octets_programme(n)
}

pub fn octets_par_fragment() -> usize {
    let e = ETAT.lock();
    e.vers_octets_programme(OCTETS_PAR_FRAGMENT).max(1)
}

pub fn octets_en_vol() -> usize {
    let mut e = ETAT.lock();
    unsafe { e.recolte(); }
    let n = e.en_vol_octets();
    e.vers_octets_programme(n)
}

/// Tout ce qui a ete ecrit a-t-il ete joue ?
pub fn vide() -> bool {
    let mut e = ETAT.lock();
    unsafe { e.recolte(); }
    !e.pret || !e.en_lecture || e.en_vol_octets() == 0
}

pub fn ecrit(donnees: &[u8]) -> usize {
    let mut e = ETAT.lock();
    unsafe { e.ecrit(donnees) }
}

/// Voir `ac97::trames_en_vol`.
pub fn trames_en_vol() -> usize {
    let mut e = ETAT.lock();
    unsafe { e.recolte(); }
    e.en_vol_octets() / OCTETS_PAR_TRAME
}

/// Voir `ac97::ecrit_voix`.
pub fn ecrit_voix(avance: usize) {
    let mut e = ETAT.lock();
    unsafe {
        e.recolte();
        let manque = avance.saturating_sub(e.en_vol_octets() / OCTETS_PAR_TRAME).min(SILENCE.len() / OCTETS_PAR_TRAME);
        let format = (e.frequence, e.voies, e.bits);
        (e.frequence, e.voies, e.bits) = (FREQUENCE_NATIVE, 2, 16);
        e.ecrit(&SILENCE[..manque * OCTETS_PAR_TRAME]);
        (e.frequence, e.voies, e.bits) = format;
    }
}

/// Le son va a l'enceinte (`true`) ou a la carte. Ce qui est deja ecrit finit
/// ou il a commence. Faux : pas de carte son, donc pas d'horloge.
pub fn vers_enceinte(oui: bool) -> bool {
    let mut e = ETAT.lock();
    e.miroir = (oui && e.pret).then(|| Miroir { anneau: alloc::vec![0; OCTETS_ANNEAU], joues: VecDeque::new() });
    e.pret
}

/// Rend `trames` trames stereo a 48 kHz dues a l'enceinte, si elles y sont toutes.
pub fn prend_pour_enceinte(sortie: &mut Vec<i16>, trames: usize) -> bool {
    let mut e = ETAT.lock();
    unsafe { e.recolte(); }
    let Some(m) = e.miroir.as_mut().filter(|m| m.joues.len() >= trames * OCTETS_PAR_TRAME) else { return false };
    let mut o = m.joues.drain(..trames * OCTETS_PAR_TRAME);
    sortie.clear();
    while let (Some(a), Some(b)) = (o.next(), o.next()) { sortie.push(i16::from_le_bytes([a, b])); }
    true
}

/// Echantillons (trames a 48 kHz) joues depuis le demarrage du pilote.
pub fn position_echantillons() -> u64 {
    let mut e = ETAT.lock();
    unsafe { e.recolte(); }
    e.echantillons_joues
}

/// Abandonne ce qui n'est pas joue.
/// BOUCHAUD_HDA_ENTRETIEN_V1 : constate periodiquement ce qui a ete joue, et
/// arrete le flux quand tout l'a ete. L'anneau est circulaire : si plus
/// personne n'ecrit ni n'interroge (lecteur ferme de force, plante ou fige),
/// la carte rejoue sans fin la derniere demi-seconde. A appeler plus souvent
/// que la duree de l'anneau (0,68 s a 48 kHz).
pub fn entretien() {
    let mut e = ETAT.lock();
    unsafe { e.recolte(); e.surveille(); }
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct Sorties {
    pub actives: Vec<(u8, Genre)>,
    pub courante: u8,
    pub manuelle: bool,
}

pub fn sorties() -> Sorties {
    let e = ETAT.lock();
    if !e.pret { return Sorties::default(); }
    Sorties {
        actives: e.prises.iter().filter(|(_,b)| choix::branchee(*b) != Some(false))
            .map(|&(n,b)| (n,choix::genre(b))).collect(),
        courante: e.broche, manuelle: e.preference.is_some(),
    }
}

/// Toutes les prises : noeud, genre, branchee (si elle sait le dire), en service.
pub fn prises() -> Vec<(u8, &'static str, Option<bool>, bool)> {
    let e = ETAT.lock();
    if !e.pret { return Vec::new(); }
    e.prises.iter().map(|&(n, b)| {
        let genre = match choix::genre(b) {
            Genre::Casque => "casque", Genre::HautParleur => "haut-parleur", Genre::Ligne => "ligne",
            Genre::Numerique => "écran", _ => "autre",
        };
        (n, genre, choix::branchee(b), n == e.broche)
    }).collect()
}

pub fn selection(preference: Option<u8>) -> bool {
    let mut e = ETAT.lock();
    if !e.pret { return false; }
    let Some(nid) = choix::cible(&e.prises, preference) else { return false };
    if preference.is_some() && (preference != Some(nid) ||
        !e.prises.iter().any(|&(n,b)| n == nid && choix::branchee(b) != Some(false))) { return false; }
    if !unsafe { e.bascule(nid) } { return false; }
    e.preference = preference;
    e.candidat = None;
    true
}

pub fn arrete() {
    let mut e = ETAT.lock();
    if e.pret {
        unsafe { e.arrete_flux(); }
    }
}

pub fn resume() -> (bool, u32, u8, u8, usize, usize) {
    let e = ETAT.lock();
    (e.pret, e.frequence, e.voies, e.bits, e.en_vol_octets() / OCTETS_PAR_FRAGMENT, FRAGMENTS)
}

/// Volume 0..=100.
pub fn volume() -> u8 {
    ETAT.lock().volume
}

/// Regle le volume (0..=100) ; l'ecriture au codec est immediate.
pub fn regle_volume(v: u8) {
    let mut e = ETAT.lock();
    e.volume = v.min(100);
    if e.pret {
        unsafe { e.applique_volume(); }
    }
}

pub fn muet() -> bool {
    ETAT.lock().muet
}

pub fn regle_muet(m: bool) {
    let mut e = ETAT.lock();
    e.muet = m;
    if e.pret {
        unsafe { e.applique_volume(); }
    }
}
