// SPDX-License-Identifier: MIT OR Apache-2.0
//! BOUCHAUD_USBD_V1 -- la moitie noyau de l'USB : le programme `/bin/usbd` lit ce que
//! les appareils disent, et ce fichier juge puis execute ce qu'il demande.
//!
//! Le noyau garde le controleur, ses anneaux, la memoire que le materiel ecrit et les
//! volumes. Il ne lit aucun descripteur et ne decode aucun rapport : `usbd` lui rend des
//! adresses, des points a ecouter, des touches et des mouvements, tous bornes ici.
//!
//! Deux exceptions, pour que `usbd` ne puisse pas repondre a la place de la personne : le
//! noyau verifie lui-meme quel point est celui d'un clavier ou d'une souris d'amorcage, et
//! decode seul ses rapports, de forme fixe (`certifie`, `entree_certifiee`). Tout ce que
//! `usbd` rapporte d'autre est compte comme douteux (`mouse::note_douteuse`).
//!
//! Deux fils : `usb-hid` fait passer les rapports (`tour`, mille fois par seconde), et
//! `usb-service` lance le programme, execute ses demandes et le releve. Une demande qui
//! attend un appareil muet ne retient donc ni le clavier ni la souris.

use super::*;
use crate::kernel::service_confine::{texte, Service};
use crate::kernel::sync::SpinLock;
use crate::kernel::{task, timer};
use alloc::collections::VecDeque;
use core::sync::atomic::AtomicU8;

#[path = "../../../userland/services/usbd/src/protocole.rs"]
pub(super) mod protocole;
pub(super) use protocole::{Chemin, Point};
use protocole::{de, vers, DONNEES_MAX};

pub const PROGRAMME: &str = "/bin/usbd";
/// Rapports en attente ; au-dela, le plus recent est perdu, comme sur un tube plein.
const RAPPORTS_MAX: usize = 256;
/// Demandes en attente : `usbd` en fait une a la fois.
const DEMANDES_MAX: usize = 8;
const MESSAGES_PAR_TOUR: usize = 64;
const PATIENCE_NS: u64 = 2_000_000_000;
/// Sans un mot de lui pendant une enumeration, il est releve.
const MUET_NS: u64 = 20_000_000_000;
const REPRISE_NS: u64 = 5_000_000_000;
/// Chutes rapprochees sur le meme appareil avant de ne plus l'ecouter.
const CHUTES_MAX: u8 = 3;
/// Au-dela, la machine decide de ses entrees sans attendre l'inventaire.
const PREMIER_INVENTAIRE_NS: u64 = 10_000_000_000;

type Message = (u8, Vec<u8>);

static SERVICE: SpinLock<Option<Service>> = SpinLock::new(None);
static VERS: SpinLock<VecDeque<Message>> = SpinLock::new(VecDeque::new());
static DEMANDES: SpinLock<VecDeque<Message>> = SpinLock::new(VecDeque::new());
/// Il a parle de travers : plus rien a en attendre.
static ILLISIBLE: AtomicBool = AtomicBool::new(false);
static DERNIER_MOT_NS: AtomicU64 = AtomicU64::new(0);
/// Touches que `usbd` tient enfoncees : code, puis le prefixe etendu.
static TENUES: SpinLock<[u64; 4]> = SpinLock::new([0; 4]);

/// Ports confies a `usbd`, et ports qui etaient occupes au demarrage, par controleur.
static CONFIES: [AtomicU32; MAX_CONTROLEURS] = [const { AtomicU32::new(0) }; MAX_CONTROLEURS];
static INITIAUX: [AtomicU32; MAX_CONTROLEURS] = [const { AtomicU32::new(0) }; MAX_CONTROLEURS];
static INVENTAIRE_FINI: AtomicBool = AtomicBool::new(false);
static ENSUITE: SpinLock<Option<fn()>> = SpinLock::new(None);
/// Le dernier appareil dont un rapport est parti (controleur + 1, slot), et ses chutes.
static DERNIER_RAPPORT: AtomicU32 = AtomicU32::new(0);
static CHUTES: AtomicU8 = AtomicU8::new(0);
static DERNIERE_CHUTE: SpinLock<(u64, u32)> = SpinLock::new((0, 0));
static RELANCES: AtomicUsize = AtomicUsize::new(0);
static LANCE: AtomicBool = AtomicBool::new(false);

fn note(genre: u8, morceaux: &[&[u8]]) {
    let mut v = VERS.lock();
    if genre == vers::RAPPORT && v.len() >= RAPPORTS_MAX { return; }
    v.push_back((genre, morceaux.concat()));
}

pub(super) fn rapport(ic: usize, slot: u8, dci: u8, octets: &[u8]) {
    DERNIER_RAPPORT.store((ic as u32 + 1) << 8 | slot as u32, Ordering::Relaxed);
    note(vers::RAPPORT, &[&[ic as u8, slot, dci], octets]);
}

pub(super) fn retire(ic: usize, slot: u8) { note(vers::RETIRE, &[&[ic as u8, slot]]); }

fn point(ic: usize, e: &HidEndpoint) {
    note(vers::POINT, &[&[ic as u8, e.slot_id, e.dci, e.kind, e.report_id, e.source_souris.min(255) as u8]]);
}

/// Ce port est-il chez `usbd` ? Tant qu'il n'a pas fini, le port attend.
pub(super) fn confie(ic: usize, port_index: usize) -> bool { CONFIES[ic].load(Ordering::Acquire) & 1 << port_index != 0 }

pub(super) fn confie_un_port(ic: usize, port_index: usize, vitesse: u8) {
    CONFIES[ic].fetch_or(1 << port_index, Ordering::AcqRel);
    DERNIER_MOT_NS.store(timer::monotonic_ns(), Ordering::Release);
    note(vers::PORT, &[&[ic as u8, port_index as u8 + 1, vitesse]]);
}

fn affaire() -> bool { CONFIES.iter().any(|c| c.load(Ordering::Acquire) != 0) }

/// Les ports occupes au demarrage : les voir n'est pas un branchement.
pub(super) fn attend_ces_ports(ic: usize, ports: u32) {
    if let Some(i) = INITIAUX.get(ic) { i.store(ports, Ordering::Release); }
}

/// `true` si ce port etait occupe au demarrage et qu'on vient de finir avec lui.
pub(super) fn fini_avec(ic: usize, port_index: usize) -> bool {
    INITIAUX[ic].fetch_and(!(1 << port_index), Ordering::AcqRel) & 1 << port_index != 0
}

pub fn inventaire_fini() -> bool { INVENTAIRE_FINI.load(Ordering::Acquire) }

pub fn relances() -> usize { RELANCES.load(Ordering::Relaxed) }

/// Appelle `f` une fois connus les appareils presents au demarrage.
pub fn apres_l_inventaire(f: fn()) {
    *ENSUITE.lock() = Some(f);
    if inventaire_fini() { ensuite(); }
}

fn ensuite() {
    let f = ENSUITE.lock().take();
    if let Some(f) = f { f(); }
}

fn conclut_l_inventaire(raison: &str) {
    if INVENTAIRE_FINI.swap(true, Ordering::AcqRel) { return; }
    recompte_les_hid();
    annonce_l_inventaire(raison);
    ensuite();
}

/// Fait passer ce qui attend dans les deux sens. Ne bloque jamais : si un autre fil
/// le fait deja, c'est fait.
pub(super) fn tour() {
    let Some(mut service) = SERVICE.try_lock() else { return };
    let Some(s) = service.as_mut() else { return };
    loop {
        let suivant = VERS.lock().pop_front();
        let Some((genre, m)) = suivant else { break };
        if !s.dit(genre, &[&m]) { VERS.lock().push_front((genre, m)); break; }
    }
    if ILLISIBLE.load(Ordering::Acquire) { return; }
    s.ecoute();
    for _ in 0..MESSAGES_PAR_TOUR {
        let (genre, m) = match s.prend() {
            Ok(Some(m)) => m,
            Ok(None) => return,
            Err(()) => return ILLISIBLE.store(true, Ordering::Release),
        };
        DERNIER_MOT_NS.store(timer::monotonic_ns(), Ordering::Release);
        match (genre, m.as_slice()) {
            (de::TOUCHE, &[code @ 1..=0x7f, etendu @ 0..=1, appui @ 0..=1]) => touche(code, etendu == 1, appui == 1),
            (de::SOURIS, &[source @ 1..=255, boutons @ 0..=7, dx, dy, roue]) =>
                crate::drivers::mouse::inject_d_un_service(source as usize, boutons, dx as i8, dy as i8, roue as i8),
            (de::JOURNAL, m) => crate::serial_println!("{}", texte(&m[..m.len().min(300)]).replace('\n', " ")),
            (de::ADRESSE..=de::FINI, _) if demande(genre, &m) => {}
            _ => {
                crate::serial_println!("BOUCHAUD_USBD_REFUS genre={} octets={}", genre, m.len());
                return ILLISIBLE.store(true, Ordering::Release);
            }
        }
    }
}

fn demande(genre: u8, m: &[u8]) -> bool {
    let mut d = DEMANDES.lock();
    let place = d.len() < DEMANDES_MAX;
    if place { d.push_back((genre, m.to_vec())); }
    place
}

fn touche(code: u8, etendu: bool, appui: bool) {
    let rang = code as usize | (etendu as usize) << 7;
    {
        let mut t = TENUES.lock();
        if appui { t[rang / 64] |= 1 << (rang % 64); } else { t[rang / 64] &= !(1 << (rang % 64)); }
    }
    crate::drivers::keyboard::pousse_d_un_service(code, etendu, appui);
}

/// Il n'est plus la pour les relacher : une touche tenue se repeterait sans fin.
fn relache_tout() {
    let tenues = core::mem::take(&mut *TENUES.lock());
    for rang in (0..256usize).filter(|r| tenues[r / 64] & 1 << (r % 64) != 0) {
        crate::drivers::keyboard::pousse_d_un_service(rang as u8 & 0x7f, rang >= 128, false);
    }
}

// ---- Ce que `usbd` demande ----

fn prochaine() -> Option<Message> { DEMANDES.lock().pop_front() }

fn sers(genre: u8, m: &[u8]) {
    if genre == de::FINI {
        if let &[ic, port @ 1..=255] = m { fini(ic as usize, port as usize - 1); }
        return;
    }
    let fait = match m {
        [ic, reste @ ..] => match attends_controleur(Proprietaire::Enumeration, *ic as usize, PATIENCE_NS) {
            Some(mut jeton) => execute(&mut jeton, *ic as usize, genre, reste),
            None => Err("controleur-occupe"),
        },
        [] => Err("message-vide"),
    };
    match fait {
        Ok(octets) => note(vers::REPONSE, &[&[1], &octets]),
        Err(raison) => {
            crate::serial_println!("BOUCHAUD_USB_DEMANDE_NON genre={} slot={} raison={}", genre, m.get(1).copied().unwrap_or(0), raison);
            note(vers::REPONSE, &[&[0]]);
        }
    }
}

fn execute(c: &mut Controller, ic: usize, genre: u8, m: &[u8]) -> Result<Vec<u8>, &'static str> {
    if genre == de::ADRESSE { return adresse(c, ic, Chemin::lit(m).ok_or("chemin")?); }
    let &[slot, ref reste @ ..] = m else { return Err("sans-slot") };
    let mut appareil = c.devices.get(slot as usize).copied().flatten().ok_or("slot-inconnu")?;
    if !confie(ic, appareil.chemin.port_racine as usize - 1) { return Err("port-non-confie"); }
    let fait = sur_l_appareil(c, ic, &mut appareil, genre, reste);
    // L'anneau de controle a avance : garder l'ancienne copie ferait ecrire au mauvais endroit.
    if let Some(d) = c.devices[slot as usize].as_mut() { *d = appareil; }
    fait
}

fn adresse(c: &mut Controller, ic: usize, mut chemin: Chemin) -> Result<Vec<u8>, &'static str> {
    let port = chemin.port_racine as usize - 1;
    if port >= MAX_PORTS_PER_CONTROLLER || !confie(ic, port) { return Err("port-non-confie"); }
    if chemin.profondeur == 0 {
        chemin.vitesse = ((unsafe { r32(c.op, 0x400 + port * 0x10) } >> PORTSC_SPEED_SHIFT) & 0xf) as u8;
        if chemin.tt_slot != 0 { return Err("chemin"); }
    } else {
        // On n'adresse que derriere un concentrateur deja declare.
        let etage = 4 * (chemin.profondeur as u32 - 1);
        let parent = c.devices.iter().flatten().any(|d| d.concentrateur && d.chemin.port_racine == chemin.port_racine
            && d.chemin.profondeur + 1 == chemin.profondeur && d.chemin.route == chemin.route & ((1 << etage) - 1));
        let tt = chemin.tt_slot == 0 || c.devices.get(chemin.tt_slot as usize).copied().flatten()
            .is_some_and(|d| d.concentrateur && d.chemin.port_racine == chemin.port_racine);
        if !parent || !tt { return Err("sans-concentrateur"); }
    }
    let la = (chemin.port_racine, chemin.route);
    if c.devices.iter().flatten().any(|d| (d.chemin.port_racine, d.chemin.route) == la) { return Err("deja-la"); }
    let appareil = address_device(c, &chemin).inspect_err(|_| {
        if chemin.profondeur != 0 { CONCENTRATEURS_ECHOUES.fetch_add(1, Ordering::Relaxed); }
    })?;
    match c.devices.get_mut(appareil.slot_id as usize) {
        Some(place) => { *place = Some(appareil); Ok(alloc::vec![appareil.slot_id]) }
        None => { abandonne_device(c, &appareil); Err("trop-d-appareils") }
    }
}

fn a_un_disque(c: &Controller, slot: u8) -> bool {
    c.stockages[..c.stockage_count].iter().any(|s| s.slot_id == slot) || c.blackbox_storage.as_ref().is_some_and(|b| b.slot_id == slot)
}

fn est_ecoute(c: &Controller, slot: u8) -> bool { c.hids[..c.hid_count].iter().any(|h| h.slot_id == slot) }

/// Un point est ecoute ou un volume monte : les reglages de l'appareil ne bougent plus.
fn en_service(c: &Controller, slot: u8) -> bool { est_ecoute(c, slot) || a_un_disque(c, slot) }

fn sur_l_appareil(c: &mut Controller, ic: usize, d: &mut Device, genre: u8, m: &[u8]) -> Result<Vec<u8>, &'static str> {
    let slot = d.slot_id;
    let noeud = c.arbre[..c.compte_noeuds].iter().flatten().find(|n| n.slot == slot).map(|n| (n.vendeur, n.produit));
    match (genre, m) {
        (de::CONTROLE, &[lecture @ 0..=1, a, b, ref setup @ ..]) if setup.len() == 8 => {
            let (n, lecture) = (u16::from_le_bytes([a, b]) as usize, lecture == 1);
            // La requete doit dire la meme chose que la demande ; ecrire ne porte pas de donnees.
            if n > DONNEES_MAX || setup[6..] != [a, b] || (setup[0] & 0x80 != 0) != lecture || (!lecture && n != 0) { return Err("requete"); }
            if !lecture && en_service(c, slot) { return Err("en-service"); }
            let setup = u64::from_le_bytes(setup.try_into().map_err(|_| "requete")?);
            let recu = control_transfer(c, d, setup, n, lecture, BUDGET_ATTENTE_NS)?.min(n);
            // SAFETY : le tampon de controle fait 4096 octets, et `recu` <= `n` <= DONNEES_MAX.
            Ok(unsafe { core::slice::from_raw_parts(d.control_virt as *const u8, recu) }.to_vec())
        }
        (de::PAQUET, &[a, b]) if d.speed <= 2 && noeud.is_none() => {
            let paquet = u16::from_le_bytes([a, b]);
            if !matches!(paquet, 8 | 16 | 32 | 64) { return Err("paquet"); }
            evaluate_ep0_mps(c, d, paquet).map(|_| Vec::new())
        }
        (de::CONCENTRATEUR, &[ports @ 1..=255, reflexion @ 0..=3]) if !d.concentrateur && noeud.is_none() => {
            declare_concentrateur(c, d, ports, reflexion)?;
            d.concentrateur = true;
            Ok(Vec::new())
        }
        (de::NOEUD, &[v0, v1, p0, p1, classe, genre_hid @ 0..=2, genre, ref nom @ ..]) if noeud.is_none() => {
            let genre = inventaire::Genre::du_code(genre).ok_or("genre")?;
            let nom = texte(&nom[..nom.len().min(160)]).replace('\n', " ").into_boxed_str();
            note_noeud(c, d, u16::from_le_bytes([v0, v1]), u16::from_le_bytes([p0, p1]), classe, genre_hid, Fiche { genre, nom });
            Ok(Vec::new())
        }
        (de::STOCKAGE, &[interface, entree, sortie, e0, e1, s0, s1, entree_rafale @ 0..=15, sortie_rafale @ 0..=15]) if noeud.is_some() && !en_service(c, slot) => {
            let i = stockage::InterfaceStockage {
                configuration: 0, interface, entree, sortie, entree_rafale, sortie_rafale,
                entree_mps: u16::from_le_bytes([e0, e1]), sortie_mps: u16::from_le_bytes([s0, s1]),
            };
            let adresses = entree & 0xf0 == 0x80 && entree != 0x80 && sortie & 0xf0 == 0 && sortie != 0;
            if !adresses || !(1..=1024).contains(&i.entree_mps) || !(1..=1024).contains(&i.sortie_mps) { return Err("points-de-disque"); }
            prends_le_disque(c, d, &i).map(|_| Vec::new())
        }
        (de::POINTS, m) if noeud.is_some() && !est_ecoute(c, slot) => {
            let points = Point::liste(m).ok_or("points")?;
            if points.iter().any(|p| p.genre >= 9) { prefere_le_bluetooth(c, slot, noeud.unwrap_or_default()); }
            let avant = c.hid_count;
            configure_hids(c, d, &points)?;
            for i in avant..c.hid_count {
                if !c.hids[i].certifie { point(ic, &c.hids[i]); }
                if c.hids[i].active { arm_hid_endpoint(c, i); }
            }
            Ok(Vec::new())
        }
        (de::ABANDONNE, []) if noeud.is_none() && !en_service(c, slot) => {
            c.devices[slot as usize] = None;
            abandonne_device(c, d);
            Ok(Vec::new())
        }
        _ => Err("refusee"),
    }
}

fn fini(ic: usize, port_index: usize) {
    if ic >= MAX_CONTROLEURS || port_index >= MAX_PORTS_PER_CONTROLLER || !confie(ic, port_index) { return; }
    let Some(mut jeton) = attends_controleur(Proprietaire::Enumeration, ic, PATIENCE_NS) else {
        demande(de::FINI, &[ic as u8, port_index as u8 + 1]);
        return;
    };
    CONFIES[ic].fetch_and(!(1 << port_index), Ordering::AcqRel);
    port_enumere(&mut jeton, port_index);
}

// ---- Lancer, relever ----

/// `usbd` n'est plus la. Les volumes montes et les points armes restent : le suivant
/// les reprend. Ce qui etait en train d'etre lu repart de zero.
fn tombe() {
    let ancien = SERVICE.lock().take();
    drop(ancien);
    RELANCES.fetch_add(1, Ordering::Relaxed);
    ILLISIBLE.store(false, Ordering::Release);
    VERS.lock().clear();
    DEMANDES.lock().clear();
    relache_tout();
    let au_travail = affaire();
    crate::serial_println!("BOUCHAUD_USBD tombe relances={} enumeration={}", relances(), au_travail as u8);
    for ic in 0..nombre_controleurs() {
        let Some(mut jeton) = attends_controleur(Proprietaire::Enumeration, ic, PATIENCE_NS) else { continue };
        let c: &mut Controller = &mut jeton;
        for h in c.hids[..c.hid_count].iter().filter(|h| h.kind == 2 && !h.certifie) { crate::drivers::mouse::relache_source(h.source_souris); }
        let ports = CONFIES[ic].swap(0, Ordering::AcqRel);
        for port_index in (0..MAX_PORTS_PER_CONTROLLER).filter(|p| ports & 1 << p != 0) {
            for slot in 0..MAX_RUNTIME_DEVICES {
                if c.devices[slot].is_some_and(|d| d.chemin.port_racine as usize == port_index + 1) { retire_slot(c, slot as u8); }
            }
            // Cinq essais, de plus en plus espaces, puis ce port n'est plus essaye.
            reprogramme_branchement(c, port_index);
        }
    }
    if !au_travail { ecarte_le_coupable(); }
}

/// Un appareil dont les rapports le font tomber encore et encore n'est plus ecoute.
fn ecarte_le_coupable() {
    let (qui, maintenant) = (DERNIER_RAPPORT.load(Ordering::Relaxed), timer::monotonic_ns());
    let avant = core::mem::replace(&mut *DERNIERE_CHUTE.lock(), (maintenant, qui));
    if qui == 0 || avant.1 != qui || maintenant.saturating_sub(avant.0) > 60_000_000_000 { return CHUTES.store(1, Ordering::Relaxed); }
    if CHUTES.fetch_add(1, Ordering::Relaxed) + 1 < CHUTES_MAX { return; }
    let (ic, slot) = ((qui >> 8) as usize - 1, qui as u8);
    if let Some(mut c) = attends_controleur(Proprietaire::Enumeration, ic, PATIENCE_NS) {
        let n = c.hid_count;
        for h in c.hids[..n].iter_mut().filter(|h| h.slot_id == slot && h.kind < 9) { h.active = false; }
    }
    crate::serial_println!("BOUCHAUD_USB_APPAREIL_ECARTE slot={} raison=ses-rapports-font-tomber-usbd", slot);
}

fn lance() -> bool {
    let service = match Service::lance(PROGRAMME, "USB") {
        Ok(s) => s,
        Err(e) => { crate::serial_println!("BOUCHAUD_USBD_IMPOSSIBLE raison={}", e); return false; }
    };
    for ic in 0..nombre_controleurs() {
        if let Some(c) = attends_controleur(Proprietaire::Enumeration, ic, PATIENCE_NS) {
            for h in c.hids[..c.hid_count].iter().filter(|h| !h.certifie) { point(ic, h); }
        }
    }
    DERNIER_MOT_NS.store(timer::monotonic_ns(), Ordering::Release);
    *SERVICE.lock() = Some(service);
    true
}

/// Met l'USB en service. Sans controleur, le fil attend qu'il y en ait un.
pub fn demarre() {
    if LANCE.swap(true, Ordering::AcqRel) { return; }
    if !task::spawn_noyau_priorite(fil, "usb-service", task::Priorite::Interactive) {
        LANCE.store(false, Ordering::Release);
        crate::serial_println!("BOUCHAUD_USBD_IMPOSSIBLE raison=plus-de-tache");
    }
}

fn fil() -> ! {
    task::si_panique(fil);
    let (mut debut, mut pas_avant) = (0, 0);
    loop {
        if nombre_controleurs() == 0 {
            task::sleep_ticks(timer::ms_to_ticks(100).max(1));
            continue;
        }
        let maintenant = timer::monotonic_ns();
        if debut == 0 { debut = maintenant; }
        let vivant = SERVICE.lock().as_ref().map(|s| s.vivant());
        let muet = affaire() && maintenant.saturating_sub(DERNIER_MOT_NS.load(Ordering::Acquire)) > MUET_NS;
        match vivant {
            Some(false) => tombe(),
            Some(true) if muet || ILLISIBLE.load(Ordering::Acquire) => tombe(),
            None if maintenant >= pas_avant => if !lance() { pas_avant = maintenant + REPRISE_NS; },
            _ => {}
        }
        tour();
        let mut servies = 0;
        while servies < DEMANDES_MAX {
            let Some((genre, m)) = prochaine() else { break };
            sers(genre, &m);
            servies += 1;
            tour();
        }
        if !inventaire_fini() {
            if INITIAUX.iter().all(|i| i.load(Ordering::Acquire) == 0) { conclut_l_inventaire("complet"); }
            else if maintenant.saturating_sub(debut) > PREMIER_INVENTAIRE_NS { conclut_l_inventaire("delai"); }
        }
        task::sleep_ticks(if servies != 0 || affaire() { 1 } else { timer::ms_to_ticks(10).max(1) });
    }
}
