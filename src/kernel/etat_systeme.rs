//! BOUCHAUD_ETAT_SYSTEME_V1 : `/proc/bouchaud/systeme`, l'etat vivant de la
//! machine pour l'application Reglages (anneau 3). Une ligne `cle=valeur` ;
//! les listes repetent la cle, champs separes par des tabulations.
//!
//! Rien n'est mesure ici : tout vient des releves que le bureau et BRDP lisent
//! deja. Reserve a `DEBUG`, comme le journal. Aucun secret (ni SSID provisionne,
//! ni cle).

use alloc::{string::String, vec::Vec};
use core::fmt::Write;
use crate::kernel::native::sync::SleepMutex;

pub fn texte() -> Vec<u8> {
    let mut t = String::with_capacity(4096);
    systeme(&mut t);
    t.push_str(&crate::kernel::diagnostic::lignes());
    reseau(&mut t);
    son_et_ecran(&mut t);
    radio(&mut t);
    usb(&mut t);
    materiel(&mut t);
    services(&mut t);
    crate::kernel::historique::lignes(&mut t);
    crate::kernel::pourquoi::lignes(&mut t);
    t.into_bytes()
}

/// `/proc/bouchaud/rapide` : ce que les widgets montrent, relu chaque seconde.
/// Rien de couteux ici.
pub fn rapide() -> Vec<u8> {
    use crate::drivers::{ac97, bluetooth, iwx::pilote as wifi, radio_pilotage};
    use crate::gui::atelier::{reglages, theme::Apparence};
    let mut t = String::with_capacity(512);
    let mut ligne = |cle: &str, v: u64| { let _ = writeln!(t, "{}={}", cle, v); };
    let m = crate::kernel::system_metrics::current().unwrap_or_default();
    if let Some(c) = m.cpu_busy_pct { ligne("cpu.charge", c); }
    if m.ram_total_bytes != 0 { ligne("memoire.pct", m.ram_used_bytes * 100 / m.ram_total_bytes); }
    if let Some(g) = m.gpu {
        ligne("gpu.charge", g.occupation_pct.into());
        ligne("cpu.temperature", g.coeur_c.into());
    }
    // Le bus PCI ne se parcourt qu'une fois.
    static PRESENT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
    let present = match PRESENT.load(core::sync::atomic::Ordering::Relaxed) {
        0 => {
            let p = wifi::present().is_some();
            PRESENT.store(1 + p as u8, core::sync::atomic::Ordering::Relaxed);
            p
        }
        p => p == 2,
    };
    ligne("wifi.present", present as u64);
    ligne("wifi.allume", radio_pilotage::wifi_allume() as u64);
    ligne("bluetooth.present", (crate::drivers::xhci_active::bt_present() || bluetooth::pilote::pret()) as u64);
    ligne("bluetooth.allume", radio_pilotage::bluetooth_allume() as u64);
    ligne("radio.en_cours", radio_pilotage::en_cours().into());
    ligne("son.pret", ac97::pret() as u64);
    ligne("son.volume", ac97::volume().into());
    ligne("son.muet", ac97::muet() as u64);
    ligne("ecran.sombre", (reglages::apparence() == Apparence::Sombre) as u64);
    ligne("ecran.luminosite", reglages::luminosite().into());
    if let Some(nom) = radio_pilotage::reseau() { let _ = writeln!(t, "wifi.reseau={}", nom); }
    t.into_bytes()
}

fn systeme(t: &mut String) {
    use crate::kernel::update as u;
    let _ = writeln!(t, "systeme.version={}", crate::kernel::blackbox::BUILD_COMMIT);
    if let Some(p) = u::passage() {
        let _ = writeln!(t, "systeme.emplacement={}", u::nom_slot(p.slot));
        let _ = writeln!(t, "systeme.demarrage={}", p.raison.texte());
    }
    let _ = writeln!(t, "systeme.sain={}", u::sante_confirmee() as u8);
    let _ = writeln!(t, "systeme.allume_s={}", crate::kernel::timer::monotonic_ms() / 1000);
    let m = crate::kernel::system_metrics::current().unwrap_or_default();
    let _ = writeln!(t, "cpu.coeurs={}", crate::arch::x86_64::smp::discovered_cpus());
    if let Some(c) = m.cpu_busy_pct {
        let _ = writeln!(t, "cpu.charge={}", c);
    }
    let _ = writeln!(t, "memoire.utilisee_mo={}", m.ram_used_bytes >> 20);
    let _ = writeln!(t, "memoire.totale_mo={}", m.ram_total_bytes >> 20);
    let _ = writeln!(t, "disque.nvme={}", m.nvme_present as u8);
    let _ = writeln!(t, "disque.lu_mo={}", m.nvme_read_bytes >> 20);
    let _ = writeln!(t, "disque.ecrit_mo={}", m.nvme_write_bytes >> 20);
    let _ = writeln!(t, "protection.mot={}", crate::gui::verrou::protege::a_un_mot_de_passe() as u8);
    let _ = match (crate::fs::chiffrement::actif(), crate::fs::chiffrement::progression()) {
        (true, None) => writeln!(t, "protection.disque=oui"),
        (true, Some(p)) => writeln!(t, "protection.disque=en_cours\nprotection.chiffre={p}"),
        _ => writeln!(t, "protection.disque={}", if crate::fs::atelier::chiffrable() { "possible" } else { "non" }),
    };
    let _ = writeln!(t, "place.etat={}", crate::fs::demenagement::etat());
    if let Some((fichiers, octets)) = crate::fs::demenagement::reste() {
        let _ = writeln!(t, "place.fichiers={fichiers}\nplace.mo={}", octets.div_ceil(1 << 20));
    }
    let _ = writeln!(t, "ecran.trames={}", m.desktop_frames);
    let _ = writeln!(t, "processus.nombre={}", crate::kernel::process::count());
}

fn reseau(t: &mut String) {
    use crate::drivers::{bluetooth, iwx::pilote as wifi};
    let ip = crate::net::our_ip();
    let _ = writeln!(t, "reseau.bail={}", crate::net::bail_obtenu() as u8);
    if crate::net::bail_obtenu() {
        let _ = writeln!(t, "reseau.adresse={}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]);
    }
    let _ = writeln!(t, "reseau.par_wifi={}", crate::drivers::e1000::wifi_porte_le_trafic() as u8);
    let _ = writeln!(t, "reseau.cable_recus={}", crate::drivers::rtl8168::releve().rx_paquets);
    let _ = writeln!(t, "wifi.etat={}", wifi::etat_court());
    let _ = writeln!(t, "wifi.connecte={}", wifi::wifi_connecte() as u8);
    let (emises, recues) = crate::drivers::e1000::compteurs_wifi();
    let _ = writeln!(t, "wifi.trames_emises={}", emises);
    let _ = writeln!(t, "wifi.trames_recues={}", recues);
    let _ = writeln!(t, "bluetooth.etat={}", bluetooth::pilote::etat_court());
}

/// La recherche Wi-Fi (3) ou Bluetooth (7) en cours et son dernier resultat.
/// Les autres actions ne publient pas leur texte.
fn radio(t: &mut String) {
    use crate::drivers::radio_pilotage;
    let _ = writeln!(t, "radio.en_cours={}", radio_pilotage::en_cours());
    let _ = writeln!(t, "radio.terminees={}", radio_pilotage::terminees());
    if let Some(nom) = radio_pilotage::reseau() {
        let _ = writeln!(t, "wifi.reseau={}", nom);
    }
    if let Some((adresse, actif)) = radio_pilotage::appareil() {
        let _ = writeln!(t, "bluetooth.appareil={}\t{}", adresse, actif as u8);
    }
    let Some((action, reussie, texte)) = radio_pilotage::dernier() else { return };
    let _ = writeln!(t, "radio.action={}", action);
    let _ = writeln!(t, "radio.reussie={}", reussie as u8);
    let _ = writeln!(t, "radio.message={}", texte.lines().next().unwrap_or(""));
    if action == 3 || action == 7 {
        for l in texte.lines().take(40) {
            let _ = writeln!(t, "radio.ligne={}", l);
        }
    }
}

fn son_et_ecran(t: &mut String) {
    use crate::drivers::ac97;
    use crate::gui::atelier::{reglages, theme::Apparence};
    let _ = writeln!(t, "son.pret={}", ac97::pret() as u8);
    if ac97::pret() {
        let _ = writeln!(t, "son.volume={}", ac97::volume());
        let _ = writeln!(t, "son.muet={}", ac97::muet() as u8);
        // Une ligne par prise : noeud, genre, branchee (vide : elle ne sait pas
        // le dire), en service.
        for (noeud, genre, branchee, active) in crate::drivers::hda::prises() {
            let branchee = branchee.map_or("", |b| if b { "1" } else { "0" });
            let _ = writeln!(t, "son.prise={}\t{}\t{}\t{}", noeud, genre, branchee, active as u8);
        }
        let _ = writeln!(t, "son.sortie_choisie={}", crate::drivers::hda::sorties().manuelle as u8);
    }
    let _ = writeln!(t, "ecran.largeur={}", crate::gui::framebuffer::width());
    let _ = writeln!(t, "ecran.hauteur={}", crate::gui::framebuffer::height());
    let _ = writeln!(t, "ecran.sombre={}", (reglages::apparence() == Apparence::Sombre) as u8);
    let _ = writeln!(t, "ecran.luminosite={}", reglages::luminosite());
}

fn usb(t: &mut String) {
    for (nom, valeur) in crate::drivers::xhci_active::releve_entrees() {
        let _ = writeln!(t, "usb.{}={}", nom, valeur);
    }
    {
        static DERNIER: SleepMutex<Vec<(u16, u16, &'static str, &'static str)>> = SleepMutex::new(Vec::new());
        let mut dernier = DERNIER.lock();
        if let Some(liste) = crate::drivers::xhci_active::appareils() { *dernier = liste; }
        for (vendeur, produit, genre, debit) in dernier.iter() {
            let _ = writeln!(t, "usb.appareil={:04x}:{:04x}\t{}\t{}", vendeur, produit, genre, debit);
        }
    }
    let (trouves, prets, ..) = crate::drivers::xhci_active::stockage_stats();
    let _ = writeln!(t, "usb.stockages={}", trouves);
    let _ = writeln!(t, "usb.stockages_prets={}", prets);
}

fn materiel(t: &mut String) {
    crate::arch::x86_64::pci::parcours(&mut |d| {
        let _ = writeln!(t, "pci={:04x}:{:04x}\t{:02x}\t{:02x}", d.vendor, d.device, d.class, d.subclass);
        true
    });
}

fn services(t: &mut String) {
    crate::kernel::services::publie_les_indicateurs();
    crate::gui::services::releve_si_du();
    crate::kernel::services::avec_atelier(|atelier| {
        for e in atelier.entrees[..atelier.connues].iter() {
            let _ = writeln!(
                t, "service={}\t{}\t{}\t{}\t{}",
                e.id.texte(), e.genre.nom(), e.etat.nom(), e.raison.texte(),
                e.kpi.rss_octets.map_or(0, |o| o >> 20),
            );
        }
    });
}
