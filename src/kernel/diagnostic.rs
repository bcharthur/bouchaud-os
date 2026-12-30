//! BOUCHAUD_DIAGNOSTIC_V1, cote noyau : releve la machine pour
//! `bouchaud_agent_core::diagnostic`, qui juge et parle. Commandes `diagnostic`
//! et `permissions` du terminal, et veille qui previent par une notification.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bouchaud_agent_core::diagnostic::{self as d, Machine, Veille};
use bouchaud_agent_core::materiel::{self, Piece, Role};
use crate::drivers::amd::telemetrie::{BRIDE_CHALEUR, BRIDE_PUISSANCE};
use crate::kernel::security::{autorisations, permissions::{Evenement, Permission}};
use crate::kernel::sync::SpinLock;
use crate::kernel::{system_metrics, task, timer};

fn machine() -> Machine {
    let mut m = Machine { coeurs: crate::arch::x86_64::smp::discovered_cpus() as u32, ..Machine::default() };
    if let Some(s) = system_metrics::current() {
        m.cpu_pct = s.cpu_busy_pct.map(|p| p as u32);
        m.ram_utilisee_mo = s.ram_used_bytes >> 20;
        m.ram_totale_mo = s.ram_total_bytes >> 20;
        m.reseau_present = s.net_present;
        m.ecran_hz = s.display_millihz.map(|h| (h / 1000) as u32);
        m.images_par_s = s.desktop_fps.map(|f| f as u32);
        if let Some(g) = s.gpu {
            m.cpu_c = Some(g.coeur_c.into());
            m.gpu_c = Some(g.temperature_c.into());
            m.gpu_pct = Some(g.occupation_pct.into());
            m.puissance_w = Some(g.puissance_w.into());
            m.retenue_puissance = g.bride & BRIDE_PUISSANCE != 0;
            m.retenue_chaleur = g.bride & BRIDE_CHALEUR != 0;
        }
    }
    m.disque = crate::fs::atelier::occupation();
    m.reseau_adresse = crate::net::bail_obtenu();
    m.incidents = crate::kernel::incidents::recents();
    m.pieces = pieces();
    m.mise_a_jour_saine = crate::kernel::update::passage().map(|_| crate::kernel::update::sante_confirmee());
    m
}

/// Les composants du bus dont une personne se sert, et si le systeme a leur
/// pilote. Pas s'il sert en ce moment : le son, par exemple, attend d'etre utile.
fn pieces() -> Vec<Piece> {
    use crate::drivers::{amd, e1000::{self, Puce}, iwx, rtl8168};
    use materiel::Pilote;
    let mut v = Vec::new();
    crate::arch::x86_64::pci::parcours(&mut |d| {
        let Some(role) = materiel::role(d.class, d.subclass) else { return true };
        let pilote = match role {
            Role::Ecran => amd::telemetrie::nom().is_some() && d.vendor == 0x1002,
            // IDE, AHCI, NVMe : des interfaces communes a toutes les marques.
            Role::Disque => true,
            Role::Raid => false,
            Role::Cable => match e1000::puce(d) {
                Some(Puce::Integree) => { v.push(Piece { vendeur: d.vendor, appareil: d.device, role, pilote: Pilote::JamaisEssaye }); return true }
                Some(_) => true,
                None => rtl8168::is_supported(d),
            },
            Role::Wifi => iwx::pilote::present().is_some_and(|w| (w.vendor, w.device) == (d.vendor, d.device)),
            // HD Audio est une interface commune ; un DSP (04:01, 04:80) ne l'est pas.
            Role::Son => d.subclass == 0x03 || (d.vendor, d.device) == (0x8086, 0x2415),
            // xHCI seulement : les anciens controleurs doublent souvent ses ports.
            Role::Usb => d.prog_if == 0x30,
        };
        v.push(Piece { vendeur: d.vendor, appareil: d.device, role, pilote: if pilote { Pilote::Oui } else { Pilote::Aucun } });
        true
    });
    v
}

fn vers(p: Permission) -> &'static str {
    match p {
        Permission::Reseau => "à Internet",
        Permission::Fichiers => "à vos fichiers",
        Permission::Cles => "à vos clés USB",
        Permission::Graphique => "à la carte graphique",
        Permission::Voisinage => "à votre réseau local",
    }
}

/// Les deux derniers releves du temps processeur, un par seconde.
struct Charges { avant: (u64, Vec<(u32, u64)>), dernier: (u64, Vec<(u32, u64)>) }
static CHARGES: SpinLock<Charges> = SpinLock::new(Charges { avant: (0, Vec::new()), dernier: (0, Vec::new()) });

/// La part d'un coeur prise par chaque programme depuis une a deux secondes.
/// Sans attente : le terminal appelle depuis le fil qui peint le bureau.
fn programmes() -> Vec<(String, u32)> {
    let (debut, avant) = CHARGES.lock().avant.clone();
    if debut == 0 { return Vec::new(); }
    let ecoule = timer::monotonic_ns().saturating_sub(debut).max(1);
    let noms = task::processes();
    task::charges_graphiques().iter().filter_map(|c| {
        let depuis = avant.iter().find(|a| a.0 == c.pid).map_or(0, |a| a.1);
        let part = (c.cpu_ns.saturating_sub(depuis).saturating_mul(100) / ecoule) as u32;
        let p = noms.iter().find(|p| p.pid == c.pid)?;
        (part != 0).then(|| (p.metadata.lock().name.clone(), part))
    }).collect()
}

/// La machine, ses programmes et les acces qu'elle a refuses.
fn complete() -> Machine {
    let mut m = machine();
    m.programmes = programmes();
    m.refus = autorisations::journal().into_iter()
        .filter(|l| matches!(l.evenement, Evenement::Bloque))
        .map(|l| (l.application, vers(l.permission).to_string())).collect();
    m
}

/// Pour les Reglages (`etat_systeme`) : les constats, un par ligne.
pub fn lignes() -> String { d::releve(&complete()) }

/// `diagnostic [lenteur|chaleur|incidents|materiel]`
pub fn commande(theme: &str) -> String {
    match theme {
        "incidents" => return crate::kernel::incidents::raconte(),
        "materiel" | "matériel" => return bouchaud_agent_core::materiel::raconte(&pieces()),
        _ => {}
    }
    d::raconte(&complete(), theme)
}

/// `/proc/bouchaud/diagnostic` : la date et l'etat, joints par l'Assistant a une
/// question sur la machine.
pub fn releve() -> String {
    let mut t = String::new();
    if let Some(ns) = crate::kernel::abi::realtime_ns_ancree() {
        let s = (ns / 1_000_000_000) as i64;
        let s = s + crate::arch::x86_64::fuseau::decalage_paris_s(s);
        t.push_str(&d::date_en_francais(s));
        t.push('\n');
    }
    let mut m = machine();
    m.programmes = programmes();
    t.push_str(&d::raconte(&m, ""));
    t
}

/// `permissions [journal]`
pub fn permissions(journal: bool) -> String {
    let mut t = String::new();
    if journal {
        let maintenant = timer::monotonic_ms();
        for l in autorisations::journal().iter().take(20) {
            let fait = match l.evenement {
                Evenement::Autorise => "vous avez permis l'accès",
                Evenement::Refuse => "vous avez refusé l'accès",
                Evenement::Retire => "vous avez retiré l'accès",
                Evenement::SansReponse => "sans réponse de votre part, pas d'accès",
                Evenement::Utilise => "a utilisé son accès",
                Evenement::Bloque => "a été bloqué : accès",
                Evenement::Choisi => "vous lui avez choisi un fichier :",
            };
            let age = maintenant.saturating_sub(l.quand_ms) / 60_000;
            t.push_str(&alloc::format!("  il y a {:>4} min  {} : {} {}", age, l.application, fait, vers(l.permission)));
            if !l.objet.is_empty() { t.push_str(&alloc::format!(" ({})", l.objet)); }
            if l.fois > 1 { t.push_str(&alloc::format!(", {} fois", l.fois)); }
            t.push('\n');
        }
        if t.is_empty() { t.push_str("Aucune application n'a rien demandé depuis le démarrage.\n"); }
    } else {
        for (nom, accordees) in autorisations::accordees() {
            let liste: Vec<&str> = accordees.into_iter().map(vers).collect();
            t.push_str(&alloc::format!("  {} : {}\n", nom, if liste.is_empty() { "aucun accès".to_string() } else { alloc::format!("accès {}", liste.join(", ")) }));
        }
        if t.is_empty() { t.push_str("Aucune application téléchargée.\n"); }
        t.push_str("Pour changer : l'application Permissions.\n");
    }
    t
}

static VEILLE: SpinLock<Veille> = SpinLock::new(Veille::neuve());

/// Une fois par seconde, depuis le fil des mesures. Ne touche pas au disque.
pub fn veille() {
    let charges = (timer::monotonic_ns(), task::charges_graphiques().iter().map(|c| (c.pid, c.cpu_ns)).collect());
    // L'ancien releve est rendu hors du verrou.
    let _ancien = {
        let mut c = CHARGES.lock();
        let dernier = core::mem::replace(&mut c.dernier, charges);
        core::mem::replace(&mut c.avant, dernier)
    };
    let m = machine();
    let alerte = VEILLE.lock().observe(&m, timer::monotonic_ms());
    if let Some(c) = alerte {
        crate::gui::notifications::pose(crate::gui::notifications::Icone::Alerte, d::titre(c.sujet), &c.dit,
            crate::gui::notifications::Cible::Moniteur);
    }
}
