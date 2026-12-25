//! BOUCHAUD_DIAGNOSTIC_V1, cote noyau : releve la machine pour
//! `bouchaud_agent_core::diagnostic`, qui juge et parle. Commandes `diagnostic`
//! et `permissions` du terminal, et veille qui previent par une notification.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bouchaud_agent_core::diagnostic::{self as d, Machine, Veille};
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
            m.limite_w = Some(g.limite_w.into());
        }
    }
    m.disque = crate::fs::atelier::occupation();
    m.reseau_adresse = crate::net::bail_obtenu();
    m.mise_a_jour_saine = crate::kernel::update::passage().map(|_| crate::kernel::update::sante_confirmee());
    m
}

fn vers(p: Permission) -> &'static str {
    match p {
        Permission::Reseau => "à Internet",
        Permission::Fichiers => "à vos fichiers",
        Permission::Cles => "à vos clés USB",
        Permission::Graphique => "à la carte graphique",
    }
}

/// La part d'un coeur prise par chaque programme pendant une seconde.
fn programmes() -> Vec<(String, u32)> {
    let avant = task::charges_graphiques();
    let debut = timer::monotonic_ns();
    task::sleep_ticks(timer::TICKS_PER_SECOND);
    let ecoule = timer::monotonic_ns().saturating_sub(debut).max(1);
    let noms = task::processes();
    task::charges_graphiques().iter().filter_map(|c| {
        let depuis = avant.iter().find(|a| a.pid == c.pid).map_or(0, |a| a.cpu_ns);
        let part = (c.cpu_ns.saturating_sub(depuis).saturating_mul(100) / ecoule) as u32;
        let p = noms.iter().find(|p| p.pid == c.pid)?;
        (part != 0).then(|| (p.metadata.lock().name.clone(), part))
    }).collect()
}

/// `diagnostic [lenteur|chaleur]`
pub fn commande(theme: &str) -> String {
    let mut m = machine();
    m.programmes = programmes();
    m.refus = autorisations::journal().into_iter()
        .filter(|l| matches!(l.evenement, Evenement::Bloque))
        .map(|l| (l.application, vers(l.permission).to_string())).collect();
    d::raconte(&m, theme)
}

/// `/proc/bouchaud/diagnostic` : la date et l'etat, joints par l'Assistant a une
/// question sur la machine. Sans attente ni parcours : seuls les programmes
/// (une seconde de mesure) y manquent.
pub fn releve() -> String {
    let mut t = String::new();
    if let Some(ns) = crate::kernel::abi::realtime_ns_ancree() {
        let s = (ns / 1_000_000_000) as i64;
        let s = s + crate::arch::x86_64::fuseau::decalage_paris_s(s);
        t.push_str(&d::date_en_francais(s));
        t.push('\n');
    }
    t.push_str(&d::raconte(&machine(), ""));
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

/// Une fois par seconde, depuis le fil des mesures. Ne lit que des releves deja
/// faits : ni disque, ni parcours des processus.
pub fn veille() {
    let m = machine();
    let alerte = VEILLE.lock().observe(&m, timer::monotonic_ms());
    if let Some(c) = alerte {
        crate::gui::notifications::pose(crate::gui::notifications::Icone::Alerte, d::titre(c.sujet), &c.dit,
            crate::gui::notifications::Cible::Moniteur);
    }
}
