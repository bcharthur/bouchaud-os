//! Les reponses BRDP : le meme etat que le shell, dans la meme ponctuation.
//!
//! # Une seule source de verite
//!
//! Chaque reponse LIT ce que la machine publie deja -- `rtl8168::releve()`,
//! `blackbox::statut()`, `lab::compteurs()`, `dhcp::compteurs()`. Rien n'est
//! recalcule ici, et surtout rien n'est mesure ici : un canal d'enquete qui
//! mesure lui-meme finit par mesurer autre chose que le shell, et l'on passe
//! la campagne suivante a reconcilier deux chiffres.
//!
//! Une seule commande a un effet : `blackbox checkpoint`. C'est voulu -- c'est
//! precisement l'effet qu'on veut pouvoir declencher a distance quand la
//! machine ne repond plus a rien d'autre.
//!
//! # Pourquoi tout est borne
//!
//! Une reponse s'ecrit dans un `Tampon` de taille fixe. Ce chemin s'emprunte
//! quand la machine va mal ; ce n'est pas le moment d'allouer.

use core::fmt::Write;

use super::brdp::{self, Commande};
use super::tampon::Tampon;

/// Taille d'une reponse. Le plus gros est `rtl8168 ring`, qui porte
/// soixante-quatre etats de descripteurs en un objet.
pub const REPONSE_MAX: usize = 4096;
pub type Reponse = Tampon<REPONSE_MAX>;

fn ip_json(t: &mut Reponse, cle: &str, ip: [u8; 4]) {
    let _ = write!(t, ",\"{cle}\":\"{}.{}.{}.{}\"", ip[0], ip[1], ip[2], ip[3]);
}

/// Ecrit la reponse a `commande`. Rend `false` si la connexion doit se fermer.
pub fn rend(t: &mut Reponse, commande: Commande) -> bool {
    t.vide();
    let _ = write!(t, "{{\"ok\":true,\"cmd\":{}", commande.code());
    let continuer = match commande {
        // `hello` est traite par le serveur, qui seul connait le nonce.
        Commande::Hello { .. } => true,
        Commande::Status => {
            status(t);
            true
        }
        Commande::AuditStatus => {
            audit(t);
            true
        }
        Commande::AuditRun => {
            let verdicts = crate::kernel::lab::auditd::tour();
            let _ = write!(t, ",\"verdicts\":{verdicts}");
            audit(t);
            true
        }
        Commande::AuditLast => {
            let (event, quand) = crate::kernel::lab::auditd::dernier_verdict();
            let _ = write!(
                t,
                ",\"event_id\":{event},\"event\":\"{}\",\"t_ns\":{quand}",
                crate::kernel::lab::catalogue::nom(event),
            );
            true
        }
        Commande::NetStatus => {
            net(t);
            true
        }
        Commande::Rtl8168Status => {
            rtl8168(t);
            true
        }
        Commande::Rtl8168Ring => {
            anneau(t);
            true
        }
        Commande::Rtl8168Desc { index } => {
            descripteur(t, index);
            true
        }
        Commande::DhcpStatus => {
            dhcp(t);
            true
        }
        Commande::BlackboxStatus => {
            blackbox(t);
            true
        }
        Commande::BlackboxCheckpoint => {
            // LE SEUL EFFET DE BORD DU PROTOCOLE, et il est assume : c'est
            // exactement ce qu'on veut pouvoir declencher quand la machine ne
            // repond plus a rien d'autre.
            crate::kernel::blackbox::checkpoint_force_echeance();
            let bilan = crate::kernel::blackbox::checkpoint("brdp");
            let _ = write!(
                t,
                ",\"support\":{},\"marque\":{},\"sync\":{},\"seq\":{},\"poses\":{},\
\"duree_us\":{}",
                bilan.support, bilan.marque, bilan.synchronise, bilan.seq,
                bilan.poses, bilan.duree_us,
            );
            true
        }
        Commande::EventsTail { .. } | Commande::EventsWatch => {
            // Les evenements sortent en lignes separees : le serveur s'en
            // charge, parce que lui seul sait ce qu'il a deja envoye.
            true
        }
        Commande::ServicesSnapshot => {
            services(t);
            true
        }
        // BOUCHAUD_HOTFIX12_SERVICES_REMOTE_DETAIL_V1
        Commande::ServicesPage { start } => {
            services_page(t, start);
            true
        }
        // BOUCHAUD_P15_BROWSER_HANG_FORENSICS
        Commande::ForensicsStatus => {
            forensics_status(t);
            true
        }
        Commande::ThreadsPage { start } => {
            threads_page(t, start);
            true
        }
        Commande::ProcessesSnapshot => {
            processus(t);
            true
        }
        Commande::MemorySnapshot => {
            memoire(t);
            true
        }

        // BOUCHAUD_P0_REMOTE_CONTROL_V1
        Commande::SystemReboot => {
            let _ = write!(t, ",\"accepted\":true,\"action\":\"reboot\",\"delay_ms\":250");
            true
        }
        Commande::SystemShutdown => {
            let _ = write!(t, ",\"accepted\":true,\"action\":\"shutdown\",\"delay_ms\":250");
            true
        }
        Commande::BrowserStart => {
            crate::gui::services::demande(crate::gui::services::DEMARRER);
            let _ = write!(t, ",\"accepted\":true,\"action\":\"browser-start\",\"root_pid\":{}", crate::gui::services::racine());
            true
        }
        Commande::BrowserStop => {
            crate::gui::services::demande(crate::gui::services::ARRETER);
            let _ = write!(t, ",\"accepted\":true,\"action\":\"browser-stop\",\"root_pid\":{}", crate::gui::services::racine());
            true
        }
        Commande::BrowserRestart => {
            crate::gui::services::demande(crate::gui::services::REDEMARRER);
            // BOUCHAUD_P0_REMOTE_CONTROL_V1_2_ACK
            let _ = write!(t, ",\"accepted\":true,\"action\":\"browser-restart\",\"mode\":\"two-phase\",\"root_pid\":{}", crate::gui::services::racine());
            true
        }
        Commande::ProcessKill { pid } => {
            crate::kernel::task::tue_processus(pid, 137);
            let _ = write!(t, ",\"accepted\":true,\"action\":\"process-kill\",\"pid\":{pid}");
            true
        }
        Commande::ProcessKillTree { pid } => {
            let cibles = crate::kernel::task::arbre_de(pid);
            let nombre = cibles.len();
            for cible in cibles.iter().rev() { crate::kernel::task::tue_processus(*cible, 137); }
            let _ = write!(t, ",\"accepted\":true,\"action\":\"process-kill-tree\",\"pid\":{pid},\"targets\":{nombre}");
            true
        }

        // BOUCHAUD_LAB_PHYSIQUE_V1
        Commande::UpdateStatus => {
            update_status(t);
            true
        }
        Commande::UsbStatus => {
            usb_status(t);
            true
        }
        Commande::BlackboxLit { start, combien } => {
            blackbox_lit(t, start, combien);
            true
        }
        Commande::BlackboxRelue => {
            blackbox_relue(t);
            true
        }
        // BOUCHAUD_RADIO_PILOTAGE_V1
        Commande::RadioStatus => {
            radio_status(t);
            true
        }
        Commande::RadioAction { n } => {
            let acceptee = crate::drivers::radio_pilotage::lance(n);
            let _ = write!(t, ",\"accepted\":{acceptee},\"terminees\":{}", crate::drivers::radio_pilotage::terminees());
            true
        }
        Commande::WifiProvision { .. } => {
            // Deja retenu par le serveur ; rien de la cle n'est renvoye.
            let _ = write!(t, ",\"accepted\":true");
            true
        }
        Commande::PciListe => {
            pci_liste(t);
            true
        }
        Commande::LabProuve { nonce } => {
            // Le texte prouve : nonce du client, identite stable, build.
            let mac = super::mac();
            let mut texte = alloc::string::String::new();
            let _ = write!(texte, "prouve|");
            for b in nonce.iter() { let _ = write!(texte, "{:02x}", b); }
            let _ = write!(texte, "|{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}|{}",
                mac[0], mac[1], mac[2], mac[3], mac[4], mac[5], crate::kernel::blackbox::BUILD_COMMIT);
            let preuve = super::brdp::signature(super::serveur::jeton(), texte.as_bytes());
            let _ = write!(t, ",\"id\":\"{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}\",\"build\":\"{}\",\"preuve\":\"",
                mac[0], mac[1], mac[2], mac[3], mac[4], mac[5], crate::kernel::blackbox::BUILD_COMMIT);
            for b in preuve.iter() { let _ = write!(t, "{:02x}", b); }
            let _ = write!(t, "\"");
            true
        }
        Commande::OtaSource { url, len } => {
            let url = &url[..len as usize];
            crate::kernel::update::ota::pose_source_lab(url);
            let _ = write!(t, ",\"accepted\":true,\"action\":\"ota-source\",\"source_lab\":\"{}\"",
                core::str::from_utf8(url).unwrap_or(""));
            true
        }
        Commande::NavigateurOuvre { url, len, remplace } => {
            let url = &url[..len as usize];
            let session = crate::gui::services::racine();
            // Une session ouverte est peut-etre celle de l'utilisateur : on ne
            // la remplace pas sans le dire explicitement (`remplace=1`).
            if session != 0 && !remplace {
                let _ = write!(t, ",\"accepted\":false,\"action\":\"browser-open\",\"refus\":\"session-en-cours\",\"root_pid\":{},\"indice\":\"remplace=1\"", session);
            } else {
                crate::kernel::dmesg::log_fmt(format_args!(
                    "BRDP browser-open : session {} remplacee={} url={}", session, remplace,
                    core::str::from_utf8(url).unwrap_or("?")));
                crate::gui::services::ouvre_url(url);
                let _ = write!(t, ",\"accepted\":true,\"action\":\"browser-open\",\"url\":\"{}\",\"root_pid\":{}",
                    core::str::from_utf8(url).unwrap_or(""), session);
            }
            true
        }
        Commande::OtaVerifier => {
            crate::kernel::update::ota::verifier_maintenant();
            let _ = write!(t, ",\"accepted\":true,\"action\":\"ota-verifier\"");
            true
        }

        // BOUCHAUD_HOTFIX10_INTERNET_PROOF_CHAIN_V1
        Commande::InternetProofStart => {
            let started = crate::net::preuve_internet::lance();
            internet_proof(t, Some(started));
            true
        }
        Commande::InternetProofStatus => {
            internet_proof(t, None);
            true
        }
        // BOUCHAUD_HOTFIX11_SERIAL_BRDP
        Commande::SerialStatus => {
            serial_status(t);
            true
        }
        Commande::SerialRead { start, combien } => {
            serial_read(t, start, combien);
            true
        }
        Commande::EcranCapture { echelle } => {
            let sequence = super::observation::demande(echelle as u32);
            let _ = write!(t, ",\"accepted\":true,\"sequence\":{}", sequence);
            true
        }
        Commande::EcranEtat => {
            let (seq, l, h, octets, prise, encodage) = super::observation::etat();
            let (x, y) = crate::drivers::mouse::pos();
            let _ = write!(t, ",\"sequence\":{},\"largeur\":{},\"hauteur\":{},\"octets\":{},\"prise_ms\":{},\"encodage_ms\":{},\"ecran_largeur\":{},\"ecran_hauteur\":{},\"curseur_x\":{},\"curseur_y\":{},\"boutons\":{},\"maintenant_ms\":{}",
                seq, l, h, octets, prise, encodage, crate::drivers::gfx::width(),
                crate::drivers::gfx::height(), x, y, crate::drivers::mouse::buttons(),
                crate::kernel::timer::monotonic_ms());
            // Ce qui recoit le clavier, et l'image qui tourne vraiment.
            chaine_json(t, "fenetre", crate::gui::fenetres_publiees::titre_actif().as_deref().unwrap_or(""), 96);
            chaine_json(t, "build", crate::kernel::blackbox::BUILD_COMMIT, 48);
            true
        }
        Commande::EcranLit { start, combien } => {
            let _ = write!(t, ",\"start\":{},\"data_hex\":\"", start);
            super::observation::lit(start as usize, combien as usize, |o| {
                let _ = write!(t, "{:02x}", o);
            });
            let _ = t.write_char('"');
            true
        }
        Commande::Souris { x, y, boutons, molette } => {
            let molette = (molette as i16 - 128).clamp(-127, 127) as i8;
            let ok = super::observation::souris(x as usize, y as usize, boutons, molette);
            let _ = write!(t, ",\"accepted\":{},\"synthetique\":true", ok);
            true
        }
        Commande::Geste { x, y, ms, boutons, molette, courbe } => {
            let r = super::observation::geste(super::gestes::Geste {
                x: x as i32, y: y as i32, ms: ms as u32, boutons,
                molette: (molette as i16 - 128).clamp(-127, 127) as i8, courbe: courbe as i32 - 128,
            });
            let _ = write!(t, ",\"accepted\":{},\"attente\":{},\"synthetique\":true", r.is_some(), r.unwrap_or(0));
            true
        }
        Commande::Ressenti { depuis } => {
            // [t_ms, indice, cause, gestes, trames, avances, trou_us, main_us, main_max_us]
            let (fin, releves) = crate::gui::ressenti::depuis(depuis as u64);
            let releves: alloc::vec::Vec<_> = releves.collect();
            let garde = &releves[..releves.len().min(16)];
            let suivant = fin - (releves.len() - garde.len()) as u64;
            let _ = write!(t, ",\"suivant\":{},\"attente\":{},\"releves\":[", suivant, super::observation::gestes_en_attente());
            for (i, r) in garde.iter().enumerate() {
                let _ = write!(t, "{}[{},{},\"{}\",{},{},{},{},{},{}]", if i == 0 { "" } else { "," }, r.t_ms, r.indice, r.cause.nom(),
                    r.gestes, r.trames, r.avances, r.trou_us, r.main_us, r.main_max_us);
            }
            let _ = write!(t, "]");
            true
        }
        Commande::Touche { code } => {
            let ok = super::observation::touche(code);
            let _ = write!(t, ",\"accepted\":{},\"synthetique\":true", ok);
            true
        }
        Commande::AudioEtat => {
            crate::drivers::hda::releve_json(t);
            crate::drivers::dcn_audio::releve_json(t);
            true
        }
        Commande::DcnLit { segment, offset, combien } => {
            let _ = write!(t, ",\"valeurs\":[");
            for i in 0..combien as u32 {
                let virgule = if i == 0 { "" } else { "," };
                match crate::drivers::dcn_audio::lab_lit(segment, offset + i) {
                    Some(v) => { let _ = write!(t, "{}{}", virgule, v); }
                    None => { let _ = write!(t, "{}null", virgule); }
                }
            }
            let _ = write!(t, "]");
            true
        }
        Commande::DcnRom { start, combien } => {
            let _ = write!(t, ",\"start\":{},\"data_hex\":\"", start);
            crate::drivers::dcn_atom::lit_rom(start as usize, combien as usize, |o| {
                let _ = write!(t, "{:02x}", o);
            });
            let _ = t.write_char('"');
            true
        }
        Commande::CpuSommeil { etage } => {
            use crate::arch::x86_64::cpu;
            if etage != 0 { cpu::permet_sommeil(etage); }
            let (permis, port, s) = cpu::releve_sommeil();
            let _ = write!(t, ",\"etage\":{},\"port\":{},\"c1\":{},\"c2\":{},\"c3\":{},\"c1_ms\":{},\"c2_ms\":{},\"c3_ms\":{}",
                permis, port.unwrap_or(0), s[0].0, s[1].0, s[2].0, s[0].1 / 1_000_000, s[1].1 / 1_000_000, s[2].1 / 1_000_000);
            true
        }
        Commande::GpuSdma { etape } => {
            if etape != 0 {
                crate::drivers::amd::sdma::essaie(etape);
            }
            crate::drivers::amd::sdma::releve_json(t);
            true
        }
        Commande::GpuGfx { etape } => {
            if etape != 0 {
                crate::drivers::amd::gfx::essaie(etape);
            }
            crate::drivers::amd::gfx::releve_json(t);
            true
        }
        Commande::DcnMode { action, delai_s } => {
            if action == 5 {
                crate::gui::mesures_sortie::reference::remet_a_zero();
                crate::drivers::dcn_mode::releve_manques();
            } else if action != 0 {
                let ok = if action >= 6 {
                    crate::drivers::dcn_echange::demande(action == 6)
                } else {
                    crate::drivers::dcn_mode::demande(action, delai_s as u32)
                };
                let _ = write!(t, ",\"accepted\":{}", ok);
            }
            crate::drivers::dcn_mode::releve_json(t);
            crate::drivers::dcn_echange::releve_json(t);
            crate::gui::mesures_sortie::reference::releve_json(t);
            true
        }
        Commande::DcnEcrit { segment, offset, valeur } => {
            let ok = crate::drivers::dcn_audio::lab_ecrit(segment, offset, valeur);
            let _ = write!(t, ",\"accepted\":{}", ok);
            true
        }
        Commande::HdaVerbe { nid, verbe } => {
            match crate::drivers::hda::lab_verbe(nid, verbe) {
                Some(v) => { let _ = write!(t, ",\"reponse\":{}", v); }
                None => { let _ = write!(t, ",\"reponse\":null"); }
            }
            true
        }
        Commande::Quit => false,
    };
    let _ = t.write_char('}');
    t.termine();
    continuer
}

/// La reponse d'erreur. Courte par construction : elle doit passer meme quand
/// une reponse complete ne passerait pas.
pub fn erreur(t: &mut Reponse, e: brdp::Erreur) {
    t.vide();
    let _ = write!(
        t,
        "{{\"ok\":false,\"error\":\"{}\",\"code\":{}}}",
        brdp::nom_erreur(e),
        e as u16,
    );
    t.termine();
}


// BOUCHAUD_HOTFIX10_INTERNET_PROOF_CHAIN_V1
fn internet_proof(t: &mut Reponse, started: Option<bool>) {
    let r = crate::net::preuve_internet::releve();

    if let Some(v) = started {
        let _ = write!(t, ",\"started\":{}", v);
    }

    let _ = write!(
        t,
        ",\"generation\":{},\"running\":{},\"done\":{},\"chain_ok\":{},\
\"stage\":\"{}\",\"first_failure\":\"{}\",\"start_ms\":{},\"end_ms\":{},\
\"link\":{},\"lease\":{},\
\"arp_ok\":{},\"arp_ms\":{},\"arp_routed\":{},\"arp_seen\":{},\
\"arp_resolved\":{},\"arp_failed\":{},\"arp_not_sent\":{},\
\"dns_ok\":{},\"dns_ms\":{},\
\"dns53_rx_ethernet\":{},\"dns53_rx_ipv4\":{},\"dns53_rx_udp\":{},\
\"dns53_queued_ip\":{},\"dns53_dequeued_ip\":{},\"dns53_socket_match\":{},\
\"dns53_socket_busy\":{},\"dns53_socket_delivered\":{},\"dns53_poll_ready\":{},\
\"dns53_recv_success\":{},\"dns53_recv_eagain\":{},\
\"tcp80_ok\":{},\"tcp80_ms\":{},\"tcp80_bytes\":{},\"tcp80_http_status\":{},\
\"tcp443_ok\":{},\"tcp443_ms\":{},\"tcp_handshakes\":{},\"tcp_syn_retx\":{},\
\"tls_ok\":{},\"tls_ms\":{},\"tls_error\":\"{}\",\"tls_trusted\":{},\
\"tls_hostname_ok\":{},\"tls_expired\":{},\"tls_cipher\":\"{}\",\
\"tls_kx\":\"{}\",\"tls_alpn\":\"{}\",\
\"http_sent\":{},\"http_ok\":{},\"http_ms\":{},\"http_raw_bytes\":{},\
\"http_body_bytes\":{},\"http_status\":{},\"http_html\":{},\"http_complete\":{},\
\"rx_start\":{},\"rx_end\":{},\"tx_start\":{},\"tx_end\":{},\
\"resets_start\":{},\"resets_end\":{}",
        r.generation,
        r.en_cours,
        r.terminee,
        r.chaine_ok,
        crate::net::preuve_internet::etape_nom(r.etape),
        crate::net::preuve_internet::echec_nom(r.premier_echec),
        r.debut_ms,
        r.fin_ms,
        r.lien,
        r.bail,
        r.arp_ok,
        r.arp_ms,
        r.arp_routees_delta,
        r.arp_vues_delta,
        r.arp_resolues_delta,
        r.arp_echecs_delta,
        r.arp_non_emises_delta,
        r.dns_ok,
        r.dns_ms,
        r.dns_delta[0], r.dns_delta[1], r.dns_delta[2], r.dns_delta[3],
        r.dns_delta[4], r.dns_delta[5], r.dns_delta[6], r.dns_delta[7],
        r.dns_delta[8], r.dns_delta[9], r.dns_delta[10],
        r.tcp80_ok,
        r.tcp80_ms,
        r.tcp80_octets,
        r.tcp80_status,
        r.tcp443_ok,
        r.tcp443_ms,
        r.tcp_poignees_delta,
        r.tcp_syn_retx_delta,
        r.tls_ok,
        r.tls_ms,
        crate::net::preuve_internet::tls_erreur_nom(r.tls_erreur),
        r.tls_trusted,
        r.tls_hostname_ok,
        r.tls_expired,
        crate::net::preuve_internet::cipher_nom(r.tls_cipher),
        crate::net::preuve_internet::kx_nom(r.tls_kx),
        crate::net::preuve_internet::alpn_nom(r.tls_alpn),
        r.http_sent,
        r.http_ok,
        r.http_ms,
        r.http_raw,
        r.http_body,
        r.http_status,
        r.http_html,
        r.http_complete,
        r.rx_start,
        r.rx_end,
        r.tx_start,
        r.tx_end,
        r.reset_start,
        r.reset_end,
    );

    ip_json(t, "ip", r.ip);
    ip_json(t, "gateway", r.passerelle);
    ip_json(t, "dns_server", r.dns);
    ip_json(t, "resolved_ip", r.dns_ip);
}

fn status(t: &mut Reponse) {
    let (emises, plus_ancienne, prochaine, capacite) = crate::kernel::lab::compteurs();
    let (tours, verdicts, captures, cadence) = crate::kernel::lab::auditd::compteurs();
    let r = crate::drivers::rtl8168::releve();
    let bb = crate::kernel::blackbox::statut();
    let _ = write!(
        t,
        ",\"brdp\":{},\"t_ns\":{},\"lab\":{{\"emises\":{emises},\
\"plus_ancienne\":{plus_ancienne},\"prochaine\":{prochaine},\"capacite\":{capacite},\
\"avant_horloge\":{}}},\"audit\":{{\"tours\":{tours},\"verdicts\":{verdicts},\
\"captures\":{captures},\"cadence_hz\":{cadence},\"sain\":{}}},\
\"rx_packets\":{},\"rx_rendus_tour2\":{},\"checkpoint_count\":{},\
\"records_ram\":{},\"records_persisted\":{}",
        brdp::VERSION,
        crate::kernel::timer::monotonic_ns(),
        crate::kernel::lab::avant_horloge(),
        crate::kernel::lab::auditd::sain(),
        r.rx_paquets,
        r.rx_rendus_tour2,
        bb.checkpoint_count,
        bb.records_ram,
        bb.records_persisted,
    );
    ip_json(t, "ip_lab", super::ip());
    ip_json(t, "ip_bail", crate::net::our_ip());
    // P18_SERVICE_GUARDIAN_V1: version du noyau qui repond, pas du dossier PC.
    let (sorties, anomalies, morts, relances, echecs, refuses) =
        crate::kernel::services::gardien::compteurs();
    let _ = write!(t, ",\"service_guardian_version\":1,\"process_exits\":{sorties},\"process_abnormal_exits\":{anomalies},\"service_deaths\":{morts},\"service_restarts\":{relances},\"service_restart_failures\":{echecs},\"service_restart_denials\":{refuses}");
    // P18_CHILD_RECOVERY_V1: preuve de la version REELLEMENT demarree.
    let _ = t.write_str(",\"child_recovery_version\":1");
}

/// BOUCHAUD_LAB_PHYSIQUE_V1 : la verite du demarrage, pour le laboratoire.
/// Le commit vient du binaire qui repond (tampon de construction), le slot et
/// la raison du passage du chargeur, la sante du commit -- jamais d'une
/// deduction. Aucune E/S disque : BRDP ne doit pas attendre META.
fn update_status(t: &mut Reponse) {
    use crate::kernel::update as u;
    let _ = t.write_str(",\"build_commit\":");
    json_chaine(t, crate::kernel::blackbox::BUILD_COMMIT);
    match u::passage() {
        Some(p) => {
            let _ = write!(t, ",\"slot\":\"{}\",\"boot_reason\":\"{}\",\"attempts_left\":{},\"boot_id\":{},\"recovery\":{}",
                u::nom_slot(p.slot), p.raison.texte(), p.essais_restants, p.boot_id, p.raison.est_recovery());
        }
        None => { let _ = t.write_str(",\"slot\":null,\"boot_reason\":\"sans_chargeur_ab\""); }
    }
    let cles = u::cles_de_confiance();
    let _ = write!(t, ",\"health_confirmed\":{},\"trusted_keys\":{},\"lab_key\":{},\"install_refusals\":{}",
        u::sante_confirmee(), cles.len(), cles.iter().any(|c| c.nom == "lab"), u::refus_installation());
    // BOUCHAUD_HORLOGE_MURALE_OBSERVABLE_V1 : l'heure murale de la cible (secondes
    // Unix, celle des programmes et de l'historique OTA), que le laboratoire
    // compare a la sienne.
    let _ = write!(t, ",\"mural_s\":{}", crate::kernel::abi::unix_time());
    // BOUCHAUD_ATELIER_VERSION_V1 : ce que l'indicateur AFFICHE, et la ligne
    // d'historique dont il le tire (date d'installation observee en 2023 sur
    // le Trigkey le 8 decembre 2026 : la qualification le compare au PC).
    let r = crate::gui::widgets::releve_version();
    let _ = write!(t, ",\"atelier_sequence\":{},\"atelier_installee\":", r.sequence);
    json_option(t, r.installee.as_deref());
    let _ = t.write_str(",\"atelier_compilee\":");
    json_option(t, r.compilee.as_deref());
    let historique = u::ota::historique_texte();
    let ligne = historique.lines().rev()
        .find(|l| l.contains("mise_en_service") || l.contains("candidat_pret"))
        .map(|l| l.get(..160).unwrap_or(l));
    let _ = t.write_str(",\"atelier_source\":");
    json_option(t, ligne);
}

fn json_option(t: &mut Reponse, v: Option<&str>) {
    match v {
        Some(v) => json_chaine(t, v),
        None => { let _ = t.write_str("null"); }
    }
}

/// BOUCHAUD_USB_BOT_BUDGET_ECRITURE_V1 : le transport de masse, sans E/S.
/// Ecrit une chaine JSON echappee, tronquee pour tenir dans la reponse.
fn chaine_json(t: &mut Reponse, nom: &str, valeur: &str, max: usize) {
    let _ = write!(t, ",\"{nom}\":\"");
    let mut ecrits = 0;
    for c in valeur.chars() {
        let _ = match c {
            '"' => { ecrits += 2; t.write_str("\\\"") }
            '\\' => { ecrits += 2; t.write_str("\\\\") }
            '\n' => { ecrits += 2; t.write_str("\\n") }
            c if (c as u32) < 0x20 => { ecrits += 1; t.write_char(' ') }
            c => { ecrits += c.len_utf8(); t.write_char(c) }
        };
        if ecrits >= max {
            break;
        }
    }
    let _ = t.write_char('"');
}

fn radio_status(t: &mut Reponse) {
    use crate::drivers::{bluetooth, iwx::pilote as wifi, radio_pilotage as radio};
    let _ = write!(
        t,
        ",\"demarrage_auto\":{},\"wifi_connecte\":{},\"provisionne\":{},\"en_cours\":{},\"terminees\":{}",
        wifi::DEMARRAGE_AUTO.load(core::sync::atomic::Ordering::Relaxed), wifi::wifi_connecte(),
        radio::provisionne_deja(), radio::en_cours(), radio::terminees(),
    );
    let (emises, recues) = crate::drivers::e1000::compteurs_wifi();
    let _ = write!(
        t,
        ",\"internet_par_wifi\":{},\"wifi_trames_emises\":{emises},\"wifi_trames_recues\":{recues}",
        crate::drivers::e1000::wifi_porte_le_trafic(),
    );
    chaine_json(t, "build", option_env!("BOUCHAUD_BUILD_COMMIT").unwrap_or("inconnu"), 48);
    chaine_json(t, "wifi", wifi::etat_court(), 64);
    chaine_json(t, "bluetooth", bluetooth::pilote::etat_court(), 64);
    if let Some((action, reussie, texte)) = radio::dernier() {
        let _ = write!(t, ",\"action\":{action},\"reussie\":{reussie}");
        chaine_json(t, "rapport", &texte, 3000);
    }
}

fn usb_status(t: &mut Reponse) {
    use crate::drivers::reprise_bot::Incident;
    let r = crate::drivers::xhci_active::releve_bot();
    let (trouves, prets, transferts, octets, stalls, recuperations, reprises_bot, echecs, desaccords, occupes) =
        crate::drivers::xhci_active::stockage_stats();
    let _ = write!(
        t,
        ",\"bot_etat\":\"{}\",\"echeances\":{},\"reprises\":{},\"reprises_reussies\":{},\"reprises_echouees\":{},\"refus\":{},\"dernier_incident\":\"{}\",\"dernier_incident_ns\":{},\"dernier_dci\":{},\"premier_incident\":\"{}\",\"premier_incident_ns\":{},\"premier_opcode\":{},\"stockages_trouves\":{},\"stockages_prets\":{},\"transferts\":{},\"octets\":{},\"stalls\":{},\"recuperations\":{},\"reinitialisations\":{},\"echecs\":{},\"desaccords\":{},\"occupes\":{}",
        r.etat.nom(), r.echeances, r.reprises, r.reprises_reussies, r.reprises_echouees, r.refus,
        Incident::nom_du_code(r.dernier_incident), r.dernier_incident_ns, r.dernier_dci,
        Incident::nom_du_code(r.premier_incident), r.premier_incident_ns, r.premier_opcode,
        trouves, prets, transferts, octets, stalls, recuperations, reprises_bot, echecs, desaccords, occupes,
    );
    // BOUCHAUD_HID_ECARTS_V1 + BOUCHAUD_USB_VERROU_PAR_CONTROLEUR_V1 : la
    // distribution des ecarts HID (seaux bruts : le client en tire une
    // fenetre) et le verrou de CHAQUE controleur.
    let (seaux, ecart_max_us) = crate::drivers::xhci_active::ecarts_hid();
    let _ = write!(t, ",\"hid_ecart_max_us\":{ecart_max_us},\"hid_ecarts\":[");
    for (i, n) in seaux.iter().enumerate() {
        let _ = write!(t, "{}{}", if i == 0 { "" } else { "," }, n);
    }
    let _ = write!(t, "],\"controleurs\":[");
    let mut ic = 0;
    while let Some(e) = crate::drivers::xhci_active::etat_du_verrou_de(ic) {
        let _ = write!(
            t,
            "{}{{\"detenteur\":\"{}\",\"tenue_max_us\":{},\"tenue_max_par\":\"{}\",\"prises\":{},\"contentions\":{},\"expirations\":{}}}",
            if ic == 0 { "" } else { "," }, e.proprietaire.nom(), e.tenue_max_ns / 1_000,
            e.tenue_max_proprietaire.nom(), e.prises, e.contentions, e.expirations,
        );
        ic += 1;
    }
    let _ = write!(t, "]");
    let (duree_max, opcode_lent, lentes) = crate::drivers::xhci_active::bot_latences();
    let _ = write!(
        t,
        ",\"duree_max_ns\":{duree_max},\"opcode_plus_lent\":{opcode_lent},\"commandes_lentes\":{lentes},\"reprises_utiles\":{}",
        crate::drivers::xhci_active::bot_reprises_utiles(),
    );
    for (nom, valeur) in crate::drivers::xhci_active::releve_entrees() {
        let _ = write!(t, ",\"{nom}\":{valeur}");
    }
}

/// BOUCHAUD_BLACKBOX_RELECTURE_V1 -- ce que la partition BLACKBOX garde, par
/// demarrage : une preuve de RECUPERATION (en-tete, longueur et CRC32 de
/// chaque enregistrement verifies), pas un compte d'ecritures.
/// BOUCHAUD_BRDP_PCI_V1 : `"bb:ss.f vvvv:dddd cc.ss.pp"` par fonction, borne
/// pour tenir dans REPONSE_MAX (29 fonctions sur le Trigkey : ~1 Kio).
fn pci_liste(t: &mut Reponse) {
    const MAX: usize = 96;
    let mut n = 0usize;
    let _ = write!(t, ",\"fonctions\":[");
    crate::arch::x86_64::pci::parcours(&mut |d| {
        if n < MAX {
            let _ = write!(
                t,
                "{}\"{:02x}:{:02x}.{} {:04x}:{:04x} {:02x}.{:02x}.{:02x}\"",
                if n == 0 { "" } else { "," },
                d.bus, d.slot, d.func, d.vendor, d.device, d.class, d.subclass, d.prog_if
            );
        }
        n += 1;
        true
    });
    let _ = write!(t, "],\"total\":{},\"tronque\":{}", n, n > MAX);
}

/// Le contenu d'un enregistrement, pour lire le demarrage PRECEDENT a distance
/// quand la machine a perdu le reseau. Lecture seule, une tranche par demande.
fn blackbox_lit(t: &mut Reponse, start: u64, combien: u16) {
    let octets = crate::drivers::xhci_active::BLACKBOX_RECORD_BYTES;
    let dans = (start % octets as u64) as usize;
    let mut tampon = alloc::vec![0u8; octets];
    if let Err(e) = crate::drivers::xhci_active::blackbox_lis_place(start / octets as u64, &mut tampon) {
        let _ = write!(t, ",\"erreur\":\"{}\"", e);
        return;
    }
    let fin = (dans + combien as usize).min(octets);
    let _ = write!(t, ",\"start\":{},\"next\":{},\"data_hex\":\"", start, start + (fin - dans) as u64);
    for o in &tampon[dans..fin] {
        let _ = write!(t, "{:02x}", o);
    }
    let _ = t.write_char('"');
}

fn blackbox_relue(t: &mut Reponse) {
    #[derive(Clone, Copy, Default)]
    struct Boot { id: u64, n: u32, seq_min: u64, seq_max: u64, ts_max: u64, fatals: u32, marqueurs: u32 }
    let mut boots = [Boot::default(); 8];
    let (mut valides, mut vides, mut invalides, mut debordes) = (0u64, 0u64, 0u64, 0u64);
    let courant = crate::kernel::blackbox::boot_id_public();
    let mut fatal = [0u8; 96];
    let (mut fatal_len, mut fatal_boot, mut fatal_seq) = (0usize, 0u64, 0u64);
    let r = crate::drivers::xhci_active::blackbox_relis_volume(|_place, raw| {
        if raw.len() < 64 || &raw[..8] != b"BOUBBX01" {
            vides += 1;
            return;
        }
        let u16_ = |o: usize| u16::from_le_bytes([raw[o], raw[o + 1]]);
        let u32_ = |o: usize| u32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]);
        let u64_ = |o: usize| u64::from_le_bytes(raw[o..o + 8].try_into().unwrap_or([0; 8]));
        let (version, genre, entete) = (u16_(8), u16_(10), u32_(12));
        let (boot, seq, ts) = (u64_(16), u64_(24), u64_(32));
        let (len, crc) = (u32_(40) as usize, u32_(44));
        if version != 1 || entete != 64 || len > raw.len() - 64 || crate::fs::gpt::crc32(&raw[64..64 + len]) != crc {
            invalides += 1;
            return;
        }
        valides += 1;
        let Some(b) = boots.iter_mut().find(|b| b.id == boot || b.n == 0) else {
            debordes += 1;
            return;
        };
        if b.n == 0 {
            *b = Boot { id: boot, seq_min: seq, ..Boot::default() };
        }
        b.n += 1;
        b.seq_min = b.seq_min.min(seq);
        b.seq_max = b.seq_max.max(seq);
        b.ts_max = b.ts_max.max(ts);
        match genre {
            9 => {
                b.fatals += 1;
                if boot != courant && seq >= fatal_seq {
                    fatal_seq = seq;
                    fatal_boot = boot;
                    fatal_len = 0;
                    for &c in raw[64..64 + len].iter().take(fatal.len()) {
                        fatal[fatal_len] = if (0x20..0x7f).contains(&c) && c != b'"' && c != b'\\' { c } else { b'.' };
                        fatal_len += 1;
                    }
                }
            }
            3 => b.marqueurs += 1,
            _ => {}
        }
    });
    let (lus, illisibles) = match r {
        Ok(x) => x,
        Err(e) => {
            let _ = write!(t, ",\"erreur\":\"{}\"", e);
            return;
        }
    };
    let _ = write!(
        t,
        ",\"boot_courant\":{courant},\"emplacements\":{lus},\"lots_illisibles\":{illisibles},\"valides\":{valides},\"vides\":{vides},\"invalides\":{invalides},\"boots_debordes\":{debordes},\"boots\":["
    );
    let mut premier = true;
    for b in boots.iter().filter(|b| b.n != 0) {
        let _ = write!(
            t,
            "{}{{\"boot_id\":{},\"courant\":{},\"enregistrements\":{},\"seq_min\":{},\"seq_max\":{},\"ts_max_ns\":{},\"fatals\":{},\"marqueurs\":{}}}",
            if premier { "" } else { "," },
            b.id, b.id == courant, b.n, b.seq_min, b.seq_max, b.ts_max, b.fatals, b.marqueurs,
        );
        premier = false;
    }
    let _ = write!(
        t,
        "],\"dernier_fatal_anterieur\":{{\"boot_id\":{},\"seq\":{},\"extrait\":\"{}\"}}",
        fatal_boot, fatal_seq, core::str::from_utf8(&fatal[..fatal_len]).unwrap_or(""),
    );
}

fn audit(t: &mut Reponse) {
    let (tours, verdicts, captures, cadence) = crate::kernel::lab::auditd::compteurs();
    let (event, quand) = crate::kernel::lab::auditd::dernier_verdict();
    let _ = write!(
        t,
        ",\"lance\":{},\"tours\":{tours},\"verdicts\":{verdicts},\"captures\":{captures},\
\"cadence_hz\":{cadence},\"dernier_event_id\":{event},\"dernier\":\"{}\",\
\"dernier_t_ns\":{quand}",
        crate::kernel::lab::auditd::lance(),
        crate::kernel::lab::catalogue::nom(event),
    );
}

fn net(t: &mut Reponse) {
    let (triees, diag, normale, deux) = super::compteurs();
    let _ = write!(
        t,
        ",\"pilote\":\"{}\",\"lien\":{},\"lab_actif\":{},\"port_brdp\":{},\
\"port_telemetrie\":{},\"triees\":{triees},\"pour_diagnostic\":{diag},\
\"pour_normale\":{normale},\"pour_les_deux\":{deux},\"jetees\":{}",
        crate::drivers::e1000::nom_pilote(),
        crate::drivers::e1000::link_up(),
        super::actif(),
        super::PORT_BRDP,
        super::PORT_TELEMETRIE,
        super::jetees(),
    );
    // L'ETAT DU BRANCHEMENT, DANS LE VOCABULAIRE DU CLIENT PC.
    //
    // Dire « armed » ne dit rien du jeton : c'est le fait qu'un fil ecoute,
    // pas son secret. Un client qui n'obtient pas de reponse a besoin de
    // distinguer « le serveur est desactive faute de jeton » de « le serveur
    // est mort » -- et cette reponse-ci, il ne l'obtient que s'il a deja pu
    // s'authentifier, donc la lui donner n'apprend rien a personne d'autre.
    let etat = super::services();
    let (datagrammes, evenements, _, abandons) = super::telemetrie::compteurs();
    let _ = write!(
        t,
        ",\"brdp\":\"{}\",\"telemetry\":\"{}\",\"telemetrie_datagrammes\":{datagrammes},\
\"telemetrie_evenements\":{evenements},\"telemetrie_abandons\":{abandons},\
\"telemetrie_perdus\":{},\"telemetrie_retenus\":{}",
        etat.brdp.nom(),
        etat.telemetrie.nom(),
        super::telemetrie::perdus(),
        super::telemetrie::retenus(),
    );
    ip_json(t, "ip_lab", super::ip());
}

// BOUCHAUD_HOTFIX9_RX_PROOF_GATE_V1
fn rtl8168(t: &mut Reponse) {
    let r = crate::drivers::rtl8168::releve();
    let _ = write!(
        t,
        ",\"xid\":{},\"generation\":\"{}\",\"chip_cmd\":{},\"intr_status\":{},\
\"rx_missed\":{},\"rx_packets\":{},\"rx_octets\":{},\"rx_cur\":{},\
\"desc_nic\":{},\"desc_cpu\":{},\"rx_tours_cpu\":{},\"rx_rendus_tour1\":{},\
\"rx_rendus_tour2\":{},\"rx_rearmes_tour1\":{},\"rx_reutilises_tour2\":{},\
\"isr_rx_ok\":{},\"isr_rx_err\":{},\"isr_rx_overflow\":{},\"isr_rx_fifo_over\":{},\
\"isr_system_error\":{},\"rx_ok_sans_progres\":{},\"own_rendus\":{},\
\"reparations_demandees\":{},\"reparations_executees\":{},\"repair_degre\":{},\
\"repair_raison\":{},\"repair_derniere_ns\":{},\"reprises_differees\":{},\
\"reprises_sans_effet\":{},\"repair_sans_preuve\":{},\"repair_preuves_consommees\":{},\
\"repair_differee_pending\":{},\"repair_verdict_pending\":{},\
\"reinitialisations\":{},\"reinitialisations_ok\":{},\
\"invariant\":\"{}\",\"tx_packets\":{},\"tx_termines\":{}",
        r.xid, r.generation, r.chip_cmd, r.intr_status, r.rx_missed,
        r.rx_paquets, r.rx_octets, r.rx_cur,
        r.rx_desc_materiel, r.rx_desc_processeur,
        r.rx_tours_cpu, r.rx_rendus_tour1, r.rx_rendus_tour2,
        r.rx_rearmes_tour1, r.rx_reutilises_tour2,
        r.isr_rx_ok, r.isr_rx_err, r.isr_rx_overflow, r.isr_rx_fifo_over,
        r.isr_system_error, r.rx_ok_sans_progres, r.rx_own_rendus,
        r.reparations_demandees, r.reparations_executees, r.reparation_degre,
        r.reparation_raison, r.reparation_derniere_ns, r.reprises_differees,
        r.reprises_sans_effet, r.reparations_refusees_sans_preuve,
        r.preuves_rx_sans_progres_consommees,
        r.reparation_differee_en_attente, r.verdict_en_attente,
        r.reinitialisations, r.reinitialisations_ok,
        r.invariant.unwrap_or("intact"), r.tx_paquets, r.tx_termines,
    );
    // LE CRITERE PHYSIQUE, EXPLICITE DANS LA REPONSE.
    //
    // `rx_packets > 64` ET `rx_rendus_tour2 > 0`. Le client n'a pas a le
    // reconstituer : il est ici, sous le nom que la campagne lui donne.
    let _ = write!(
        t,
        ",\"critere_tour2\":{},\"critere_rx_au_dela_de_64\":{}",
        r.rx_rendus_tour2 > 0,
        r.rx_paquets > 64,
    );
}

fn anneau(t: &mut Reponse) {
    let r = crate::drivers::rtl8168::releve();
    let carte = crate::drivers::rtl8168::carte_own_publique();
    let _ = write!(
        t,
        ",\"descripteurs\":64,\"rx_cur\":{},\"desc_nic\":{},\"desc_cpu\":{},\
\"own_map\":{carte},\"invariant\":\"{}\",\"anneau_dma\":{},\"desc_addr_relu\":{}",
        r.rx_cur, r.rx_desc_materiel, r.rx_desc_processeur,
        r.invariant.unwrap_or("intact"),
        crate::drivers::rtl8168::anneau_dma(),
        crate::drivers::rtl8168::desc_addr_relu(),
    );
    let _ = write!(t, ",\"opts1\":[");
    for i in 0..64usize {
        if i > 0 {
            let _ = t.write_char(',');
        }
        let _ = write!(t, "{}", crate::drivers::rtl8168::desc_opts1(i));
    }
    let _ = write!(t, "]");
}

fn descripteur(t: &mut Reponse, index: u16) {
    let i = index as usize;
    let _ = write!(
        t,
        ",\"index\":{index},\"opts1\":{},\"opts2\":{},\"addr\":{},\"own\":{},\"eor\":{}",
        crate::drivers::rtl8168::desc_opts1(i),
        crate::drivers::rtl8168::desc_opts2(i),
        crate::drivers::rtl8168::desc_addr(i),
        crate::drivers::rtl8168::desc_opts1(i) & (1 << 31) != 0,
        crate::drivers::rtl8168::desc_opts1(i) & (1 << 30) != 0,
    );
}

fn dhcp(t: &mut Reponse) {
    let c = crate::net::application::dhcp::compteurs();
    let _ = write!(
        t,
        ",\"etape\":\"{}\",\"discover\":{},\"offres\":{},\"requests\":{},\"acks\":{},\
\"xid\":{},\"tentatives\":{},\"bail\":{}",
        c.derniere_etape.nom(),
        c.discover_envoyes, c.offres_vues, c.requests_envoyes, c.acks_vus,
        c.dernier_xid, c.tentatives,
        crate::net::bail_obtenu(),
    );
    ip_json(t, "ip", crate::net::our_ip());
    ip_json(t, "passerelle", crate::net::gateway());
    // P18_DHCP_FALLBACK_DIAGNOSTIC
    // IPV4_READY ne signifie plus exclusivement "ACK DHCP" : le profil LAB
    // n'est pret qu'apres une vraie preuve ARP de la passerelle ICS.
    let fallback = crate::net::lab_ics_fallback_active();
    let source = if crate::net::bail_obtenu() {
        "dhcp"
    } else if fallback {
        "lab-ics-fallback"
    } else {
        "none"
    };
    let _ = write!(
        t,
        ",\"source\":\"{}\",\"lab_fallback\":{},\
\"critere_offer\":{},\"critere_request\":{},\"critere_ack\":{},\
\"critere_ipv4_ready\":{}",
        source,
        fallback,
        c.offres_vues > 0,
        c.requests_envoyes > 0,
        c.acks_vus > 0,
        crate::net::ipv4_ready(),
    );
}

fn blackbox(t: &mut Reponse) {
    let s = crate::kernel::blackbox::statut();
    let _ = write!(
        t,
        ",\"storage_ready\":{},\"last_write_ok_ns\":{},\"last_write_error_ns\":{},\
\"write_errors\":{},\"last_flush_begin_ns\":{},\"last_flush_ok_ns\":{},\
\"last_flush_error_ns\":{},\"checkpoint_due_ns\":{},\"last_checkpoint_begin_ns\":{},\
\"last_checkpoint_ok_ns\":{},\"checkpoint_count\":{},\"records_ram\":{},\
\"records_persisted\":{},\"fin_written\":{},\"sync_ok\":{}",
        s.storage_ready, s.last_write_ok_ns, s.last_write_error_ns, s.write_errors,
        s.last_flush_begin_ns, s.last_flush_ok_ns, s.last_flush_error_ns,
        s.checkpoint_due_ns, s.last_checkpoint_begin_ns, s.last_checkpoint_ok_ns,
        s.checkpoint_count, s.records_ram, s.records_persisted,
        s.fin_written, s.sync_ok,
    );
    // L'ECART QUE `AUDIT_BLACKBOX_PERSISTENCE_STALL` cherche, calcule une fois
    // et rendu tel quel : le client n'a pas a soustraire deux compteurs dont
    // il ignore la semantique.
    let _ = write!(
        t,
        ",\"retard_records\":{}",
        s.records_ram.saturating_sub(s.records_persisted),
    );
    // BOUCHAUD_HOTFIX11_EVIDENCE_SURVIVAL
    let cause_sync = match s.last_checkpoint_cause_sync as u8 {
        crate::drivers::xhci_active::SYNC_OK => "ok",
        crate::drivers::xhci_active::SYNC_SANS_SUPPORT => "sans-support",
        crate::drivers::xhci_active::SYNC_VERROU_REFUSE => "verrou-refuse",
        _ => "pilote-ko",
    };
    let _ = write!(
        t,
        ",\"checkpoint_attempts\":{},\"checkpoint_successes\":{},\"checkpoint_failures\":{},\
\"last_checkpoint_seq\":{},\"last_checkpoint_duration_us\":{},\
\"last_checkpoint_confirmed\":{},\"last_checkpoint_support\":{},\
\"last_checkpoint_marker\":{},\"last_checkpoint_sync\":{},\
\"last_checkpoint_cause_sync\":{},\"last_checkpoint_cause\":\"{}\",\
\"serial_produced_bytes\":{},\"serial_persisted_bytes\":{},\"serial_backlog_bytes\":{},\
\"flight_produced\":{},\"flight_persisted\":{},\"flight_backlog\":{}",
        s.checkpoint_attempts,
        s.checkpoint_successes,
        s.checkpoint_failures,
        s.last_checkpoint_seq,
        s.last_checkpoint_duration_us,
        s.last_checkpoint_confirmed,
        s.last_checkpoint_support,
        s.last_checkpoint_marker,
        s.last_checkpoint_sync,
        s.last_checkpoint_cause_sync,
        cause_sync,
        s.serial_produced_bytes,
        s.serial_persisted_bytes,
        s.serial_produced_bytes.saturating_sub(s.serial_persisted_bytes),
        s.flight_produced,
        s.flight_persisted,
        s.flight_produced.saturating_sub(s.flight_persisted),
    );

}


// BOUCHAUD_HOTFIX11_SERIAL_BRDP
fn serial_status(t: &mut Reponse) {
    let (debut, fin) = crate::drivers::serial::trace_bornes();
    let _ = write!(
        t,
        ",\"oldest\":{},\"end\":{},\"capacity\":{},\"retained\":{}",
        debut,
        fin,
        crate::drivers::serial::trace_capacite(),
        fin.saturating_sub(debut),
    );
}

// Lecture SANS allocation et SANS effet de bord. Le contenu est hexadecimal:
// pas d'echappement JSON variable, donc la borne de REPONSE_MAX reste simple
// a prouver.
fn serial_read(t: &mut Reponse, demande: u64, combien: u16) {
    let (plus_ancien, fin) = crate::drivers::serial::trace_bornes();
    let demande_usize = demande.min(usize::MAX as u64) as usize;
    let debut = demande_usize.max(plus_ancien).min(fin);
    let n = (combien as usize)
        .min(super::brdp::SERIAL_READ_MAX as usize)
        .min(fin.saturating_sub(debut));
    let suivant = debut.saturating_add(n);
    let _ = write!(
        t,
        ",\"requested_start\":{},\"oldest\":{},\"start\":{},\"next\":{},\"end\":{},\
\"lost_before\":{},\"eof\":{},\"data_hex\":\"",
        demande,
        plus_ancien,
        debut,
        suivant,
        fin,
        demande_usize < plus_ancien,
        suivant >= fin,
    );
    for seq in debut..suivant {
        let _ = write!(t, "{:02x}", crate::drivers::serial::trace_octet(seq));
    }
    let _ = t.write_char('"');
}

fn services(t: &mut Reponse) {
    let (utilisateur_ms, systeme_ms, charge) = crate::gui::services::usage();
    let _ = write!(
        t,
        ",\"utilisateur_ms\":{utilisateur_ms},\"systeme_ms\":{systeme_ms},\"charge\":{charge}",
    );
}

// BOUCHAUD_HOTFIX12_SERVICES_REMOTE_DETAIL_V1
//
// La fenetre Services lit deja le registre central complet. BRDP lit maintenant
// exactement cette meme source de verite, par petites pages bornees.
const SERVICES_PAR_PAGE: usize = 1;

fn json_chaine(t: &mut Reponse, texte: &str) {
    let _ = t.write_char('"');
    for c in texte.chars() {
        match c {
            '"' => { let _ = t.write_str("\\\""); }
            '\\' => { let _ = t.write_str("\\\\"); }
            '\n' => { let _ = t.write_str("\\n"); }
            '\r' => { let _ = t.write_str("\\r"); }
            '\t' => { let _ = t.write_str("\\t"); }
            c if c.is_control() => { let _ = write!(t, "\\u{:04x}", c as u32); }
            c => { let _ = t.write_char(c); }
        }
    }
    let _ = t.write_char('"');
}

fn json_option_nombre<T: core::fmt::Display>(t: &mut Reponse, valeur: Option<T>) {
    match valeur {
        Some(v) => { let _ = write!(t, "{v}"); }
        None => { let _ = t.write_str("null"); }
    }
}

fn json_option_chaine(t: &mut Reponse, valeur: Option<&str>) {
    match valeur {
        Some(v) => json_chaine(t, v),
        None => { let _ = t.write_str("null"); }
    }
}

fn service_detail(t: &mut Reponse, e: &crate::kernel::services::registre::Entree) {
    use crate::kernel::services::registre;

    let _ = t.write_str("{\"id\":");
    json_chaine(t, e.id.texte());
    let _ = t.write_str(",\"parent\":");
    json_chaine(t, e.parent.texte());
    let _ = t.write_str(",\"genre\":");
    json_chaine(t, e.genre.nom());
    let _ = t.write_str(",\"etat\":");
    json_chaine(t, e.etat.nom());
    let _ = t.write_str(",\"raison\":");
    if e.raison.est_vide() { let _ = t.write_str("null"); } else { json_chaine(t, e.raison.texte()); }
    let _ = t.write_str(",\"prerequis\":");
    json_option_chaine(t, registre::prerequis(e.id.texte()));

    let _ = write!(
        t,
        ",\"debut_ns\":{},\"pret_ns\":{},\"derniere_activite_ns\":{},\
\"dernier_succes_ns\":{},\"derniere_erreur_ns\":{},\"derniere_transition_ns\":{},\
\"redemarrages\":{},\"reprises\":{},\"erreurs\":{}",
        e.debut_ns,
        e.pret_ns,
        e.derniere_activite_ns,
        e.dernier_succes_ns,
        e.derniere_erreur_ns,
        e.derniere_transition_ns,
        e.redemarrages,
        e.reprises,
        e.erreurs,
    );

    let k = e.kpi;
    let _ = t.write_str(",\"kpi\":{\"cpu_pour_mille\":");
    json_option_nombre(t, k.cpu_pour_mille);
    let _ = t.write_str(",\"rss_octets\":"); json_option_nombre(t, k.rss_octets);
    let _ = t.write_str(",\"vss_octets\":"); json_option_nombre(t, k.vss_octets);
    let _ = t.write_str(",\"disque_lu\":"); json_option_nombre(t, k.disque_lu);
    let _ = t.write_str(",\"disque_ecrit\":"); json_option_nombre(t, k.disque_ecrit);
    let _ = t.write_str(",\"rx_octets\":"); json_option_nombre(t, k.rx_octets);
    let _ = t.write_str(",\"tx_octets\":"); json_option_nombre(t, k.tx_octets);
    let _ = t.write_str(",\"latence_us\":"); json_option_nombre(t, k.latence_us);
    let _ = t.write_str(",\"latence_max_us\":"); json_option_nombre(t, k.latence_max_us);
    let _ = t.write_str(",\"operations\":"); json_option_nombre(t, k.operations);
    let _ = t.write_str(",\"pid\":"); json_option_nombre(t, k.pid);
    let _ = t.write_str(",\"instances\":"); json_option_nombre(t, k.instances);
    let _ = t.write_str(",\"fautes_nombre\":"); json_option_nombre(t, k.fautes_nombre);
    let _ = t.write_str(",\"fautes_total_us\":"); json_option_nombre(t, k.fautes_total_us);
    let _ = t.write_str(",\"fautes_pire_us\":"); json_option_nombre(t, k.fautes_pire_us);
    let _ = t.write_str(",\"ppid\":"); json_option_nombre(t, k.ppid);
    let _ = t.write_str(",\"groupe\":"); json_option_nombre(t, k.groupe);
    let _ = t.write_str(",\"threads\":"); json_option_nombre(t, k.threads);
    let _ = t.write_str(",\"threads_executables\":"); json_option_nombre(t, k.threads_executables);
    let _ = t.write_str(",\"cpu_chaud\":"); json_option_nombre(t, k.cpu_chaud);
    let _ = t.write_str(",\"cpu_chaud_pour_mille\":"); json_option_nombre(t, k.cpu_chaud_pour_mille);
    let _ = t.write_str(",\"migrations\":"); json_option_nombre(t, k.migrations);
    let _ = t.write_str(",\"commutations\":"); json_option_nombre(t, k.commutations);
    let _ = t.write_str(",\"fautes_dominante\":"); json_option_chaine(t, k.fautes_dominante);
    let _ = t.write_str("}}");
}

fn services_page(t: &mut Reponse, start: u16) {
    // Rafraichit les producteurs sans inventer une seconde mesure : chacun
    // conserve sa cadence propre (1 s protocoles, 5 s processus).
    crate::kernel::services::publie_les_indicateurs();
    crate::gui::services::releve_si_du();

    crate::kernel::services::avec_atelier(|atelier| {
        let total = atelier.connues;
        let debut = (start as usize).min(total);
        let fin = debut.saturating_add(SERVICES_PAR_PAGE).min(total);
        let _ = write!(
            t,
            ",\"t_ns\":{},\"total\":{},\"start\":{},\"next\":{},\"done\":{},\"entries\":[",
            crate::kernel::timer::monotonic_ns(), total, debut, fin, fin >= total,
        );
        for (rang, e) in atelier.entrees[debut..fin].iter().enumerate() {
            if rang != 0 { let _ = t.write_char(','); }
            service_detail(t, e);
        }
        let _ = t.write_char(']');
    });
}


// BOUCHAUD_P15_BROWSER_HANG_FORENSICS
const THREADS_PAR_PAGE: usize = 2;

fn forensics_status(t: &mut Reponse) {
    let now = crate::kernel::timer::monotonic_ns();
    let browser = crate::kernel::perf::browser_snapshot();
    let scheduler = crate::kernel::task::diagnostic_ordonnanceur();
    let threads = crate::kernel::task::forensic_counts(now);
    let sup = crate::kernel::navigateur::supervision::compteurs();
    let (wait_detached, wait_total_ns, wait_max_ns, wait_loops) =
        crate::kernel::sync::waitq_detached_stats();
    let (futex_waits, futex_wakes) = crate::kernel::task::futex_stats();
    let (ata_acquires, ata_wait_ns, ata_max_wait_ns) =
        crate::drivers::ata::contention_stats();
    let (nv_reads, nv_writes, nv_flushes, nv_errors, nv_timeouts) =
        crate::drivers::nvme::stats();
    let (nv_slots, nv_free, nv_depth, nv_slot_waits) =
        crate::drivers::nvme::file_stats();
    let (nv_flight, nv_quarantine, nv_deadlines, nv_late, nv_rejects) =
        crate::drivers::nvme::suivi_stats();

    let input_age_ms = if browser.last_input_ns == 0 { 0 } else {
        now.saturating_sub(browser.last_input_ns) / 1_000_000
    };
    let frame_age_ms = if browser.last_frame_ns == 0 { 0 } else {
        now.saturating_sub(browser.last_frame_ns) / 1_000_000
    };

    let mut nav_running = false;
    let mut nav_age_ms = 0u64;
    let mut tls_state = "none";
    let mut tls_age_ms = 0u64;
    let mut http_state = "none";
    let mut http_age_ms = 0u64;
    let mut download_state = "none";
    let mut download_age_ms = 0u64;
    if let Some((_url, _url_len, stages, begin, end, _refus, _refus_len)) =
        crate::kernel::services::navigation::instantane()
    {
        nav_running = begin != 0 && end == 0;
        nav_age_ms = if begin == 0 { 0 } else { now.saturating_sub(begin) / 1_000_000 };
        let tls = stages[crate::kernel::services::navigation::Etape::Tls as usize];
        let http = stages[crate::kernel::services::navigation::Etape::Http as usize];
        let dl = stages[crate::kernel::services::navigation::Etape::Telechargement as usize];
        tls_state = tls.etat.nom();
        tls_age_ms = tls.age_us(now) / 1_000;
        http_state = http.etat.nom();
        http_age_ms = http.age_us(now) / 1_000;
        download_state = dl.etat.nom();
        download_age_ms = dl.age_us(now) / 1_000;
    }

    let _ = write!(
        t,
        ",\"t_ns\":{},\"browser\":{{\"input_seq\":{},\"frame_seq\":{},\
\"inputs_total\":{},\"inputs_dropped\":{},\"frames_total\":{},\
\"input_age_ms\":{},\"frame_age_ms\":{},\"frame_gap_max_ms\":{},\
\"input_to_frame_max_ms\":{},\"pending_input\":{}}},\
\"threads\":{{\"ready\":{},\"blocked\":{},\"zombie\":{},\
\"active_syscalls\":{},\"waits_over_1s\":{},\"faults\":{}}},\
\"scheduler\":{{\"switches\":{},\"irq_preemptions\":{},\
\"deferred_preemptions\":{},\"wm_age_ms\":{},\"ready\":{},\"live\":{}}},\
\"supervision\":{{\"suivis\":{},\"rendus_vivants\":{},\"lancements\":{},\
\"sorties\":{},\"plantages\":{},\"orphelins\":{},\"relances_refusees\":{}}},\
\"waitq\":{{\"detached\":{},\"total_ms\":{},\"max_ms\":{},\
\"schedule_loops\":{}}},\
\"futex\":{{\"waits\":{},\"wakes\":{}}},\
\"storage\":{{\"ata_acquires\":{},\"ata_wait_ms\":{},\"ata_max_wait_ms\":{},\
\"nvme_present\":{},\"nvme_offline\":{},\"nvme_reads\":{},\"nvme_writes\":{},\
\"nvme_flushes\":{},\"nvme_errors\":{},\"nvme_timeouts\":{},\"nvme_busy\":{},\
\"nvme_slots\":{},\"nvme_free\":{},\"nvme_depth_max\":{},\"nvme_slot_waits\":{},\
\"nvme_inflight\":{},\"nvme_quarantine\":{},\"nvme_deadlines\":{},\
\"nvme_late\":{},\"nvme_rejects\":{}}},\
\"navigation\":{{\"running\":{},\"age_ms\":{},\"documents_loaded\":{},\
\"tls_state\":\"{}\",\"tls_age_ms\":{},\"http_state\":\"{}\",\
\"http_age_ms\":{},\"download_state\":\"{}\",\"download_age_ms\":{}}}",
        now,
        browser.input_seq, browser.frame_seq, browser.inputs_total,
        browser.inputs_dropped, browser.frames_total, input_age_ms, frame_age_ms,
        browser.frame_gap_max_ns / 1_000_000,
        browser.input_to_frame_max_ns / 1_000_000,
        browser.last_input_seq != 0 && browser.last_input_seq != browser.last_frame_input_seq,
        threads.ready, threads.blocked, threads.zombie, threads.active_syscalls,
        threads.waits_over_1s, threads.faults,
        scheduler.switches, scheduler.irq_preemptions, scheduler.deferred_preemptions,
        scheduler.wm_age_ms, scheduler.ready, scheduler.live,
        sup.suivis, sup.rendus_vivants, sup.lancements, sup.sorties, sup.plantages,
        sup.orphelins, sup.relances_refusees,
        wait_detached, wait_total_ns / 1_000_000,
        wait_max_ns / 1_000_000, wait_loops,
        futex_waits, futex_wakes,
        ata_acquires, ata_wait_ns / 1_000_000, ata_max_wait_ns / 1_000_000,
        crate::drivers::nvme::present(), crate::drivers::nvme::hors_service(),
        nv_reads, nv_writes, nv_flushes, nv_errors, nv_timeouts,
        crate::drivers::nvme::occupes(), nv_slots, nv_free, nv_depth, nv_slot_waits,
        nv_flight, nv_quarantine, nv_deadlines, nv_late, nv_rejects,
        nav_running, nav_age_ms, crate::kernel::services::navigation::documents_charges(),
        tls_state, tls_age_ms, http_state, http_age_ms, download_state, download_age_ms,
    );
}

fn threads_page(t: &mut Reponse, start: u16) {
    let now = crate::kernel::timer::monotonic_ns();
    let total = crate::kernel::task::registre_longueur();
    let begin = (start as usize).min(total);
    let end = begin.saturating_add(THREADS_PAR_PAGE).min(total);

    let _ = write!(
        t,
        ",\"t_ns\":{},\"total\":{},\"start\":{},\"next\":{},\"done\":{},\"entries\":[",
        now, total, begin, end, end >= total,
    );

    let mut first = true;
    for slot in begin..end {
        let Some(s) = crate::kernel::task::forensic_thread(slot, now) else { continue };
        if !first {
            let _ = t.write_char(',');
        }
        first = false;

        let (poll_step, poll_index, poll_fd) =
            crate::kernel::task::poll_detail_decode(s.poll_detail);
        let syscall_name = if s.syscall_nr == crate::kernel::task::FORENSIC_NO_SYSCALL {
            "none"
        } else {
            crate::kernel::abi::nr::name(s.syscall_nr)
        };
        let last_syscall_name =
            if s.last_syscall_nr == crate::kernel::task::FORENSIC_NO_SYSCALL {
                "none"
            } else {
                crate::kernel::abi::nr::name(s.last_syscall_nr)
            };

        let _ = write!(
            t,
            "{{\"slot\":{},\"generation\":{},\"pid\":{},\"tid\":{},\
\"state\":\"{}\",\"priority\":\"{}\",\"on_cpu\":{},\"last_cpu\":{},\
\"in_kernel\":{},\"wait\":\"{}\",\"wait_key\":\"{:#x}\",\
\"wait_aux\":\"{:#x}\",\"wait_age_ms\":{},\"wait_queue_key\":\"{:#x}\",\
\"futex_key\":\"{:#x}\",\"wake_deadline_ns\":{},\
\"syscall_nr\":{},\"syscall\":\"{}\",\"syscall_age_ms\":{},\
\"arg0\":\"{:#x}\",\"arg1\":\"{:#x}\",\"arg2\":\"{:#x}\",\
\"poll_phase\":\"{}\",\"poll_step\":{},\"poll_index\":{},\"poll_fd\":{},\
\"last_syscall_nr\":{},\"last_syscall\":\"{}\",\"last_result\":{},\
\"last_duration_us\":{},\"faults\":{},\"last_fault_addr\":\"{:#x}\",\
\"last_fault_age_ms\":{},\"activity_age_ms\":{},\
\"user_rip\":\"{:#x}\",\"user_rsp\":\"{:#x}\",\"user_rbp\":\"{:#x}\",\
\"user_ms\":{},\"kernel_ms\":{},\"switches\":{},\"migrations\":{},\
\"ready_age_ms\":{}}}",
            s.slot, s.generation, s.pid, s.tid,
            crate::kernel::task::forensic_state_name(s.state),
            crate::kernel::task::forensic_priority_name(s.priority),
            s.on_cpu, s.last_cpu, s.in_kernel,
            crate::kernel::task::forensic_wait_name(s.wait_kind),
            s.wait_key, s.wait_aux, s.wait_age_ns / 1_000_000,
            s.wait_queue_key, s.futex_key, s.wake_deadline_ns,
            s.syscall_nr, syscall_name, s.syscall_age_ns / 1_000_000,
            s.arg0, s.arg1, s.arg2,
            crate::kernel::task::forensic_poll_name(s.poll_phase),
            poll_step, poll_index, poll_fd,
            s.last_syscall_nr, last_syscall_name, s.last_syscall_result,
            s.last_syscall_duration_ns / 1_000,
            s.fault_count, s.last_fault_addr, s.last_fault_age_ns / 1_000_000,
            s.last_activity_age_ns / 1_000_000,
            s.user_rip, s.user_rsp, s.user_rbp,
            s.user_cpu_ns / 1_000_000, s.kernel_cpu_ns / 1_000_000,
            s.context_switches, s.migrations, s.ready_age_ns / 1_000_000,
        );
    }
    let _ = t.write_char(']');
}

fn processus(t: &mut Reponse) {
    let _ = write!(
        t,
        ",\"taches\":{},\"coeurs\":{}",
        crate::kernel::process::count(),
        crate::arch::x86_64::smp::discovered_cpus(),
    );
}

fn memoire(t: &mut Reponse) {
    // LE TAS TEL QUE LE NOYAU LE PUBLIE, sans recalcul. Voir `heap::stats`.
    let (utilise, libre, total) = crate::kernel::heap::stats();
    let _ = write!(
        t,
        ",\"tas_utilise\":{utilise},\"tas_libre\":{libre},\"tas_total\":{total}",
    );
}
