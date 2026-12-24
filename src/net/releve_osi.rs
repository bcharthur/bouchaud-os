//! BOUCHAUD_OSI_RING3_V1 : `/proc/bouchaud/osi`, le systeme couche par couche.
//!
//! Le noyau ne fait que relever ; `/bin/osi-gui` (anneau 3) dessine. Aucune
//! requete reseau n'est emise. Une ligne par mesure, champs separes par des
//! tabulations, faite pour etre lue par un humain, une application ou un agent :
//!
//!   osi 1 <ms depuis le demarrage>
//!   couche <n> <nom> <ok|alerte|arret> <resume>
//!   debit <n> <octets recus> <octets emis>
//!   <n> <mesure> <valeur>
//!
//! La couche 0 est la machine elle-meme : prises, disques, ecran, memoire.
//! Reserve a `DEBUG`, comme le journal : il nomme adresses et peripheriques.
use crate::{
    drivers::e1000 as nic,
    net::{
        self,
        tableau::{self, Mesure::*},
        transport::retransmission as tcp,
    },
};
use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;

const NOMS: [&str; 7] = [
    "Physique", "Liaison", "Réseau", "Transport", "Session", "Présentation", "Application",
];

type Ligne = (&'static str, String);

fn ip(a: [u8; 4], pret: bool) -> String {
    if !pret || a == [0; 4] {
        return "Non configurée".into();
    }
    format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}
fn paire(a: u64, b: u64) -> String {
    format!("{}  /  {}", a, b)
}
fn octets(v: u64) -> String {
    if v >= 1048576 {
        format!("{}.{:01} Mio", v / 1048576, (v % 1048576) * 10 / 1048576)
    } else if v >= 1024 {
        format!("{}.{:01} Kio", v / 1024, (v % 1024) * 10 / 1024)
    } else {
        format!("{} o", v)
    }
}
/// La machine : ce qui est branche, et ce qui travaille.
fn materiel(t: &mut String) {
    use crate::drivers::{hda, xhci_active as usb};
    let mut l = |nom: &str, v: String| { let _ = writeln!(t, "0\t{}\t{}", nom, v); };
    let m = crate::kernel::system_metrics::current().unwrap_or_default();
    l("Cœurs logiques", format!("{}", crate::arch::x86_64::smp::discovered_cpus()));
    l("Charge du processeur", m.cpu_busy_pct.map_or("Non mesurée".into(), |c| format!("{} %", c)));
    l("Mémoire utilisée / totale", format!("{} / {} Mio", m.ram_used_bytes >> 20, m.ram_total_bytes >> 20));
    // La carte graphique, releve par la meme source que `/proc/bouchaud/metrics`.
    let rien = || String::from("Non mesuré");
    let g = |f: &dyn Fn(&crate::drivers::amd::telemetrie::Mesures) -> String| m.gpu.as_ref().map_or_else(rien, f);
    l("Carte graphique", m.gpu_name.map_or("Aucun pilote".into(), String::from));
    l("Occupation graphique", g(&|m| format!("{} %", m.occupation_pct)));
    l("Fréquence graphique", g(&|m| format!("{} MHz, mémoire {} MHz", m.mhz, m.memoire_mhz)));
    l("Mémoire graphique", m.gpu_memory.map_or_else(rien, |(prise, total)| format!("{} / {} Mio", prise >> 20, total >> 20)));
    l("Température graphique", g(&|m| format!("{} °C, puce {} °C", m.temperature_c, m.puce_c)));
    // Processeur et carte partagent une alimentation : la puce n'a qu'une puissance.
    l("Puissance de la puce", g(&|m| format!("{} W, limite {} W", m.puissance_w, m.limite_w)));
    l("Travaux graphiques", m.gpu_jobs_per_sec.map_or_else(rien, |v| format!("{} par s, {} programme(s)", v, m.gpu_clients.unwrap_or(0))));
    l("Pannes graphiques", format!("{}", m.gpu_faults));
    l("Fréquence du processeur", m.cpu_mhz.map_or_else(rien, |(haut, moyen)| format!("{} MHz, moyenne {} MHz", haut, moyen)));
    l("Cœur le plus chaud", g(&|m| format!("{} °C", m.coeur_c)));
    l("Images par seconde", match (m.desktop_fps, m.display_millihz) {
        (Some(i), Some(hz)) => format!("{} par s, écran à {} Hz", i, (hz + 500) / 1000),
        (Some(i), None) => format!("{} par s", i),
        _ => rien(),
    });
    l("Programmes en cours", format!("{}", crate::kernel::process::count()));
    l("Écran", format!("{} × {}", crate::gui::framebuffer::width(), crate::gui::framebuffer::height()));
    l("Images composées", format!("{}", m.desktop_frames));
    l("Disque NVMe", if m.nvme_present { "Présent" } else { "Absent" }.into());
    l("NVMe lus / écrits", format!("{} / {} Mio", m.nvme_read_bytes >> 20, m.nvme_write_bytes >> 20));
    let prises = hda::prises();
    if prises.is_empty() {
        l("Prises audio", "Aucune prise détectable".into());
    }
    for (n, genre, branchee, courante) in prises {
        let etat = match branchee { Some(true) => "Branchée", Some(false) => "Vide", None => "Ne se mesure pas" };
        l(&format!("Prise audio {:#04x} {}", n, genre), format!("{}{}", etat, if courante { ", en service" } else { "" }));
    }
    for (nom, v) in usb::releve_entrees() {
        let clair = match nom {
            "claviers" => "USB claviers", "souris" => "USB souris", "concentrateurs" => "USB concentrateurs",
            "branchements" => "USB branchements vus", "branchements_rates" => "USB branchements ratés",
            "rapports_clavier" => "USB messages du clavier", "rapports_souris" => "USB messages de la souris",
            "erreurs_hid" => "USB erreurs d'entrée", "reprises_hid" => "USB reprises d'entrée",
            _ => "USB transports cassés",
        };
        l(clair, format!("{}", v));
    }
    let (trouves, prets, ..) = usb::stockage_stats();
    l("USB stockages prêts / trouvés", format!("{} / {}", prets, trouves));
    let mut pci = 0;
    crate::arch::x86_64::pci::parcours(&mut |_| { pci += 1; true });
    l("Composants PCI", format!("{}", pci));
}

pub fn texte() -> Vec<u8> {
    let ms = crate::kernel::timer::monotonic_ns() / 1_000_000;
    let r = tableau::RX.lit();
    let t = tableau::TX.lit();
    let pret = nic::is_ready();
    let lien = pret && nic::link_up();
    let wifi = nic::wifi_porte_le_trafic();
    let rtl = nic::using_rtl8168() && !wifi;
    let pilote = if pret {
        nic::nom_pilote()
    } else {
        "Indisponible"
    };
    let q = net::qualite_lien();
    let vitesse = if !lien {
        "Hors ligne".into()
    } else if wifi || q.vitesse_mbps == 0 {
        "Lien actif".into()
    } else {
        format!("{} Mbit/s", q.vitesse_mbps)
    };
    let config = net::ipv4_ready();
    let adresse = ip(net::our_ip(), config);
    let mac = nic::mac();
    let mut lignes: [Vec<Ligne>; 7] = core::array::from_fn(|_| Vec::new());
    macro_rules! l {
        ($c:expr,$nom:expr,$val:expr) => {
            lignes[$c - 1].push(($nom, format!("{}", $val)))
        };
    }
    l!(
        1,
        "Interface",
        if !pret {
            "Absente"
        } else if wifi {
            "Wi-Fi"
        } else {
            "Ethernet"
        }
    );
    l!(1, "Pilote", pilote);
    l!(1, "Lien", if lien { "Connecté" } else { "Déconnecté" });
    l!(
        1,
        "Vitesse négociée",
        if lien && !wifi && q.vitesse_mbps > 0 {
            vitesse.as_str()
        } else {
            "Indisponible"
        }
    );
    l!(
        1,
        "Duplex",
        if !lien || !rtl {
            "Indisponible"
        } else if q.duplex_complet {
            "Intégral"
        } else {
            "Semi-duplex"
        }
    );
    let carte = rtl.then(crate::drivers::rtl8168::releve);
    let (a, b) = if let Some(ref k) = carte {
        (k.reparations_demandees, k.reparations_executees)
    } else {
        nic::compteurs_reparation()
    };
    l!(1, "Réparations demandées / exécutées", paire(a, b));
    if rtl {
        l!(1, "Trames perdues par la carte", q.trames_perdues);
        l!(
            1,
            "Réceptions abîmées",
            crate::drivers::rtl8168::rx_abimees()
        );
        l!(
            1,
            "Trous de l’anneau RX",
            crate::drivers::rtl8168::trous_sautes()
        );
    }
    l!(1, "Saturations TX filaires", nic::tx_anneau_plein());
    l!(
        2,
        "MAC active",
        if pret {
            format!(
                "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
            )
        } else {
            "Indisponible".into()
        }
    );
    l!(2, "Trames reçues / émises", paire(r.trames, t.trames));
    l!(2, "Octets reçus", r.octets);
    l!(2, "Octets émis", t.octets);
    l!(2, "ARP reçues / émises", paire(r.arp, t.arp));
    l!(2, "Autres ou tronquées RX / TX", paire(r.autres, t.autres));
    let (routees, arp, dhcp, resolus, echecs, non_emis) = net::compteurs_routage();
    l!(2, "Résolutions ARP / échecs", paire(resolus, echecs));
    l!(2, "ARP non émis", non_emis);
    let (tx, rx) = nic::compteurs_wifi();
    l!(2, "Wi-Fi RX / TX", paire(rx, tx));
    let (essais, entrees, trames, _) = net::compteurs_drainage();
    l!(2, "Drainages lancés / tentés", paire(entrees, essais));
    l!(2, "Trames drainées", trames);
    l!(3, "Adresse IPv4", adresse);
    l!(3, "Masque", ip(net::masque(), config));
    l!(3, "Passerelle", ip(net::gateway(), config));
    l!(
        3,
        "Configuration",
        if net::bail_obtenu() {
            "DHCP"
        } else if net::lab_ics_fallback_active() {
            "Secours ICS"
        } else {
            "Sans bail"
        }
    );
    l!(3, "IPv4 RX / TX", paire(r.ipv4, t.ipv4));
    l!(3, "IPv6 RX / TX", paire(r.ipv6, t.ipv6));
    l!(3, "ICMP RX / TX", paire(r.icmp, t.icmp));
    l!(3, "Trames routées", routees);
    l!(3, "Dont ARP / DHCP", paire(arp, dhcp));
    l!(3, "Démarrage réseau", net::nom_verdict());
    l!(4, "TCP RX / TX", paire(r.tcp, t.tcp));
    l!(4, "UDP RX / TX", paire(r.udp, t.udp));
    let (poignees, syn, min, max, moy) = tcp::stats_poignee();
    let (renvois, rapides, mesures, srtt, rto, _, sommeils) = tcp::stats();
    let (non_partis, renv, rap, pertes, pleine) = tcp::stats_sockets();
    l!(4, "Ouvertures TCP / SYN renvoyés", paire(poignees, syn));
    l!(
        4,
        "RTT min / moyen / max",
        if mesures == 0 {
            "Non mesuré".into()
        } else {
            format!("{} / {} / {} ms", min, moy, max)
        }
    );
    l!(
        4,
        "Dernier SRTT / RTO",
        if rto == 0 {
            "Non mesuré".into()
        } else {
            format!("{} / {} ms", srtt, rto)
        }
    );
    l!(4, "Renvois TCP / rapides", paire(renvois, rapides));
    l!(4, "Attentes endormies", sommeils);
    l!(4, "Sockets non envoyés", non_partis);
    l!(4, "Renvois socket / rapides", paire(renv, rap));
    l!(4, "Abandons / files pleines", paire(pertes, pleine));
    let (conn, ok, ko, cmd) = net::diag_distant::serveur::compteurs();
    l!(5, "Connexions BRDP", conn);
    l!(5, "Authentifications réussies", ok);
    l!(5, "Authentifications refusées", ko);
    l!(5, "Commandes BRDP", cmd);
    l!(5, "Négociations TLS abouties", TlsOk.lit());
    l!(5, "Échecs de négociation", TlsErreur.lit());
    l!(5, "Réutilisations HTTPS réussies", Reemploi.lit());
    l!(6, "Négociations TLS", TlsOk.lit());
    l!(6, "Certificat et nom validés", Confiance.lit());
    l!(6, "HTTP/2 négocié par ALPN", H2.lit());
    l!(6, "Décodages HTTP réussis", DecodeOk.lit());
    l!(6, "Décodages en échec", DecodeErreur.lit());
    l!(6, "Volume avant décodage", octets(Compresse.lit()));
    l!(6, "Volume après décodage", octets(Decompresse.lit()));
    let d = net::dhcp::compteurs();
    l!(7, "DNS configuré", ip(net::dns_server(), config));
    l!(
        7,
        "Résolutions DNS / échecs",
        paire(DnsOk.lit(), DnsErreur.lit())
    );
    l!(7, "Réponses en cache", DnsCache.lit());
    l!(
        7,
        "DHCP découvertes / offres",
        paire(d.discover_envoyes, d.offres_vues)
    );
    l!(
        7,
        "DHCP requêtes / accords",
        paire(d.requests_envoyes, d.acks_vus)
    );
    l!(
        7,
        "HTTPS terminés / sans données",
        paire(Https.lit(), VideHttps.lit())
    );
    l!(7, "Données HTTPS reçues", octets(OctetsHttps.lit()));
    l!(7, "Réponses HTTP analysées", Http.lit());
    l!(7, "Corps HTTP", octets(OctetsHttp.lit()));
    let (dat, evt, o, ab) = net::diag_distant::telemetrie::compteurs();
    l!(7, "Télémétrie envois / abandons", paire(dat, ab));
    l!(7, "Événements / octets", paire(evt, o));
    if let Some(k) = carte {
        l!(1, "Génération RTL", k.generation);
        l!(1, "Identifiant XID", format!("0x{:03x}", k.xid));
        l!(1, "Profil de repli", if k.repli { "Oui" } else { "Non" });
        l!(
            1,
            "Registres commande / IRQ",
            format!("{:#04x} / {:#06x}", k.chip_cmd, k.intr_status)
        );
        l!(1, "Interruptions lues", k.isr_lectures);
        l!(
            1,
            "IRQ RX valides / erreurs",
            paire(k.isr_rx_ok, k.isr_rx_err)
        );
        l!(
            1,
            "Débordements RX / FIFO",
            paire(k.isr_rx_overflow, k.isr_rx_fifo_over)
        );
        l!(
            1,
            "Erreurs TX / système",
            paire(k.isr_tx_err, k.isr_system_error)
        );
        l!(1, "Changements de lien", k.isr_link_chg);
        l!(1, "Carte absente en IRQ", k.isr_carte_absente);
        l!(
            1,
            "Arrêts RX / moteur confirmé",
            paire(k.rx_arret_detecte, k.rx_moteur_bas_confirme)
        );
        l!(
            1,
            "Reprises RX / échecs",
            paire(k.rx_reprises, k.rx_reprises_echouees)
        );
        l!(
            1,
            "Reprises différées / sans effet",
            paire(k.reprises_differees, k.reprises_sans_effet as u64)
        );
        l!(
            1,
            "Réinitialisations / réussites",
            paire(k.reinitialisations, k.reinitialisations_ok)
        );
        l!(1, "Réinitialisations sans effet", k.reinit_sans_effet);
        l!(
            1,
            "Réparations refusées",
            k.reparations_refusees_sans_preuve
        );
        l!(
            1,
            "Réparation en attente",
            if k.reparation_differee_en_attente {
                "Oui"
            } else {
                "Non"
            }
        );
        l!(
            1,
            "Motif / degré de réparation",
            paire(k.reparation_raison, k.reparation_degre)
        );
        l!(
            1,
            "Preuves RX sans progression",
            k.preuves_rx_sans_progres_consommees
        );
        l!(
            1,
            "Verdict en attente",
            if k.verdict_en_attente { "Oui" } else { "Non" }
        );
        l!(
            1,
            "État de l’anneau",
            k.invariant.unwrap_or("Aucune anomalie")
        );
        let age = |ns: u64| {
            if ns == 0 {
                "Aucune mesure".into()
            } else {
                format!("{} ms", ms.saturating_sub(ns / 1_000_000))
            }
        };
        l!(2, "Depuis la dernière réception", age(k.rx_dernier_ns));
        l!(2, "Depuis le dernier envoi", age(k.tx_dernier_ns));
        l!(2, "Depuis la dernière fin TX", age(k.tx_dernier_termine_ns));
        l!(2, "Dernier descripteur CPU", k.rx_dernier_desc_cpu);
        l!(
            2,
            "État du descripteur RX",
            format!("{:#010x}", k.rx_desc_courant)
        );
        l!(
            2,
            "Paquets carte RX / TX",
            paire(k.rx_paquets, k.tx_paquets)
        );
        l!(2, "Octets carte RX / TX", paire(k.rx_octets, k.tx_octets));
        l!(2, "Index RX / TX", paire(k.rx_cur as u64, k.tx_cur as u64));
        l!(
            2,
            "Descripteurs RX carte / CPU",
            paire(k.rx_desc_materiel as u64, k.rx_desc_processeur as u64)
        );
        l!(2, "Descripteurs TX occupés", k.tx_desc_possedes);
        l!(
            2,
            "TX en file / terminés",
            paire(k.tx_enfiles, k.tx_termines)
        );
        l!(2, "TX confirmés par IRQ", k.tx_ok_isr);
        l!(2, "RX abandonnées", k.rx_abandonnees);
        l!(
            2,
            "RX réarmements / restitutions",
            paire(k.rx_rearmements, k.rx_own_rendus)
        );
        l!(
            2,
            "RX sans descripteur / progression",
            paire(k.rx_ok_sans_descripteur, k.rx_ok_sans_progres)
        );
        l!(2, "Tours complets de l’anneau RX", k.rx_tours_cpu);
        l!(
            2,
            "Restitutions premier / deuxième tour",
            paire(k.rx_rendus_tour1, k.rx_rendus_tour2)
        );
        l!(
            2,
            "Réarmés puis réutilisés",
            paire(k.rx_rearmes_tour1, k.rx_reutilises_tour2)
        );
    }
    let (arp, icmp, tcp, poses, retires, perdus, occupation) = net::diag_distant::etat_ingress();
    l!(3, "Diagnostic ARP / ICMP", paire(arp, icmp));
    l!(
        3,
        "File diagnostic entrées / sorties",
        paire(poses, retires)
    );
    l!(
        3,
        "File diagnostic en attente / perdus",
        paire(occupation, perdus)
    );
    l!(4, "TCP vers le diagnostic", tcp);
    l!(4, "Échantillons RTT", mesures);
    let (tries, diag, normale, deux) = net::diag_distant::compteurs();
    l!(
        3,
        "Paquets triés / rejetés",
        paire(tries, net::diag_distant::jetees())
    );
    l!(3, "Pile standard / diagnostic", paire(normale, diag));
    l!(3, "Diffusion aux deux piles", deux);
    let (a, b) = net::rx_recuperation::compteurs();
    l!(1, "Reprises efficaces / inefficaces", paire(a, b));
    l!(7, "Tentatives DHCP", d.tentatives);
    l!(7, "Dernière étape DHCP", d.derniere_etape.nom());
    for (nom, n) in [
        "DNS reçus Ethernet",
        "DNS reçus IPv4",
        "DNS reçus UDP",
        "DNS mis en file",
        "DNS sortis de file",
        "DNS socket trouvé",
        "DNS socket occupé",
        "DNS livrés au socket",
        "DNS disponibles en lecture",
        "DNS lus",
        "DNS lectures sans données",
    ]
    .into_iter()
    .zip(net::sonde_dns::releve())
    {
        l!(7, nom, n);
    }
    let titres = [
        vitesse,
        format!("{} trames RX", r.trames),
        adresse,
        format!("{} TCP reçus", r.tcp),
        format!("{} accès BRDP", ok),
        format!("{} décodages", DecodeOk.lit()),
        format!("{} résolutions DNS", DnsOk.lit()),
    ];
    // `alerte` : la couche existe mais ne rend pas son service.
    let etats = [
        if lien { "ok" } else { "arret" },
        if r.trames > 0 { "ok" } else if lien { "alerte" } else { "arret" },
        if config { "ok" } else if lien { "alerte" } else { "arret" },
        if r.tcp + r.udp > 0 { "ok" } else { "arret" },
        if ok > 0 || TlsOk.lit() > 0 { "ok" } else { "arret" },
        if DecodeErreur.lit() > DecodeOk.lit() { "alerte" } else { "ok" },
        if DnsErreur.lit() > DnsOk.lit() { "alerte" } else { "ok" },
    ];
    let mut s = String::with_capacity(12 * 1024);
    let _ = writeln!(s, "osi\t1\t{}", ms);
    let _ = writeln!(s, "couche\t0\tMatériel\tok\t{} cœurs", crate::arch::x86_64::smp::discovered_cpus());
    materiel(&mut s);
    for c in 0..7 {
        let _ = writeln!(s, "couche\t{}\t{}\t{}\t{}", c + 1, NOMS[c], etats[c], titres[c]);
        for (nom, v) in &lignes[c] {
            let _ = writeln!(s, "{}\t{}\t{}", c + 1, nom, v);
        }
    }
    let _ = writeln!(s, "debit\t2\t{}\t{}", r.octets, t.octets);
    s.into_bytes()
}
