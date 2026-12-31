//! Le releve periodique du noyau dans le journal : processeur, memoire, entrees, USB.

use alloc::string::String;
use alloc::vec::Vec;
use crate::gui::framebuffer as fb;
use crate::gui::reveil;
use crate::gui::window::Win;
use crate::kernel::task;

/// Ecrit dans le journal qui consomme le processeur et la memoire.
///
/// Un gestionnaire des taches tient dans une ligne : le nom, le pid, la part de
/// processeur sur la periode et la taille de l'espace d'adressage. Le
/// Le denominateur est le temps mur du timer. L'idle n'est donc plus
/// redistribue artificiellement aux processus : la somme peut etre inferieure
/// a 100 %, ce qui represente du vrai idle ou du travail noyau.
pub fn releve(wins: &mut Vec<Win>, periode_ms: u64) {
    // BOUCHAUD_SMP_NG2_LOAD_LOG_V1
    task::log_smp_load();
    // BOUCHAUD_GPU_COMPOSITION_V2 : ce que le GPU a compose, ce que le
    // processeur a encore recopie des clients.
    let trames_clients: u64 = wins.iter().filter_map(|w| w.app.client()).map(|c| c.trames).sum();
    crate::gui::composition::releve(periode_ms, trames_clients);

    // BOUCHAUD_UX_KEY_DAMAGE_V1 : la preuve que la frappe ne repeint plus le
    // bureau. Taper du texte dans une page doit faire monter `vers_client`
    // seul ; `plein_ecran` ne bouge que sur une fermeture de fenetre ou de
    // menu. Une ligne par releve, pas une par touche.
    let (touches_client, touches_bureau, degats_pleins) = crate::gui::window_manager::stats_entree();
    crate::serial_println!(
        "[GUI-INPUT] touches_client={} touches_bureau={} degats_plein_ecran={}",
        touches_client, touches_bureau, degats_pleins,
    );

    // BOUCHAUD_GUI_DAMAGE_ORIGIN_V1 : d'ou viennent les degats, et ce que la
    // composition finit par copier. Une ligne par releve, jamais par evenement.
    let (par_origine, trames, pixels) = crate::gui::degats::stats_degats();
    let (rects, demandes, boite_gate0, fusions, debordements) =
        crate::gui::degats::stats_regions();
    let evites = boite_gate0.saturating_sub(pixels);
    crate::serial_println!(
        "[GUI-DAMAGE] full={} window={} cursor={} client={} taskbar={} menu={} icon={} topbar={} presents={} rects={} presented_pixels={} requested_pixels={} gate0_bbox_pixels={} saved_pixels={} merges={} overflows={} drawn_pixels={} text_pixels={}",
        par_origine[0], par_origine[1], par_origine[2], par_origine[3],
        par_origine[4], par_origine[5], par_origine[6], par_origine[7],
        trames, rects, pixels,
        demandes, boite_gate0, evites, fusions, debordements, fb::pixels_dessines(),
        // BOUCHAUD_GFX_TEXTE_SEGMENT_V1 : la depense qui n'apparaissait nulle
        // part. `blend_rgb` ne comptait rien, donc le rendu du texte etait le
        // seul chemin de dessin invisible aux metriques -- et c'est celui que
        // le compositeur repayait a CHAQUE rectangle de degat.
        fb::pixels_texte(),
    );
    // BOUCHAUD_GFX_PRESENT_TRACE_V1
    //
    // Le dernier maillon, sans lequel tout le reste ment. `present_calls` monte
    // meme quand `present_rect` refuse ; seul `lfb_copies` prouve que des pixels
    // ont atteint l'ecran. Si `present_calls` avance et `lfb_copies` non, le
    // motif de refus est dans les quatre compteurs suivants.
    let (demandes, copies, pixels_lfb, userland, tampon, lfb, vide, dernier_ns) =
        fb::trace_present();
    let (px, py, pw, ph) = fb::dernier_present_rect();
    let maintenant_ns = crate::kernel::timer::monotonic_ns();
    crate::serial_println!(
        "[GUI-PRESENT] debit_mio_s={} pat_coeurs={}/{} present_calls={} lfb_copies={} lfb_pixels={} \
         backbuffer_generation={} refused_userland={} refused_backbuffer={} \
         refused_lfb={} refused_empty_rect={} last_present_rect={},{},{},{} \
         last_present_ns={} since_last_present_ms={}",
        // LE DEBIT, qui dit si le framebuffer est combinable ou non.
        crate::drivers::gfx::debit_framebuffer_mio_s(),
        // ET LE COMPTE DE COEURS, qui dit s'il l'est POUR TOUS.
        //
        // La PAT est par coeur. Un coeur oublie verrait la meme page non
        // cachable la ou les autres la voient combinable -- et le manuel
        // declare INDEFINI le melange de types memoire pour une meme page.
        // Le compte etait releve avant le demarrage des coeurs secondaires,
        // donc il ne prouvait rien.
        crate::arch::x86_64::pat::coeurs_configures(),
        crate::arch::x86_64::smp::schedulable_cpus(),
        demandes, copies, pixels_lfb,
        fb::pixels_dessines(),
        userland, tampon, lfb, vide,
        px, py, pw, ph,
        dernier_ns,
        if dernier_ns == 0 { 0 } else { maintenant_ns.saturating_sub(dernier_ns) / 1_000_000 },
    );

    // BOUCHAUD_VIRTIO_GPU_2D_V1 : quand l'ecran est le scanout virtio-gpu 2D,
    // chaque presentation coute deux commandes au peripherique (transfert +
    // flush). Ce qu'elles coutent se lit ici, au rythme du releve.
    let (presents_ok, presents_echec, pixels_virtio, ns_virtio) =
        crate::drivers::virtio_gpu::compteurs();
    if presents_ok + presents_echec > 0 {
        let (sautes, cedes, non_cedables) = crate::drivers::virtio_gpu::compteurs_verrou();
        // BOUCHAUD_VIRTIO_GPU_IRQ_V1 : l'attente par interruption, au meme rythme.
        let i = crate::drivers::virtio_gpu::compteurs_irq();
        let t = crate::drivers::gfx::compteurs_tampon();
        let tr = crate::drivers::gfx::compteurs_trame();
        crate::serial_println!(
            "[GUI-VIRTIO-GPU] presents_ok={} presents_echec={} pixels_transferes={} ns_total={} us_par_present={} actif={} sautes={} cedes={} non_cedables={} \
             irq_armee={} irq_voulue={} irq={} irq_sans_progres={} dormantes={} sommeils={} reveils_sans_progres={} vus_par_relecture={} echues={} \
             tampon={} octets_copies={} octets_directs={} acces_en_transfert={} trame={} trames={} regions_differees={}",
            presents_ok, presents_echec, pixels_virtio, ns_virtio,
            ns_virtio / presents_ok.max(1) / 1000,
            crate::drivers::virtio_gpu::actif() as u8,
            sautes, cedes, non_cedables,
            i.armee as u8, i.voulue as u8, i.irq, i.irq_sans_progres, i.attentes_dormantes, i.sommeils,
            i.reveils_sans_progres, i.vus_par_relecture, i.echues,
            // BOUCHAUD_VIRTIO_GPU_TAMPONS_V1 (P10+.2b) : la composition et ses copies.
            if t.1 { "direct" } else { "copie" }, t.2, t.3, t.4,
            // BOUCHAUD_VIRTIO_GPU_TRAME_V1 (P10+.3b) : les trames soumises d'un bloc.
            if tr.0 { "on" } else { "off" }, tr.1, tr.2,
        );
    }

    // BOUCHAUD_GUI_EVENT_DRIVEN_V1 : ce que le compositeur a reellement fait,
    // et surtout ce qu'il n'a PAS fait. Une ligne par releve.
    crate::gui::reveil::publie();
    {
        let (succes, echecs) = crate::gui::atelier::matiere::stats_cache_flou();
        crate::serial_println!("[GUI-FLOU] cache_succes={} cache_echecs={}", succes, echecs);
    }

    let (mesures, total) = task::mesure_processus();
    crate::gui::services::observe(&mesures, total);
    // LES INDICATEURS DU REGISTRE, AU MEME RYTHME QUE LE RELEVE EXISTANT.
    //
    // Aucune mesure neuve n'est prise ici : la publication RASSEMBLE sous des
    // identifiants communs des compteurs qui existaient deja, chacun chez son
    // sous-systeme. C'est ce qui permet a la fenetre, a la ligne de commande
    // et a la boite noire de lire le meme chiffre.
    crate::kernel::services::publie_les_indicateurs();
    if total > 0 {
        let mut ligne = String::new();
        let sample_ns = crate::kernel::timer::monotonic_ns();
        for mesure in mesures.iter() {
            if mesure.ticks == 0 && mesure.rss_octets < 1024 * 1024 {
                continue; // rien a dire d'un processus qui n'a rien fait
            }
            if !ligne.is_empty() {
                ligne.push_str(" | ");
            }
            let online = crate::arch::x86_64::smp::schedulable_cpus();
            let mut cpu_map = String::from("[");
            for cpu in 0..online {
                if cpu != 0 { cpu_map.push(','); }
                cpu_map.push_str(&alloc::format!(
                    "{}",
                    mesure.cpu_map_ns[cpu].saturating_mul(100) / total,
                ));
            }
            cpu_map.push(']');
            crate::serial_println!(
                "[PROC-SAMPLE] v=1 t_ns={} pid={} name={} cpu_pct={} cpu_map={} ctx_delta={} mig_delta={} runnable_threads={} threads={} rss={} vss={}",
                sample_ns,
                mesure.pid,
                mesure.nom,
                mesure.ticks.saturating_mul(100) / total,
                cpu_map,
                mesure.context_switches,
                mesure.migrations,
                mesure.runnable_threads,
                mesure.taches,
                mesure.rss_octets,
                mesure.vss_octets,
            );
            ligne.push_str(&alloc::format!(
                "{} pid={} cpu {}% cpu_map={} rss {} Mio vss {} Mio thr={} ctx={} mig={}",
                mesure.nom,
                mesure.pid,
                mesure.ticks * 100 / total,
                cpu_map,
                mesure.rss_octets / (1024 * 1024),
                mesure.vss_octets / (1024 * 1024),
                mesure.taches,
                mesure.context_switches,
                mesure.migrations,
            ));
        }
        if !ligne.is_empty() {
            crate::serial_println!("[ps] {}", ligne);
        }
        crate::kernel::native::activite::journalise_stats();

        // ResourceGroup est une vue d'agrégation, pas une contrainte scheduler.
        // Un groupe multithread/multiprocessus peut utiliser tous les CPU.
        let mut groups: Vec<(u32, String, u64, u64, usize, u64, u64)> = Vec::new();
        for mesure in mesures.iter() {
            if let Some(group) = groups.iter_mut().find(|g| g.0 == mesure.resource_group_id) {
                group.2 = group.2.saturating_add(mesure.ticks);
                group.3 = group.3.saturating_add(mesure.rss_octets);
                group.4 = group.4.saturating_add(1);
                group.5 = group.5.saturating_add(mesure.context_switches);
                group.6 = group.6.saturating_add(mesure.migrations);
            } else {
                groups.push((mesure.resource_group_id, mesure.resource_group_name.clone(),
                    mesure.ticks, mesure.rss_octets, 1, mesure.context_switches, mesure.migrations));
            }
        }
        for (id, name, cpu_ns, rss, processes, ctx, migrations) in groups {
            crate::serial_println!(
                "[APP-SAMPLE] v=1 t_ns={} id={} name={} cpu_pct={} rss={} processes={} ctx_delta={} mig_delta={}",
                sample_ns, id, name, cpu_ns.saturating_mul(100) / total,
                rss, processes, ctx, migrations,
            );
        }
    }


    let sched = task::diagnostic_ordonnanceur();
    crate::serial_println!(
        "[sched] switches={} irq-preempt={} deferred={} wm-age={} ms ready={}/{}",
        sched.switches,
        sched.irq_preemptions,
        sched.deferred_preemptions,
        sched.wm_age_ms,
        sched.ready,
        sched.live
    );
    let clavier = crate::drivers::keyboard::stats();
    crate::serial_println!(
        "[kbd] irq={} attente={} perdus={} last={:#04x} status={:#04x} cfg={:#04x} PIC1={:#04x} ACK(F6/F4)={:#04x}/{:#04x}",
        clavier.irq,
        clavier.pending,
        clavier.dropped,
        clavier.last_scancode,
        clavier.controller_status,
        clavier.controller_config,
        clavier.pic_master_mask,
        clavier.ack_defaults,
        clavier.ack_enable
    );

    crate::serial_println!(
        "[USB-HID-V3] xhci={} ports={} devices={} keyboards={} mice={} \
polling={} scrutations_par_s={} replis_en_quarantaine={} repli_tours={} repli_servis={}",
        crate::drivers::xhci_active::is_active() as u8,
        crate::drivers::xhci_active::connected_ports(),
        crate::drivers::xhci_active::usb_devices(),
        crate::drivers::xhci_active::hid_keyboards(),
        crate::drivers::xhci_active::hid_mice(),
        crate::drivers::xhci_active::hid_polling() as u8,
        // LE CHIFFRE QUI A NOMME LE DEFAUT.
        //
        // Il valait 3 sur la machine de reference, et il a fallu extraire
        // l'enregistreur de vol pour le lire. Il se lit maintenant ici.
        crate::drivers::xhci_active::cadence_scrutation(),
        crate::drivers::xhci_active::replis_en_quarantaine(),
        // LE PONT EP0 A SON PROPRE FIL : ces deux chiffres le disent.
        //
        // `repli_tours` doit suivre la milliseconde, et `repli_servis` rester
        // tres en dessous -- un point servi par tour au plus. S'ils se
        // rejoignent, c'est que tous les points sont muets et que le pont
        // porte toute l'entree ; s'ils tombent tous les deux, le fil est mort.
        crate::drivers::xhci_active::repli_ep0_compteurs().0,
        crate::drivers::xhci_active::repli_ep0_compteurs().1,
    );

    // LE CHIEN DE GARDE DES POINTS HID.
    //
    // Le releve du 13 septembre montre une souris qui produit 692 evenements
    // puis se tait pour le reste de la session, sans que rien ne le dise :
    // vu du compteur d'evenements, une souris immobile et une souris morte se
    // ressemblent trait pour trait. Ces quatre nombres les separent.
    // `hors_service` a zero et `reprises` a zero : tout va bien. `reprises`
    // qui monte : un point s'arrete et on le remet en route. `hors_service`
    // non nul : le transport Interrupt-IN d'un peripherique est perdu et
    // c'est le pont EP0 qui le porte.
    let (reprises, reussies, hors_service, evenements_perdus) =
        crate::drivers::xhci_active::chien_de_garde_hid();
    crate::serial_println!(
        "[USB-HID-VEILLE] reprises={} reussies={} hors_service={} evenements_perdus={}",
        reprises, reussies, hors_service, evenements_perdus,
    );

    // UN ETAT PAR POINT DE TERMINAISON.
    //
    // Les compteurs globaux additionnent des points qui n'ont pas le meme
    // sort. Le releve du 15 septembre annonce `keyboards=2 mice=1` et
    // `clavier=0` : deux claviers enumeres, zero touche. Sur le MEME
    // peripherique, le point souris marchait et le point clavier non -- la
    // somme cachait exactement le fait qui nomme le defaut.
    //
    // Lecture : `evenements=0` avec `etat=1` et `deq == attendu` veut dire que
    // le controleur n'a jamais consomme notre TD. Un clavier au repos est dans
    // cet etat legitimement (il NAK tant qu'aucune touche n'est frappee) ;
    // un clavier sur lequel on tape ne devrait pas y rester.
    let (temoins_poses, temoins_refuses) =
        crate::drivers::xhci_active::temoins_clavier();
    crate::serial_println!(
        "[USB-HID-TEMOINS] poses={} refuses={} sondes_ep0_utiles={}",
        temoins_poses,
        temoins_refuses,
        crate::drivers::xhci_active::sondes_ep0_utiles(),
    );
    crate::drivers::xhci_active::pour_chaque_point_hid(|point| {
        crate::serial_println!(
            "[USB-HID-POINT] slot={} dci={} genre={} if={} proto={} mps={} periode_ms={} evenements={} silence_ms={} etat={} deq={:#x} attendu={:#x} quarantaine={} interrupt_casse={} echecs={}",
            point.slot,
            point.dci,
            match point.genre {
                1 => "clavier",
                2 => "souris",
                _ => "autre",
            },
            point.interface,
            point.protocole,
            point.max_paquet,
            point.periode_ms,
            point.evenements,
            point.silence_ms,
            point.etat_contexte,
            point.defilement,
            point.trb_attendu,
            point.en_quarantaine as u8,
            point.interrupt_casse as u8,
            point.echecs_repli,
        );
    });
    if crate::drivers::xhci_active::hid_ready() {
        crate::serial_println!("BOUCHAUD_INPUT_GREEN keyboard=1 mouse=1");
    }

    for w in wins.iter_mut() {
        if let Some(client) = w.app.client_mut() {
            crate::serial_println!("[gui] client {}", client.etat_journal(periode_ms));
            client.remet_compteurs();
        }
    }
}
