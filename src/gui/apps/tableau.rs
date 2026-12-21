//! Tableau de bord OSI. Un relevé partagé par seconde, sans requête réseau.
use crate::{
    drivers::e1000 as nic,
    gui::{font, framebuffer as fb},
    kernel::sync::SpinLock,
    net::{
        self,
        tableau::{self, Mesure::*},
        transport::retransmission as tcp,
    },
};
use alloc::{format, string::String, sync::Arc, vec::Vec};
const NOMS: [&str; 7] = [
    "Physique",
    "Liaison",
    "Réseau",
    "Transport",
    "Session",
    "Présentation",
    "Application",
];
const SOURCES: [&str; 7] = [
    "Interface active et pilote",
    "Trames Ethernet du pilote",
    "IPv4 et IPv6 • interfaces physiques",
    "Protocoles IP et pile TCP native",
    "Sessions natives et service BRDP",
    "TLS et décodage HTTP natifs",
    "Services réseau natifs",
];
const VERT: u32 = 0x5be7c0;
const BLEU: u32 = 0x82baff;
const BLANC: u32 = 0xeaf2ff;
const GRIS: u32 = 0x9caec6;
const FOND: u32 = 0x0d1523;
const CARTE: u32 = 0x152338;
const HIST: usize = 48;

type Ligne = (&'static str, String);
struct Vue {
    ms: u64,
    total: [u64; 2],
    courbes: [[u64; 2]; HIST],
    n: usize,
    titres: [String; 7],
    lignes: [Vec<Ligne>; 7],
    lien: bool,
}
static DERNIERE: SpinLock<Option<Arc<Vue>>> = SpinLock::new(None);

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
fn releve() -> Arc<Vue> {
    let ms = crate::kernel::timer::monotonic_ns() / 1_000_000;
    let ancien = DERNIERE.lock().clone();
    if let Some(v) = &ancien {
        if ms.saturating_sub(v.ms) < 950 {
            return Arc::clone(v);
        }
    }
    let r = tableau::RX.lit();
    let t = tableau::TX.lit();
    let total = [r.octets, t.octets];
    let mut courbes = [[0; 2]; HIST];
    let mut n = 0;
    if let Some(v) = ancien {
        let dt = ms.saturating_sub(v.ms);
        if dt <= 2200 {
            if let (Some(a), Some(b)) = (
                tableau::debit(v.total[0], total[0], dt),
                tableau::debit(v.total[1], total[1], dt),
            ) {
                courbes[..HIST - 1].copy_from_slice(&v.courbes[1..]);
                courbes[HIST - 1] = [a, b];
                n = (v.n + 1).min(HIST);
            }
        }
    }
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
    let vue = Arc::new(Vue {
        ms,
        total,
        courbes,
        n,
        titres,
        lignes,
        lien,
    });
    let ancien = DERNIERE.lock().replace(Arc::clone(&vue));
    drop(ancien);
    vue
}

#[derive(Default)]
pub struct Etat {
    pub couche: usize,
    pub decalage: usize,
}
fn large(w: usize) -> usize {
    if w < 600 {
        50
    } else {
        (w / 4).clamp(197, 260)
    }
}
fn haut(h: usize) -> usize {
    if h < 440 {
        50
    } else {
        110
    }
}
fn pas(h: usize) -> usize {
    (h.saturating_sub(haut(h) + 18) / 7).max(1)
}
impl Etat {
    pub fn choisit(&mut self, c: usize) {
        self.couche = c.min(6);
        self.decalage = 0;
    }
    pub fn defile(&mut self, d: i32, h: i32) {
        let v = releve();
        let h = h.max(0) as usize;
        let n = v.lignes[self.couche].len();
        let max = n.saturating_sub(h.saturating_sub(haut(h) + 103) / 24);
        self.decalage = self
            .decalage
            .min(max)
            .saturating_add_signed(d as isize)
            .min(max);
    }
    pub fn clic(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let h = h.max(0) as usize;
        if x >= 10 && x < large(w.max(0) as usize) as i32 && y >= haut(h) as i32 {
            let c = (y as usize - haut(h)) / pas(h);
            if c < 7 {
                self.choisit(c);
            }
        }
    }
}

fn texte(x: usize, y: usize, w: usize, s: &str, c: u32, px: usize, gras: bool) {
    let mut largeur = 0;
    let mut fin = s.len();
    for (i, ch) in s.char_indices() {
        largeur += font::char_width(ch, px as i32).max(0) as usize;
        if largeur + 3 > w {
            fin = i;
            break;
        }
    }
    fb::draw_text_prop(x, y, &s[..fin], c, px as f32, gras);
}

pub fn draw(x: usize, y: usize, w: usize, h: usize, etat: &Etat) {
    let rect = |a, b, l, k, c| fb::fill_rect_rgb(x + a, y + b, l, k, c);
    rect(0, 0, w, h, FOND);
    if w < 310 || h < 218 {
        if h >= 30 && w >= 30 {
            texte(
                x + 10,
                y + 6,
                w - 20,
                "Agrandir pour afficher les mesures",
                GRIS,
                13,
                false,
            );
        }
        return;
    }
    let v = releve();
    let gauche = large(w);
    let debut = haut(h);
    let step = pas(h);
    let col = gauche + 12;
    let l = w - col - 12;
    let txt = |a, b, l, s: &str, c, p, g| texte(x + a, y + b, l, s, c, p, g);
    let actif = if v.lien { VERT } else { 0xffb875 };
    txt(18, 12, w - 150, "Réseau   /   OSI", BLANC, 20, true);
    if w >= 620 {
        txt(
            229,
            16,
            w - 381,
            "Cumuls depuis le démarrage    •    Actualisation 1 s",
            GRIS,
            13,
            false,
        );
    }
    rect(w - 136, 22, 7, 7, actif);
    txt(
        w - 120,
        14,
        114,
        &format!(
            "{}  {} s",
            if v.lien { "Actif" } else { "Arrêt" },
            v.ms / 1000
        ),
        actif,
        15,
        true,
    );
    if debut == 110 {
        let largeur = (w - 36) / 2;
        for (i, c) in [VERT, BLEU].into_iter().enumerate() {
            let a = 12 + i * (largeur + 12);
            rect(a, 48, largeur, 52, CARTE);
            let valeur = if v.n == 0 {
                "Mesure…".into()
            } else {
                format!("{}/s", octets(v.courbes[HIST - 1][i]))
            };
            txt(
                a + 12,
                51,
                largeur - 20,
                ["RÉCEPTION", "ÉMISSION"][i],
                GRIS,
                11,
                true,
            );
            txt(a + 12, 68, largeur - 20, &valeur, c, 16, true);
            if largeur >= 240 {
                let pic = v.courbes.iter().map(|p| p[i]).max().unwrap_or(0).max(1);
                let largeur_barre = (largeur - 135) / HIST;
                for (j, p) in v.courbes.iter().enumerate().skip(HIST - v.n) {
                    let hauteur = (p[i].saturating_mul(32) / pic) as usize;
                    rect(
                        a + largeur - 10 - (HIST - j) * largeur_barre,
                        90 - hauteur,
                        largeur_barre - 1,
                        hauteur + 1,
                        if p[i] == 0 { GRIS } else { c },
                    );
                }
            }
        }
    }
    for i in 0..7 {
        let b = debut + i * step;
        let selection = i == etat.couche;
        rect(
            10,
            b,
            gauche - 10,
            step - 3,
            if selection { 0x1a3e48 } else { CARTE },
        );
        if selection {
            rect(10, b, 3, step - 3, VERT);
        }
        let top = b + if step >= 50 {
            (step - 42) / 2
        } else {
            (step - 19) / 2
        };
        txt(
            20,
            top,
            29,
            &format!("L{}", i + 1),
            if selection { VERT } else { BLEU },
            13,
            true,
        );
        if gauche > 50 {
            txt(55, top, gauche - 62, NOMS[i], BLANC, 14, true);
            if step >= 50 {
                txt(55, top + 21, gauche - 62, &v.titres[i], GRIS, 12, false);
            }
        }
    }
    let i = etat.couche;
    rect(col, debut, l, h - debut - 12, CARTE);
    txt(col + 14, debut + 9, l - 28, NOMS[i], BLANC, 19, true);
    txt(col + 14, debut + 36, l - 28, SOURCES[i], GRIS, 12, false);
    let lignes = &v.lignes[i];
    let place = h - debut - 103;
    let hauteur = (place / lignes.len()).clamp(24, 38);
    let visibles = (place / hauteur).min(lignes.len());
    let pos = etat.decalage.min(lignes.len() - visibles);
    let valeur = (l * 45 / 100).min(250);
    for (j, (nom, s)) in lignes.iter().skip(pos).take(visibles).enumerate() {
        let b = debut + 61 + j * hauteur;
        rect(col + 14, b, l - 28, 1, 0x26374d);
        let b = b + (hauteur - 17) / 2;
        txt(col + 14, b, l - valeur - 22, nom, 0xc0cfe4, 13, false);
        let taille = (font::text_width(s, 14).max(0) as usize + 4).min(valeur - 12);
        txt(col + l - 14 - taille, b, taille, s, VERT, 14, true);
    }
    if visibles < lignes.len() {
        let longueur = hauteur * visibles;
        rect(col + l - 6, debut + 61, 3, longueur, 0x26374d);
        rect(
            col + l - 6,
            debut + 61 + longueur * pos / lignes.len(),
            3,
            longueur * visibles / lignes.len(),
            BLEU,
        );
    }
    let aide = if visibles < lignes.len() {
        format!(
            "{}–{} / {}    •    Molette ou Page haut / bas    •    Touches 1 à 7",
            pos + 1,
            pos + visibles,
            lignes.len()
        )
    } else {
        "Cumuls depuis le démarrage    •    Touches 1 à 7 pour changer de couche".into()
    };
    txt(col + 14, h - 39, l - 28, &aide, GRIS, 12, false);
}
