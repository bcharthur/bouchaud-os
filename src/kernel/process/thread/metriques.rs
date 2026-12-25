/// Snapshot SMP-NG2: charge physique, pression de runqueue, tache courante,
/// steals et migrations par CPU.
pub fn log_smp_load() {
    // Releve de DIAGNOSTIC. Il lisait toute la table sous gros verrou, une fois
    // par seconde, en bloquant les quatre coeurs pendant qu'il formatait du
    // texte. Le registre se lit sans verrou, et un compteur observe une
    // nanoseconde trop tot ne change aucune conclusion -- alors qu'un releve
    // qui fige la machine en change beaucoup.
    let online = smp::schedulable_cpus().max(1).min(MAX_CPUS);
    let mut line = alloc::string::String::from("[SMP-LOAD]");
    line.push_str(&alloc::format!(
        " total={} tlb={}",
        cpu::load_percent(),
        smp::tlb_shootdown_count(),
    ));

    for cpu_id in 0..online {
        let current_index = CURRENT[cpu_id].load(Ordering::Acquire);
        let (tid, pid) = if current_index != NO_TASK && current_index < tasks().len() {
            let t = &tasks()[current_index];
            (t.tid, t.process.pid)
        } else {
            (0, 0)
        };
        line.push_str(&alloc::format!(
            " c{}={} rq={} cur={}:{} steal={}/{} rej_bal={} rej_aff={} \
rej_inel={} rej_crs={} mig={}",
            cpu_id,
            cpu::load_percent_cpu(cpu_id),
            ready_count_cpu(cpu_id),
            pid,
            tid,
            RUNQ_STEALS[cpu_id].load(Ordering::Relaxed),
            STEAL_ATTEMPTS[cpu_id].load(Ordering::Relaxed),
            STEAL_REJECT_BALANCE[cpu_id].load(Ordering::Relaxed),
            STEAL_REJECT_AFFINITY[cpu_id].load(Ordering::Relaxed),
            // `rej_inel` est l'ecart entre les taches RETIREES et les vols
            // aboutis : le gaspillage du vol, jusqu'ici invisible.
            STEAL_REJECT_INELIGIBLE[cpu_id].load(Ordering::Relaxed),
            STEAL_REJECT_COURSE[cpu_id].load(Ordering::Relaxed),
            CPU_MIGRATIONS[cpu_id].load(Ordering::Relaxed),
        ));
    }
    crate::kernel::dmesg::log_fmt(format_args!("{}", line));
    // BOUCHAUD_BKL_SUPPRIME_V1 : les releves [BKL-STATS], [BKL-MAX-HOLD],
    // [BKL-COMPTES], [BKL-DOMAINES] et [BKL-INVENTAIRE] mesuraient un verrou
    // qui n'existe plus. Reste, de ce bloc, le repli d'identite -- une mesure
    // du domaine CPU-local, sans rapport avec lui.
    crate::kernel::dmesg::log_fmt(format_args!("[IDENTITE] repli={}", identite_repli()));
    // BOUCHAUD_C2_LATENCE_DANS_CHAQUE_TRACE_V1
    //
    // Ces deux releves n'etaient emis que par le rapport du navigateur, donc
    // uniquement quand un navigateur tournait. Les traces de stress -- memoire
    // SMP4, primitives, boot -- n'en portaient aucun, et les budgets de
    // latence n'avaient rien a verifier : ils ressortaient « absent du
    // journal », ce qui est honnete mais inutile.
    //
    // Ils sortent maintenant avec le reste du releve periodique. Ce sont les
    // deux chiffres qui mesurent ce que l'utilisateur RESSENT -- une
    // preemption reportee, une tache prete qui attend son coeur -- et ils
    // doivent exister dans toute trace ou l'on cherche un figement.
    crate::kernel::scheduler::preempt::log_stats();
    // Le releve des reveils et des preemptions de fils noyau existait
    // (`log_reveil`) et n'etait appele nulle part.
    crate::kernel::scheduler::preempt::log_reveil();
    crate::kernel::scheduler::latency::log_stats();
    // BOUCHAUD_VEILLE_ATTENTE_VIVE_V1 : taches vues prete depuis plus de
    // 200 ms PENDANT leur attente.
    // BOUCHAUD_SONDE_GEL_V1 : les coeurs restes sans tic, publies ici.
    publie_sonde_gel();
    publie_rapports_veille();
    let (episodes, pire, rapports) = compteurs_veille();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[SCHED-NG-VEILLE] episodes={} pire_ms={} rapports={}",
        episodes, pire / 1_000_000, rapports,
    ));
    // BOUCHAUD_CYCLE_DE_VIE_V1 : comment les morts imposees se terminent.
    // `refus` (endormissements refuses a une tache non prete) doit rester nul.
    let (condamnations, parquees, reveillees, frontiere, parking, refus) = compteurs_cycle_vie();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[SCHED-NG-CYCLE] condamnations={} tuees_parquees={} reveillees_pour_mourir={} \
mortes_frontiere={} mortes_parking={} endormissements_refuses={}",
        condamnations, parquees, reveillees, frontiere, parking, refus,
    ));
    // CE QUE FAIT UN PROCESSUS QUI TOURNE SANS AVANCER.
    //
    // `[PROC-SAMPLE] cpu_pct=76 ctx_delta=4` designe une attente active sans
    // la nommer. Ce classement la nomme : le numero d'appel le plus emis sur
    // la fenetre, et combien de fois il a repondu « rien pour l'instant ».
    crate::kernel::abi::log_profil_appels(crate::kernel::timer::monotonic_ns());
    log_files_execution();
    crate::kernel::heap::log_ng_stats();
    crate::kernel::memory::log_dma_stats();
    crate::drivers::bloc::log_stats();
    crate::kernel::navigateur::supervision::log_stats();
    let (tcp_rtx, tcp_rapides, tcp_rtt, tcp_srtt, tcp_rto, tcp_busy, tcp_sommeils) =
        crate::net::transport::retransmission::stats();
    // BOUCHAUD_C13_RTT_DE_POIGNEE_V1 : `srtt_ms` et `rto_ms` decrivent la
    // DERNIERE connexion de `tcp::fetch`, le recuperateur HTTP du noyau. Un
    // navigateur ring 3 n'y passe pas : ses sockets descendent par
    // `TcpConn::connect`. Les grandeurs de poignee, elles, couvrent ce
    // chemin-la -- c'est-a-dire celui que l'utilisateur emprunte reellement.
    let (poignees, syn_rtx, rtt_min, rtt_max, rtt_moyen) =
        crate::net::transport::retransmission::stats_poignee();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[NET-TCP] retransmissions={} rapides={} echantillons_rtt={} srtt_ms={} rto_ms={} busy_poll_tours={} sommeils={} poignees={} syn_retransmis={} rtt_min_ms={} rtt_moyen_ms={} rtt_max_ms={}",
        tcp_rtx, tcp_rapides, tcp_rtt, tcp_srtt, tcp_rto, tcp_busy, tcp_sommeils,
        poignees, syn_rtx, rtt_min, rtt_moyen, rtt_max,
    ));
    // BOUCHAUD_TCP_SOCKETS_FIABLES_V1 : le TCP des sockets d'anneau 3, celui de
    // Ladybird. `non_partis` compte les trames de donnees qui ne sont pas
    // parties a leur premiere emission (ARP expire, anneau plein) : avant la
    // file d'emission, chacune etait une connexion figee jusqu'a l'echeance
    // du serveur. `renvois` dit combien ont ete rattrapees.
    let (non_partis, renvois, renvois_rapides, abandons, files_pleines) =
        crate::net::transport::retransmission::stats_sockets();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[NET-TCP-SOCKETS] non_partis={} renvois={} renvois_rapides={} abandons={} files_pleines={}",
        non_partis, renvois, renvois_rapides, abandons, files_pleines,
    ));
    // L'ETAT DU LIEN, A CHAQUE RELEVE ET PAS SEULEMENT AU DEMARRAGE.
    //
    // Le releve physique du 12 septembre 2026 disait `LINK_DOWN` une fois, a
    // la cinquieme seconde, et plus rien ensuite. Il a fallu relire le
    // journal de boot pour comprendre pourquoi le navigateur repondait
    // « Unable to resolve host » cinq minutes plus tard. Cette ligne repond a
    // la question la ou on la pose.
    // CE QUE LE PROCESSEUR A PRODUIT SANS QU'ON LE DEMANDE.
    //
    // Les parasites du 8259 et du LAPIC existent sur tout x86 physique et sont
    // quasi absents de QEMU : c'est exactement le genre d'ecart qui fait
    // qu'une image verte en emulation tombe sur la machine. `idt_absentes`
    // doit rester a zero -- une porte manquante veut dire qu'un vecteur est
    // livre sans que personne le serve.
    let (irq7_p, irq7_r, irq15_p, irq15_r, lapic_p, idt_absentes) =
        crate::arch::x86_64::idt::compteurs_imprevus();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[IRQ-IMPREVUES] pic_irq7_spurious={} pic_irq7_reelles={} pic_irq15_spurious={} pic_irq15_reelles={} lapic_spurious={} idt_absentes={}",
        irq7_p, irq7_r, irq15_p, irq15_r, lapic_p, idt_absentes,
    ));
    let qualite = crate::net::qualite_lien();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[NET-LIEN] verdict={} lien={} vitesse_mbps={} duplex={} trames_perdues={} \
nom={} ip={} gw={} dns={}",
        crate::net::nom_verdict(),
        crate::drivers::e1000::link_up() as u8,
        qualite.vitesse_mbps,
        if qualite.duplex_complet { "complet" } else { "alternat" },
        qualite.trames_perdues,
        crate::net::nom_reseau(),
        crate::net::ipv4::format_addr(&crate::net::our_ip()),
        crate::net::ipv4::format_addr(&crate::net::gateway()),
        crate::net::ipv4::format_addr(&crate::net::dns_server()),
    ));
    // CE QUE LE ROUTAGE DE RECEPTION A VU.
    //
    // Une resolution ARP qui echoue rend le reseau inutilisable pour tout ce
    // qui est unicast -- donc pour toute page -- alors que le lien est a
    // 1000 Mb/s et que le bail DHCP est pose. C'est exactement ce qui s'est
    // passe le 13 septembre, et il a fallu remonter un `parti=false` a travers
    // quatre couches pour le nommer. Ces six nombres repondent directement.
    let (routees, arp_vues, dhcp_vues, arp_ok, arp_ko, arp_non_emis) =
        crate::net::compteurs_routage();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[NET-ROUTAGE] trames={} arp={} dhcp={} arp_resolus={} arp_echoues={} arp_non_emis={} tx_anneau_plein={} rx_abimees={}",
        routees, arp_vues, dhcp_vues, arp_ok, arp_ko, arp_non_emis,
        crate::drivers::e1000::tx_anneau_plein(),
        crate::drivers::rtl8168::rx_abimees(),
    ));
    // BOUCHAUD_RTL8168_RX_VIVANT_V1 : L'ETAT DU MOTEUR, PAS SEULEMENT SON BILAN.
    //
    // `trames=104` puis plus rien ne permet PAS de choisir entre quatre
    // pannes : moteur arrete, anneau sature, descripteurs desynchronises,
    // carte disparue du bus. Ces nombres-ci tranchent sans qu'on ait a
    // deviner, et ils tiennent en une ligne.
    let nic = crate::drivers::rtl8168::releve();
    if nic.xid != 0 || nic.rx_paquets != 0 {
        crate::kernel::dmesg::log_fmt(format_args!(
            "[NET-RTL8168] xid={:#05x} gen={} chip_cmd={:#04x} intr_status={:#06x} \
rx_cur={} tx_cur={} rx_paquets={} rx_octets={} tx_paquets={} tx_octets={} \
rx_dernier_ns={} tx_dernier_ns={} desc_materiel={} desc_processeur={} desc_courant={:#010x} \
rx_missed={} isr_lectures={} isr_rx_ok={} isr_rx_err={} isr_rx_overflow={} \
isr_rx_fifo_over={} isr_tx_err={} isr_link_chg={} isr_sys_err={} isr_absente={} \
rx_rearmements={} rx_reprises={} rx_reprises_echouees={} rx_abandonnees={} invariant={}",
            nic.xid, nic.generation, nic.chip_cmd, nic.intr_status,
            nic.rx_cur, nic.tx_cur,
            nic.rx_paquets, nic.rx_octets, nic.tx_paquets, nic.tx_octets,
            nic.rx_dernier_ns, nic.tx_dernier_ns,
            nic.rx_desc_materiel, nic.rx_desc_processeur, nic.rx_desc_courant,
            nic.rx_missed,
            nic.isr_lectures, nic.isr_rx_ok, nic.isr_rx_err, nic.isr_rx_overflow,
            nic.isr_rx_fifo_over, nic.isr_tx_err, nic.isr_link_chg,
            nic.isr_system_error, nic.isr_carte_absente,
            nic.rx_rearmements, nic.rx_reprises, nic.rx_reprises_echouees,
            nic.rx_abandonnees,
            nic.invariant.unwrap_or("intact"),
        ));
    }
    let (pages_chaudes, fichiers_chauds, prechauffage_ns) =
        crate::kernel::prechauffage::compteurs();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[PRECHAUFFAGE] termine={} fichiers={} pages={} duree_ms={}",
        crate::kernel::prechauffage::termine() as u8,
        fichiers_chauds,
        pages_chaudes,
        prechauffage_ns / 1_000_000,
    ));
    let (futex_attentes, futex_reveils) = futex_stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[FUTEX] attentes={} reveils={}",
        futex_attentes, futex_reveils,
    ));
    let (_, _, backing_reads, backing_bytes) = crate::fs::backing::stats();
    let (cache_hits, readahead_hits) = crate::fs::backing::cache_stats();
    let readahead_pages = crate::fs::backing::readahead_pages();
    let (clean_hits, clean_misses, clean_waits, clean_shared) =
        crate::kernel::clean_page_cache::stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[BACKING-CACHE] reads={} bytes={} io_us={} io_worst_us={} hits={} readahead_hits={} readahead_pages={} clean_hit={} clean_miss={} clean_wait={} clean_shared={} fault_wait={}",
        backing_reads, backing_bytes,
        // BOUCHAUD_C49 : le TEMPS du disque, separe de son volume. Sans lui,
        // « 2440 fautes fichier en 8 s » ne dit pas si le disque y est pour
        // quelque chose.
        crate::fs::backing::disk_read_timing().2 / 1_000,
        crate::fs::backing::disk_read_timing().3 / 1_000,
        cache_hits, readahead_hits, readahead_pages,
        clean_hits, clean_misses, clean_waits, clean_shared, demand_fault_waits(),
    ));
    // BOUCHAUD_C51_OU_SONT_LES_HUIT_SECONDES
    //
    // La decomposition du chemin FichierPrive, avec son RESIDU publie plutot
    // que reparti. Les trois familles de backing sont separees : une lecture
    // ATA et un memcpy depuis le ramdisk UEFI ne se soignent pas pareil, et
    // les additionner rendrait le chiffre illisible la ou il doit trancher.
    {
        let (n, total_ns, attente, cache, backing, mm, map) =
            crate::kernel::task::phases_fichier();
        let explique = attente
            .saturating_add(cache)
            .saturating_add(backing)
            .saturating_add(mm)
            .saturating_add(map);
        crate::kernel::dmesg::log_fmt(format_args!(
            "FAULT_FILE_BREAKDOWN faults={} total_us={} wait_us={} cache_us={} \
backing_us={} mm_lock_us={} map_us={} explique_us={} residual_us={} residual_pct={}",
            n,
            total_ns / 1_000,
            attente / 1_000,
            cache / 1_000,
            backing / 1_000,
            mm / 1_000,
            map / 1_000,
            explique / 1_000,
            total_ns.saturating_sub(explique) / 1_000,
            if total_ns != 0 { total_ns.saturating_sub(explique) * 100 / total_ns } else { 0 },
        ));
        let (na, ta, pa) = crate::kernel::task::attente_chargeur();
        crate::kernel::dmesg::log_fmt(format_args!(
            "FAULT_WAIT count={} total_us={} worst_us={}",
            na, ta / 1_000, pa / 1_000,
        ));
        let (dr, db, dn, dw) = crate::fs::backing::disk_read_timing();
        crate::kernel::dmesg::log_fmt(format_args!(
            "BACKING_DISK reads={} bytes={} total_us={} worst_us={}",
            dr, db, dn / 1_000, dw / 1_000,
        ));
        let (mr, mb, mn, mw) = crate::fs::backing::memory_read_timing();
        crate::kernel::dmesg::log_fmt(format_args!(
            "BACKING_MEMORY reads={} bytes={} total_us={} worst_us={}",
            mr, mb, mn / 1_000, mw / 1_000,
        ));
    }

    let (resolved, retry, invalid, io_error, retired) = fault_outcome_stats();
    let (waitq_detached, waitq_detached_ns, waitq_detached_max_ns, waitq_detached_loops) = crate::kernel::sync::waitq_detached_stats();
    let waitq_sans_verrou = crate::kernel::sync::waitq_wake_sans_verrou();
    let (ata_acquires, ata_wait_ns, ata_max_ns) = crate::drivers::ata::contention_stats();
    let (exec_wait_ns, exec_max_ns) = crate::kernel::abi::proc::exec_quiesce_stats();
    let (fault_registry_current, fault_registry_peak) = fault_registry_stats();
    let (retry_yields, retry_max_chain) = fault_retry_stats();
    let (clean_entries, clean_reclaimable) = crate::kernel::clean_page_cache::lifetime_stats();
    let (shared_nodes, shared_pages, shared_orphans) = crate::kernel::partage::lifetime_stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[MM-NG6] fault_resolved={} fault_retry={} fault_invalid={} fault_io_error={} fault_retired={} fault_retry_yields={} fault_retry_max_chain={} fault_registry_current={} fault_registry_peak={} clean_cache_entries={} clean_cache_reclaimable={} shared_cache_nodes={} shared_cache_pages={} shared_cache_orphans={} waitq_wake_sans_verrou={} exec_wait_ns={} exec_max_ns={} ata_acquires={} ata_wait_ns={} ata_max_ns={}",
        resolved, retry, invalid, io_error, retired, retry_yields, retry_max_chain,
        fault_registry_current, fault_registry_peak,
        clean_entries, clean_reclaimable, shared_nodes, shared_pages, shared_orphans,
        waitq_sans_verrou,
        exec_wait_ns,
        exec_max_ns, ata_acquires, ata_wait_ns, ata_max_ns,
    ));
    let (cluster_attempts, cluster_mapped, cluster_miss, cluster_already, cluster_aborts, cluster_max_batch, cluster_mm_locks) = fault_cluster_stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[MM-CLUSTER] attempts={} mapped={} cache_miss={} already={} aborts={} max_batch={} mm_locks={}",
        cluster_attempts, cluster_mapped, cluster_miss, cluster_already, cluster_aborts, cluster_max_batch, cluster_mm_locks,
    ));
    let (zero_faults, zero_triggered, zero_mapped, zero_already, zero_aborts, zero_max_batch) = zero_fault_cluster_stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[MM-ZERO-CLUSTER] faults={} triggered={} mapped={} already={} aborts={} max_batch={}",
        zero_faults, zero_triggered, zero_mapped, zero_already, zero_aborts, zero_max_batch,
    ));
    crate::serial_println!(
        "[WAITQ-DETACHED] waits={} wait_ns={} wait_max_ns={} schedule_loops={}",
        waitq_detached,
        waitq_detached_ns,
        waitq_detached_max_ns,
        waitq_detached_loops,
    );
    log_smp_sample(online);
}

fn sample_list(values: &[u64], online: usize) -> String {
    let mut out = String::from("[");
    for cpu in 0..online {
        if cpu != 0 { out.push(','); }
        out.push_str(&alloc::format!("{}", values[cpu]));
    }
    out.push(']');
    out
}

fn log_smp_sample(online: usize) {
    let now = crate::kernel::timer::monotonic_ns();
    let mut current = SmpSamplePrevious {
        t_ns: now,
        ctx: CONTEXT_SWITCHES.load(Ordering::Relaxed),
        migrations: [0; MAX_CPUS],
        steal_ok: [0; MAX_CPUS],
        steal_try: [0; MAX_CPUS],
        reject_balance: [0; MAX_CPUS],
        reject_affinity: [0; MAX_CPUS],
        page_faults: [0; MAX_CPUS],
        tlb: smp::tlb_shootdown_count(),
        gpu_presents: 0,
        gpu_bytes: 0,
        irq_preemptions: IRQ_PREEMPTIONS.load(Ordering::Relaxed),
        deferred_preemptions: DEFERRED_PREEMPTIONS.load(Ordering::Relaxed),
    };
    let gpu = crate::drivers::gpu::stats();
    current.gpu_presents = gpu.presents;
    current.gpu_bytes = gpu.bytes_presented;
    let mut load = [0u64; MAX_CPUS];
    let mut runnable = [0u64; MAX_CPUS];
    let mut rq = [0u64; MAX_CPUS];
    for cpu in 0..online {
        load[cpu] = crate::arch::x86_64::cpu::load_percent_cpu(cpu) as u64;
        runnable[cpu] = ready_count_cpu(cpu) as u64;
        if let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu) {
            rq[cpu] = crate::arch::x86_64::cpu_local::local(id).run_queue_len() as u64;
        }
        current.migrations[cpu] = CPU_MIGRATIONS[cpu].load(Ordering::Relaxed);
        current.steal_ok[cpu] = RUNQ_STEALS[cpu].load(Ordering::Relaxed);
        current.steal_try[cpu] = STEAL_ATTEMPTS[cpu].load(Ordering::Relaxed);
        current.reject_balance[cpu] = STEAL_REJECT_BALANCE[cpu].load(Ordering::Relaxed);
        current.reject_affinity[cpu] = STEAL_REJECT_AFFINITY[cpu].load(Ordering::Relaxed);
        current.page_faults[cpu] = STALL_PF_BEGIN[cpu].load(Ordering::Relaxed);
    }
    let previous = unsafe { SMP_SAMPLE_PREVIOUS.replace(current) };
    let Some(previous) = previous else { return; };
    let elapsed = now.saturating_sub(previous.t_ns);
    if elapsed < 500_000_000 { return; }
    let delta = |a: &[u64; MAX_CPUS], b: &[u64; MAX_CPUS]| {
        let mut out = [0u64; MAX_CPUS];
        for cpu in 0..online { out[cpu] = a[cpu].saturating_sub(b[cpu]); }
        out
    };
    let migrations = delta(&current.migrations, &previous.migrations);
    crate::kernel::dmesg::log_fmt(format_args!(
        "[SMP-SAMPLE] v=3 t_ns={} window_ns={} load={} runnable={} rq={} ctx_delta={} mig_delta={} steal_ok_delta={} steal_try_delta={} steal_rej_bal_delta={} steal_rej_aff_delta={} pf_delta={} tlb_delta={} irq_preempt_delta={} deferred_preempt_delta={} fb_presents_delta={} fb_bytes_delta={} coeur_libre={}",
        now, elapsed, sample_list(&load, online), sample_list(&runnable, online),
        sample_list(&rq, online), current.ctx.saturating_sub(previous.ctx),
        migrations[..online].iter().copied().sum::<u64>(),
        sample_list(&delta(&current.steal_ok, &previous.steal_ok), online),
        sample_list(&delta(&current.steal_try, &previous.steal_try), online),
        sample_list(&delta(&current.reject_balance, &previous.reject_balance), online),
        sample_list(&delta(&current.reject_affinity, &previous.reject_affinity), online),
        sample_list(&delta(&current.page_faults, &previous.page_faults), online),
        current.tlb.saturating_sub(previous.tlb),
        current.irq_preemptions.saturating_sub(previous.irq_preemptions),
        current.deferred_preemptions.saturating_sub(previous.deferred_preemptions),
        current.gpu_presents.saturating_sub(previous.gpu_presents),
        current.gpu_bytes.saturating_sub(previous.gpu_bytes),
        migrations_coeur_libre(),
    ));
}

/// Instantane d'un processus pour le journal : (pid, nom, ticks, octets).
pub struct Mesure {
    pub pid: u32,
    /// PID du parent.
    ///
    /// BOUCHAUD_C27_ARBRE_PAR_PROCESSUS
    ///
    /// Sans lui, la fenetre Services ne peut pas dire QUI a lance quoi : elle
    /// affiche une liste plate de processus qui portent le meme nom. Or la
    /// question qu'on se pose devant un navigateur lent est « lequel de ces
    /// WebContent, et sous quel BrowserHost ? ».
    pub ppid: u32,
    pub nom: String,
    pub resource_group_id: u32,
    pub resource_group_name: String,
    /// Ticks CPU consommes depuis le dernier releve.
    pub ticks: u64,
    /// Compatibilite historique : desormais RSS reel, pas taille virtuelle.
    pub octets: u64,
    pub rss_octets: u64,
    pub vss_octets: u64,
    pub taches: usize,
    pub cpu_map_ns: [u64; MAX_CPUS],
    pub migrations: u64,
    pub context_switches: u64,
    pub runnable_threads: usize,
}

/// Compteurs de la derniere mesure, pour rendre un delta plutot qu'un cumul.
///
/// Un cumul depuis le demarrage ne dit rien d'utile : au bout d'une minute,
/// tout le monde a « beaucoup » de ticks. Ce qu'on veut lire, c'est ce qui s'est
/// passe depuis la ligne precedente du journal.
type CumulProcessus = (u32, u64, [u64; MAX_CPUS], u64, u64);

/// La mesure precedente : instant de debut, cumuls par processus, runtime par
/// TID (ce dernier sert a verifier qu'un fil ne consomme pas plus d'un CPU
/// logique sur la fenetre).
///
/// BOUCHAUD_COMPTA_SEQLOCK_V1 -- sous verrou. C'etaient trois `static mut`,
/// alors que `mesure_processus` a TROIS appelants concurrents (le fil des
/// mesures, le gestionnaire de fenetres, la commande `ps`) : l'un pouvait
/// liberer le vecteur pendant qu'un autre le clonait, et lire l'instant d'une
/// passe avec les compteurs d'une autre. Le verrou ne couvre que la copie et
/// le remplacement, jamais le parcours des taches.
struct MesurePrecedente {
    ns: u64,
    cumuls: Vec<CumulProcessus>,
    taches: Vec<(u32, u64)>,
}

static MESURE_PRECEDENTE: SpinLock<MesurePrecedente> =
    SpinLock::new(MesurePrecedente { ns: 0, cumuls: Vec::new(), taches: Vec::new() });

/// Ce que le repartiteur graphique lit d'un processus utilisateur : des cumuls,
/// jamais un delta. Chaque lecteur garde sa propre reference.
#[derive(Clone, Copy, Debug)]
pub struct ChargeProcessus {
    pub pid: u32,
    pub parent: u32,
    pub fils: u32,
    pub interactif: bool,
    pub cpu_ns: u64,
    pub commutations: u64,
    /// La plus longue salve en cours : temps processeur du fil le plus occupe
    /// depuis qu'il a dormi pour la derniere fois.
    pub salve_ns: u64,
}

pub fn charges_graphiques() -> Vec<ChargeProcessus> {
    let now = crate::kernel::timer::monotonic_ns();
    let mut charges: Vec<ChargeProcessus> = Vec::new();
    for task in tasks().iter() {
        if task.noyau || task.state == TaskState::Zombie {
            continue;
        }
        let lu = lecture_compta(task, now);
        let cpu_ns = lu.user_ns.saturating_add(lu.noyau_ns).saturating_add(lu.vivant);
        // Un fil endormi n'a pas de salve en cours : celle qu'il vient de finir
        // ne compte plus.
        let salve_ns = if task.state == TaskState::Blocked { 0 } else { task.salve_ns.charge() };
        let interactif = task.priorite.charge() == Priorite::Interactive;
        match charges.iter_mut().find(|c| c.pid == task.process.pid) {
            Some(c) => {
                c.fils += 1;
                c.cpu_ns = c.cpu_ns.saturating_add(cpu_ns);
                c.commutations = c.commutations.saturating_add(task.context_switches.charge());
                c.salve_ns = c.salve_ns.max(salve_ns);
                // Un fil ne apres le classement reste a reclasser.
                c.interactif &= interactif;
            }
            None => charges.push(ChargeProcessus {
                pid: task.process.pid,
                parent: task.process.parent,
                fils: 1,
                interactif,
                cpu_ns,
                commutations: task.context_switches.charge(),
                salve_ns,
            }),
        }
    }
    charges
}

/// Mesure tous les processus vivants et remet les compteurs a la reference.
///
/// Rend aussi le nombre total de ticks ecoules sur la periode, seul denominateur
/// honnete d'un pourcentage : compter sur l'horloge murale donnerait des totaux
/// qui depassent 100 % des que la machine dort.
pub fn mesure_processus() -> (Vec<Mesure>, u64) {
    let now = crate::kernel::timer::monotonic_ns();
    let (previous_ns, precedents, previous_tasks) = {
        let precedente = MESURE_PRECEDENTE.lock();
        (precedente.ns, precedente.cumuls.clone(), precedente.taches.clone())
    };
    let window = if previous_ns == 0 { now.max(1) } else { now.saturating_sub(previous_ns).max(1) };
    let mut current_tasks: Vec<(u32, u64)> = Vec::new();
    let mut cumuls: Vec<CumulProcessus> = Vec::new();
    let mut mesures: Vec<Mesure> = Vec::new();
    // BOUCHAUD_REGISTRE_ECRIVAIN_DEUX_TEMPS_V1 (#283) : AUCUN verrou de
    // processus sous la lecture du registre. Le `Mm` et les metadonnees sont
    // lus apres, sur des `Arc` pris pendant le parcours. Tourner sur le `Mm`
    // d'un WebWorker en tenant la lecture etait l'arete lecteur -> `Mm` du
    // gel releve le 17/11 (voir `registre.rs`, `ACTIF`).
    let mut a_mesurer: Vec<Arc<Process>> = Vec::new();

    for task in tasks().iter() {
        if task.state == TaskState::Zombie {
            continue;
        }
        let pid = task.process.pid;
        // Inclure la tranche actuellement en cours sans modifier le curseur :
        // le delta du prochain snapshot soustraira exactement ce même préfixe.
        // BOUCHAUD_COMPTA_SEQLOCK_V1 : curseur, compteurs et cases par coeur
        // lus d'un seul tenant.
        let lu = lecture_compta(task, now);
        let live = lu.vivant;
        let runtime = lu.user_ns.saturating_add(lu.noyau_ns).saturating_add(live);
        let mut cpu_map_snapshot = lu.par_coeur;
        if live != 0 && lu.coeur >= 0 {
            let cpu = lu.coeur as usize;
            if cpu < MAX_CPUS { cpu_map_snapshot[cpu] = cpu_map_snapshot[cpu].saturating_add(live); }
        }
        if let Some((_, before)) = previous_tasks.iter().find(|(tid, _)| *tid == task.tid) {
            let delta = runtime.saturating_sub(*before);
            // BOUCHAUD_COMPTA_SEQLOCK_V1 -- la borne, demontree.
            //
            // Notons C(t) le temps CPU reel de la tache jusqu'a t, now(k) le
            // debut de la passe k, lu(k) l'instant ou CETTE tache vient d'etre
            // lue (lu(k) >= now(k)), e l'ecart d'horloge entre deux coeurs.
            // La lecture est coherente (sequence) ; elle rend
            //   R(k) <= C(lu(k)) + e   (un repli posterieur a now(k) est vu)
            //   R(k) >= C(now(k)) - e  (sinon la tranche vive est ajoutee).
            // Donc R(k) - R(k-1) <= lu(k) - now(k-1) + 2e : un fil ne peut pas
            // consommer plus de temps CPU qu'il ne s'ecoule de temps mur.
            // `window` seule (now(k) - now(k-1)) oubliait lu(k) - now(k), la
            // duree du parcours de la table -- que l'hote KVM peut allonger
            // en suspendant le vCPU. La marge de 1 ms ne couvre plus que 2e.
            // Un tid recycle entre deux passes a vecu moins que la fenetre :
            // la borne vaut aussi pour lui.
            let borne = crate::kernel::timer::monotonic_ns().saturating_sub(previous_ns);
            debug_assert!(delta <= borne.saturating_add(1_000_000),
                "task: runtime > fenêtre tid={} delta={} borne={} window={}", task.tid, delta, borne, window);
        }
        current_tasks.push((task.tid, runtime));
        match cumuls.iter_mut().find(|(autre, _, _, _, _)| *autre == pid) {
            Some((_, total, cpu_map, migrations, switches)) => {
                *total = total.saturating_add(runtime);
                *migrations = migrations.saturating_add(task.migrations.charge());
                *switches = switches.saturating_add(task.context_switches.charge());
                for cpu in 0..MAX_CPUS {
                    cpu_map[cpu] = cpu_map[cpu].saturating_add(cpu_map_snapshot[cpu]);
                }
            }
            None => {
                // Un espace Mm appartient au processus, pas a chacun de ses
                // threads. WebContent avait 18 threads dans le run de preuve :
                // le releve lui faisait donc payer 18 fois le meme RSS.
                let process = &task.process;
                a_mesurer.push(Arc::clone(process));
                cumuls.push((pid, runtime, cpu_map_snapshot, task.migrations.charge(), task.context_switches.charge()));
                mesures.push(Mesure {
                    pid,
                    ppid: process.parent,
                    nom: String::new(),
                    resource_group_id: process.resource_group_id,
                    resource_group_name: process.resource_group_name.clone(),
                    ticks: 0,
                    octets: 0,
                    rss_octets: 0,
                    vss_octets: 0,
                    taches: 0,
                    cpu_map_ns: [0; MAX_CPUS],
                    migrations: 0,
                    context_switches: 0,
                    runnable_threads: 0,
                });
            }
        }
        if let Some(mesure) = mesures.iter_mut().find(|m| m.pid == pid) {
            mesure.taches += 1;
            mesure.migrations = mesure.migrations.saturating_add(task.migrations.charge());
            mesure.context_switches =
                mesure.context_switches.saturating_add(task.context_switches.charge());
            if task.state == TaskState::Ready {
                mesure.runnable_threads += 1;
            }
        }
    }

    // Lecture du registre rendue : les verrous de chaque processus, un a un.
    for process in a_mesurer {
        let usage = crate::kernel::resource::memory_usage(&process);
        let nom = process.metadata.lock().name.clone();
        if let Some(mesure) = mesures.iter_mut().find(|m| m.pid == process.pid) {
            mesure.nom = nom;
            mesure.octets = usage.rss;
            mesure.rss_octets = usage.rss;
            mesure.vss_octets = usage.vss;
        }
    }

    let (rss_snapshots, rss_pages) = crate::kernel::resource::rss_o1_stats();
    crate::kernel::dmesg::log_fmt(format_args!(
        "[MM-RSS-O1] snapshots={} pages_observed={} processes={} live_tasks={}",
        rss_snapshots,
        rss_pages,
        mesures.len(),
        current_tasks.len(),
    ));

    for mesure in mesures.iter_mut() {
        let cumul = cumuls
            .iter()
            .find(|(pid, _, _, _, _)| *pid == mesure.pid)
            .map_or(0, |(_, total, _, _, _)| *total);
        let avant = precedents
            .iter()
            .find(|(pid, _, _, _, _)| *pid == mesure.pid)
            .map_or(0, |(_, total, _, _, _)| *total);
        mesure.ticks = cumul.saturating_sub(avant);
        let current_map = cumuls
            .iter()
            .find(|(pid, _, _, _, _)| *pid == mesure.pid)
            .map_or([0; MAX_CPUS], |(_, _, map, _, _)| *map);
        let previous_map = precedents
            .iter()
            .find(|(pid, _, _, _, _)| *pid == mesure.pid)
            .map_or([0; MAX_CPUS], |(_, _, map, _, _)| *map);
        for cpu in 0..MAX_CPUS {
            mesure.cpu_map_ns[cpu] = current_map[cpu].saturating_sub(previous_map[cpu]);
        }
        let (_, _, _, current_migrations, current_switches) = cumuls
            .iter().find(|(pid, _, _, _, _)| *pid == mesure.pid)
            .copied().unwrap_or((mesure.pid, 0, [0; MAX_CPUS], 0, 0));
        let (_, _, _, previous_migrations, previous_switches) = precedents
            .iter().find(|(pid, _, _, _, _)| *pid == mesure.pid)
            .copied().unwrap_or((mesure.pid, 0, [0; MAX_CPUS], 0, 0));
        mesure.migrations = current_migrations.saturating_sub(previous_migrations);
        mesure.context_switches = current_switches.saturating_sub(previous_switches);
    }

    {
        // Une passe plus ancienne qui finit apres une plus recente ne la
        // remplace pas : la reference ne recule jamais.
        let mut precedente = MESURE_PRECEDENTE.lock();
        if now >= precedente.ns {
            *precedente = MesurePrecedente { ns: now, cumuls, taches: current_tasks };
        }
    }
    // Vue processus: 100% représente un CPU logique complet; un processus
    // multithread peut donc atteindre N*100%. La topbar conserve séparément
    // sa convention 100%=machine entière.
    (mesures, window)
}

// BOUCHAUD_V13_PROC_STATS_DYNAMIQUES
/// Cumul CPU global expose a la compatibilite Linux. Les valeurs sont des
/// nanosecondes cumulatives ; la couche `/proc` choisit USER_HZ=100 pour les
/// serialiser. Le total avance comme temps mur * nombre de CPU, ce qui rend le
/// ratio utilise par Ladybird coherent meme quand la machine est au repos.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProcCpuCumul {
    pub user_ns: u64,
    pub system_ns: u64,
    pub idle_ns: u64,
    pub online: usize,
    // Instantane de chaque CPU accepte sous son seqlock; NE PAS confondre
    // avec un releve global simultane. (timestamp, user, system).
    per_cpu_samples: [(u64, u64, u64); MAX_CPUS],
}

#[derive(Clone, Debug)]
pub struct ProcProcessusCumul {
    pub pid: u32,
    pub ppid: u32,
    pub nom: String,
    pub etat: u8,
    pub user_ns: u64,
    pub system_ns: u64,
    pub threads: usize,
    /// Threads morts dont le temps est INCLUS dans `user_ns`/`system_ns`.
    /// Voir BOUCHAUD_C69 : les taire ferait reculer le total.
    pub threads_zombies: usize,
    pub vss_octets: u64,
    pub rss_octets: u64,
}

/// Derniers totaux rendus par `proc_cpu_cumul`, pour attraper un recul a
/// l'instant ou il se produit plutot qu'a la relecture.
/// Dernier releve de `/proc/stat`, pour photographier un recul.
///
/// Deux lecteurs concurrents se croisaient sur les deux `swap` : le plus
/// ANCIEN, fini le dernier, se faisait passer pour un recul (`PROC_STAT_RECUL`
/// de 0,5 ms, sonde compta-stress, deux lecteurs de /proc/stat). Un releve
/// plus ancien que le dernier connu (`DERNIER_CUMUL_INSTANT`, `fetch_max`)
/// ne compare ni n'ecrit plus rien. Sans verrou : `proc_cpu_cumul` est
/// appelee sur le chemin de sortie, qui tient deja `process.lifecycle`
/// (`verifie-sondes-sans-verrou.py`). Reste une fenetre etroite entre deux
/// lecteurs presque simultanes ; c'est un diagnostic, la valeur rendue ne
/// depend pas de lui.
// P13_V9_DIAG_ATOMIQUE: les trois champs appartiennent au MEME releve.
// Ancien code: fetch_max(timestamp) puis deux swap independants => faux reculs
// lorsque deux lecteurs concurrents terminent dans un ordre different.
// N'impacte aucune valeur de /proc/stat ni aucun compteur de temps CPU.
// P13_P0_V15_CORE_CAUSAL: compare snapshots of the SAME CPU only when
// their individual sampling timestamps are causally ordered. An SMP8 scan
// is not a simultaneous snapshot of all eight CPU cores.
#[derive(Clone, Copy)]
struct P13RawDiagnostic {
    end_ns: u64,
    user_ns: u64,
    system_ns: u64,
    // (sampled_ns, raw_user_total, raw_system_total) for each CPU.
    per_cpu: [(u64, u64, u64); MAX_CPUS],
}
static DERNIER_CUMUL_DIAG: crate::kernel::sync::SpinLockIrq<P13RawDiagnostic> =
    crate::kernel::sync::SpinLockIrq::new(P13RawDiagnostic {
        end_ns: 0, user_ns: 0, system_ns: 0,
        per_cpu: [(0, 0, 0); MAX_CPUS],
    });

/// Comptabilite CPU d'une tache, lue d'un seul tenant.
///
/// BOUCHAUD_COMPTA_SEQLOCK_V1
struct LectureCompta {
    user_ns: u64,
    noyau_ns: u64,
    /// Tranche en cours, pas encore imputee (0 hors processeur), et son
    /// partage exact entre utilisateur et noyau.
    vivant: u64,
    vivant_user: u64,
    vivant_noyau: u64,
    coeur: i8,
    par_coeur: [u64; MAX_CPUS],
}

/// Lit la comptabilite d'une tache sous sa sequence (`compta_seq`).
///
/// Les champs sont atomiques un a un, pas ensemble : lu au mauvais instant,
/// un curseur ancien et des compteurs deja credites de la tranche comptent
/// cette tranche deux fois (run 37589903681 : `mesure_processus` a pris
/// 35,8 ms pour une fenetre de 33,0 ms, et l'assertion a panique le noyau).
///
/// Protocole (voir `compta_section`) : sequence lue, relue si impaire ; tous
/// les champs ; `fence(Acquire)` ; sequence relue ; la lecture n'est acceptee
/// que si les deux valeurs sont egales et paires. La tranche vive est prise
/// dans le bloc par CPU du coeur de la tache, sous la sequence de ce coeur
/// (frontieres d'appel systeme) ET sous celle de la tache (commutation,
/// repli) : c'est le meme calcul que `account_until`, donc le meme partage
/// utilisateur/noyau que le repli fera.
///
/// La relecture n'est PAS bornee. Une borne rendrait, au bout du compte, la
/// lecture dechiree qu'on cherche a eviter -- et sous KVM l'hote peut
/// suspendre le vCPU ecrivain des millisecondes, bien plus qu'un nombre fixe
/// d'essais. L'attente se termine toujours : les sections masquent les
/// interruptions et ne contiennent aucune attente, et aucun lecteur ne tourne
/// en contexte d'interruption. Une attente anormalement longue est signalee
/// une fois (`[COMPTA] LECTEUR_ATTEND`).
// P13_V14_COHERENT_TASK_CLOCK: scan start is not a valid timestamp for a
// task's CPU sequence sampled later. Keep the caller's window separately.
fn lecture_compta(task: &Task, _scan_start_ns: u64) -> LectureCompta {
    let mut essais = 0u64;
    loop {
        let avant = task.compta_seq.charge();
        if avant & 1 == 0 {
            let curseur = task.last_account_ns.charge();
            let coeur = task.on_cpu.charge();
            let user_ns = task.user_cpu_ns.charge();
            let noyau_ns = task.kernel_cpu_ns.charge();
            let mut par_coeur = [0u64; MAX_CPUS];
            for cpu in 0..MAX_CPUS {
                par_coeur[cpu] = task.cpu_ns[cpu].charge();
            }
            let (mut vivant_user, mut vivant_noyau) = (0u64, 0u64);
            let mut bloc_coherent = true;
            if curseur != 0 && coeur >= 0 && (coeur as usize) < MAX_CPUS {
                let c = coeur as usize;
                let b1 = COMPTA_SEQ_CPU[c].load(Ordering::Acquire);
                let acc_user = COMPTA_USER_NS[c].load(Ordering::Relaxed);
                let acc_noyau = COMPTA_NOYAU_NS[c].load(Ordering::Relaxed);
                let debut = COMPTA_DEBUT_NS[c].load(Ordering::Relaxed);
                let en_noyau = COMPTA_EN_NOYAU[c].load(Ordering::Relaxed);
                // P13_V14_COHERENT_TASK_CLOCK: time is read INSIDE the
                // CPU sequence verified below, as in proc_cpu_cumul().
                let now_cpu = crate::kernel::timer::monotonic_ns();
                core::sync::atomic::fence(Ordering::Acquire);
                let b2 = COMPTA_SEQ_CPU[c].load(Ordering::Relaxed);
                bloc_coherent = b1 & 1 == 0 && b1 == b2;
                let fragment = if debut != 0 { now_cpu.saturating_sub(debut) } else { 0 };
                vivant_user = acc_user.saturating_add(if en_noyau { 0 } else { fragment });
                vivant_noyau = acc_noyau.saturating_add(if en_noyau { fragment } else { 0 });
            }
            core::sync::atomic::fence(Ordering::Acquire);
            if bloc_coherent && task.compta_seq.charge() == avant {
                LECTURES_COMPTA_RELUES.fetch_add(essais.min(1), Ordering::Relaxed);
                return LectureCompta {
                    user_ns,
                    noyau_ns,
                    vivant: vivant_user.saturating_add(vivant_noyau),
                    vivant_user,
                    vivant_noyau,
                    coeur,
                    par_coeur,
                };
            }
        }
        essais += 1;
        if essais == 1 << 24 {
            crate::serial_println!("[COMPTA] LECTEUR_ATTEND tid={} seq={}", task.tid, avant);
        }
        core::hint::spin_loop();
    }
}

/// Lectures qui ont du etre refaites : une section d'ecriture etait en cours.
/// Non nul prouve que la course existe ; c'etait la panique avant le verrou.
static LECTURES_COMPTA_RELUES: AtomicU64 = AtomicU64::new(0);

/// Ce que la somme des taches VIVANTES aurait rendu.
///
/// Gardee pour une seule raison : pouvoir montrer l'ecart avec le compteur
/// cumulatif. Sans les deux cote a cote, « le total ne recule pas » et « le
/// total est juste » se confondent.
/// Ce qu'un recyclage d'emplacement a retire de la somme des vivants.
///
/// Voir `TEMPS_RECYCLE_NS`. Publie a cote du temps mort parce que leur SOMME
/// est ce qui doit expliquer l'ecart ; separes parce que leurs causes le sont.
pub fn proc_temps_recycle_ns() -> u64 {
    TEMPS_RECYCLE_NS.load(Ordering::Relaxed)
}

/// Les compteurs persistants, lus DIRECTEMENT.
///
/// BOUCHAUD_C30_TROIS_VALEURS_INDEPENDANTES
///
/// Le diagnostic publiait `cumulatif` en appelant `proc_cpu_cumul()`. Tant
/// que celui-ci lit les compteurs, les deux coincident -- mais le jour ou
/// quelqu'un le fait revenir a la somme des vivants, `cumulatif` et
/// `somme_vivants` deviennent la MEME valeur et la comparaison qui devait
/// attraper ce retour ne discrimine plus rien. La mesure l'a montre : en
/// reinjectant la regression, l'ecart publie tombait a zero et le banc
/// annoncait tranquillement qu'il ne pouvait pas conclure.
///
/// Cette fonction-ci lit les compteurs et rien d'autre. Les trois valeurs
/// publiees -- ce que `/proc/stat` rend, ce que les compteurs disent, ce que
/// la somme des vivants dirait -- sont alors independantes, et la comparaison
/// reste valide quoi que fasse `proc_cpu_cumul`.
pub fn proc_cpu_compteurs() -> (u64, u64) {
    let mut user_ns = 0u64;
    let mut system_ns = 0u64;
    for cpu in 0..MAX_CPUS {
        user_ns = user_ns.saturating_add(CUMUL_USER_NS[cpu].load(Ordering::Relaxed));
        system_ns = system_ns.saturating_add(CUMUL_NOYAU_NS[cpu].load(Ordering::Relaxed));
    }
    (user_ns, system_ns)
}

/// Lectures de comptabilite refaites parce qu'une section d'ecriture etait
/// en cours (BOUCHAUD_COMPTA_SEQLOCK_V1).
pub fn lectures_compta_relues() -> u64 {
    LECTURES_COMPTA_RELUES.load(Ordering::Relaxed)
}

/// Combien de fois `user + system` a depasse la capacite, et de combien.
pub fn proc_depassements() -> (u64, u64) {
    (
        DEPASSEMENT_CAPACITE.load(Ordering::Relaxed),
        DEPASSEMENT_PIRE_NS.load(Ordering::Relaxed),
    )
}

pub fn proc_cpu_somme_vivants() -> (u64, u64) {
    let now = crate::kernel::timer::monotonic_ns();
    let mut user_ns = 0u64;
    let mut system_ns = 0u64;
    for task in tasks().iter() {
        if task.state == TaskState::Zombie {
            continue;
        }
        let lu = lecture_compta(task, now);
        user_ns = user_ns.saturating_add(lu.user_ns).saturating_add(lu.vivant_user);
        system_ns = system_ns.saturating_add(lu.noyau_ns).saturating_add(lu.vivant_noyau);
    }
    (user_ns, system_ns)
}

/// Ce que les taches EXCLUES de la somme des vivants portent encore.
///
/// BOUCHAUD_C33_L_ECART_INEXPLIQUE
///
/// `proc_cpu_somme_vivants` saute les zombies. Si l'ecart entre le cumulatif
/// et cette somme vient d'elles, il se lit ICI -- et alors `TEMPS_MORT_NS`,
/// qui photographie les compteurs a l'instant du passage a l'etat zombie,
/// sous-compte quelque chose.
///
/// Rend `(somme des zombies, nombre de zombies, nombre de vivantes)`. Les
/// trois ensemble disent si l'ecart est dans la table ou hors d'elle : une
/// somme de zombies proche de l'ecart accuse la photographie ; une somme
/// nulle prouve que le temps perdu n'est plus dans la table du tout.
pub fn proc_cpu_zombies() -> (u64, usize, usize) {
    let mut total = 0u64;
    let mut zombies = 0usize;
    let mut vivantes = 0usize;
    for task in tasks().iter() {
        if task.state == TaskState::Zombie {
            zombies += 1;
            total = total.saturating_add(
                task.user_cpu_ns.charge().saturating_add(task.kernel_cpu_ns.charge()),
            );
        } else {
            vivantes += 1;
        }
    }
    (total, zombies, vivantes)
}

pub fn proc_cpu_cumul() -> ProcCpuCumul {
    // P13_SMP8_SCAN_TIMESTAMP_V7: sample the timestamp inside the per-CPU
    // seqlock read and use scan-end time for global capacity/diagnostic.
    // This avoids assigning post-start committed CPU time to a pre-scan clock.
    let online = smp::schedulable_cpus().max(1).min(MAX_CPUS);

    // BOUCHAUD_C29_PROC_STAT_CUMULATIF
    //
    // Le total venait de la somme des taches VIVANTES. Une tache qui meurt
    // quittait donc la somme en emportant tout ce qu'elle avait consomme --
    // et sur un navigateur, des processus meurent sans cesse : un onglet
    // qu'on ferme, un WebWorker qui finit, un ImageDecoder recycle.
    //
    // Le defaut ne se demontre pas en guettant une baisse du total : la
    // croissance des autres taches la masque, et vingt echantillons
    // consecutifs peuvent rester monotones sans rien prouver. C'est pourquoi
    // `TEMPS_MORT_NS` compte directement ce que cette somme-la perdait.
    //
    // Les compteurs par processeur, eux, sont alimentes au moment ou le temps
    // est impute et rien ne les diminue : ils sont cumulatifs PAR
    // CONSTRUCTION, sans dependre de qui est encore en vie.
    //
    // BOUCHAUD_COMPTA_SEQLOCK_V1 -- cumul ET tranche vive, PAR COEUR, d'un
    // seul tenant.
    //
    // Les cumuls etaient lus d'abord, les tranches vives ensuite en
    // parcourant les taches (C75). Un repli entre les deux sortait une
    // tranche de l'une sans l'avoir encore mise dans l'autre : le total
    // plongeait, puis rattrapait d'un coup -- la sonde compta-stress mesurait
    // 11 a 20 ticks en 15 ms sur 4 coeurs, au-dela de 4 x 15 ms.
    //
    // Le cumul d'un coeur et sa tranche vive (le bloc par CPU) sont
    // complementaires : le repli fait passer exactement l'un dans l'autre, et
    // tout ecrivain de l'un ou de l'autre tient `COMPTA_SEQ_CPU` de ce coeur
    // (sections de tache et frontieres d'appel systeme). Lus sous cette
    // sequence, ils donnent un total exact a l'instant de la lecture. Un coeur
    // inactif a son bloc desarme (`COMPTA_DEBUT_NS` nul) : rien de vif.
    let mut user_ns = 0u64;
    let mut system_ns = 0u64;
    let mut cumul_user_seul = 0u64;
    let mut cumul_sys_seul = 0u64;
    let mut live_user = 0u64;
    let mut live_sys = 0u64;
    let mut pire_live = 0u64;
    let mut pire_coeur = usize::MAX;
    let mut pire_noyau = false;
    // P13_V11_SNAPSHOT_ACCEPTED: copies accepted by each CPU seqlock,
    // never fresh atomic reads after the scan has finished.
    // tuple: (seq, cumul_user, cumul_kernel, pending_user, pending_kernel,
    //         debut, mode_kernel, now_cpu, live_user, live_kernel)
    let mut proof = [(0u64, 0u64, 0u64, 0u64, 0u64,
                      0u64, false, 0u64, 0u64, 0u64); MAX_CPUS];
    let scan_start_v11 = crate::kernel::timer::monotonic_ns();
    let mut causal_cpu = [(0u64, 0u64, 0u64); MAX_CPUS];
    for cpu in 0..MAX_CPUS {
        let (seq_v11, cu, cn, au, an, debut_v11, mode_v11, time_v11, vu, vn) = loop {
            let s1 = COMPTA_SEQ_CPU[cpu].load(Ordering::Acquire);
            if s1 & 1 != 0 {
                core::hint::spin_loop();
                continue;
            }
            let cu = CUMUL_USER_NS[cpu].load(Ordering::Relaxed);
            let cn = CUMUL_NOYAU_NS[cpu].load(Ordering::Relaxed);
            let acc_user = COMPTA_USER_NS[cpu].load(Ordering::Relaxed);
            let acc_noyau = COMPTA_NOYAU_NS[cpu].load(Ordering::Relaxed);
            let debut = COMPTA_DEBUT_NS[cpu].load(Ordering::Relaxed);
            let en_noyau = COMPTA_EN_NOYAU[cpu].load(Ordering::Relaxed);
            // Time belongs to this CPU's coherent reading, not to the
            // beginning of a potentially long SMP8 scan.
            let now_cpu = crate::kernel::timer::monotonic_ns();
            core::sync::atomic::fence(Ordering::Acquire);
            if COMPTA_SEQ_CPU[cpu].load(Ordering::Relaxed) != s1 {
                core::hint::spin_loop();
                continue;
            }
            let fragment = if debut != 0 { now_cpu.saturating_sub(debut) } else { 0 };
            let vu = acc_user.saturating_add(if en_noyau { 0 } else { fragment });
            let vn = acc_noyau.saturating_add(if en_noyau { fragment } else { 0 });
            break (s1, cu, cn, acc_user, acc_noyau, debut, en_noyau, now_cpu, vu, vn);
        };
        proof[cpu] = (seq_v11, cu, cn, au, an, debut_v11,
                      mode_v11, time_v11, vu, vn);
        causal_cpu[cpu] = (time_v11, cu.saturating_add(vu), cn.saturating_add(vn));
        cumul_user_seul = cumul_user_seul.saturating_add(cu);
        cumul_sys_seul = cumul_sys_seul.saturating_add(cn);
        live_user = live_user.saturating_add(vu);
        live_sys = live_sys.saturating_add(vn);
        let vif = vu.saturating_add(vn);
        if vif > pire_live {
            pire_live = vif;
            pire_coeur = cpu;
            pire_noyau = vn > vu;
        }
    }
    user_ns = user_ns.saturating_add(cumul_user_seul).saturating_add(live_user);
    system_ns = system_ns.saturating_add(cumul_sys_seul).saturating_add(live_sys);
    // Pour le diagnostic seulement : qui tient la plus grosse tranche vive.
    let (pire_tid, pire_pid) = if pire_coeur < MAX_CPUS {
        let index = CURRENT[pire_coeur].load(Ordering::Acquire);
        tasks().get(index).map_or((0, 0), |t| (t.tid, t.process.pid))
    } else {
        (0, 0)
    };

    // Snapshot end is later than each per-CPU reading; all capacity
    // checks and published diagnostic timestamps use this endpoint.
    let now = crate::kernel::timer::monotonic_ns();

    // LE RECUL SE PHOTOGRAPHIE AU MOMENT OU IL SE PRODUIT.
    //
    // Le banc `run_proc_stat_monotone.sh` le detecte a la relecture, quand
    // l'etat qui l'expliquait a disparu. Ici, tout est encore la.
    {
        // Comparaison et mise a jour serialisees: la lecture ne peut pas
        // prendre le timestamp d'un echantillon et les valeurs d'un autre.
        let audit = {
            let mut precedent = DERNIER_CUMUL_DIAG.lock();
            if now > precedent.end_ns {
                let overlapping = scan_start_v11 < precedent.end_ns;
                let mut reversed_stamps = 0u64;
                let mut reversed_core_values = 0u64;
                let mut first_core = None;
                for cpu in 0..MAX_CPUS {
                    let (stamp, u, s) = causal_cpu[cpu];
                    let (old_stamp, old_u, old_s) = precedent.per_cpu[cpu];
                    if old_stamp == 0 { continue; }
                    if stamp < old_stamp {
                        reversed_stamps |= 1u64 << cpu;
                    } else if stamp > old_stamp && (u < old_u || s < old_s) {
                        reversed_core_values |= 1u64 << cpu;
                        if first_core.is_none() {
                            first_core = Some((cpu, old_stamp, stamp, old_u, u, old_s, s));
                        }
                    }
                }
                let global_recul = user_ns < precedent.user_ns
                    || system_ns < precedent.system_ns;
                let audit = (global_recul || reversed_core_values != 0).then_some((
                    precedent.user_ns, precedent.system_ns, precedent.end_ns,
                    overlapping, global_recul, reversed_stamps, reversed_core_values,
                    first_core,
                ));
                *precedent = P13RawDiagnostic {
                    end_ns: now, user_ns, system_ns, per_cpu: causal_cpu,
                };
                audit
            } else {
                None
            }
        };
        // Never serialize/print while holding this IRQ-safe diagnostic lock.
        if let Some((avant_user, avant_sys, previous_end, overlapping,
                     global_recul, reversed_stamps, reversed_core_values,
                     first_core)) = audit {
            crate::serial_println!(
                "P13_P0_CORE_AUDIT overlap={} global_recul={} inverted_stamp_mask={:#x} core_recul_mask={:#x} scan_start={} scan_end={}",
                overlapping as u8, global_recul as u8, reversed_stamps,
                reversed_core_values, scan_start_v11, now,
            );
            if let Some((cpu, old_stamp, stamp, old_u, u, old_s, s)) = first_core {
                crate::serial_println!(
                    "P13_P0_CORE_RECUL cpu={} prev_stamp={} stamp={} prev_u={} u={} prev_s={} s={}",
                    cpu, old_stamp, stamp, old_u, u, old_s, s,
                );
            }
            if global_recul {

            // P13_V14_SCAN_CLASS: distinguish overlapping read windows from
            // regressions between causally ordered (non-overlapping) scans.
            // No value, threshold, or original PROC_STAT_RECUL line is hidden.
            crate::serial_println!(
                "P13_V14_SCAN_CLASS overlap={} previous_end={} scan_start={} scan_end={} raw_user={} prev_user={} raw_sys={} prev_sys={}",
                overlapping as u8, previous_end, scan_start_v11, now,
                user_ns, avant_user, system_ns, avant_sys,
            );
            // Report the ACTUAL per-CPU snapshots used in this calculation.
            // Never acquire writer locks or re-read CUMUL_* outside the seq.
            crate::serial_println!(
                "P13_V11_PROOF_BEGIN scan_start={} scan_end={} online={} raw_u={} raw_s={} prev_u={} prev_s={}",
                scan_start_v11, now, online, user_ns, system_ns, avant_user, avant_sys,
            );
            for cpu in 0..MAX_CPUS {
                let (seq, cu, cn, au, an, debut, kernel, sampled, vu, vn) = proof[cpu];
                crate::serial_println!(
                    "P13_V11_PROOF_CPU cpu={} online={} seq={} cumul_u={} cumul_s={} pending_u={} pending_s={} debut={} kernel={} sampled={} live_u={} live_s={} total_u={} total_s={}",
                    cpu, (cpu < online) as u8, seq, cu, cn, au, an, debut, kernel as u8,
                    sampled, vu, vn, cu.saturating_add(vu), cn.saturating_add(vn),
                );
            }
            crate::serial_println!("P13_V11_PROOF_END");
            crate::serial_println!(
                "PROC_STAT_RECUL t_ns={} user_ns={} avant_user_ns={} \
sys_ns={} avant_sys_ns={} cumul_user={} cumul_sys={} live_user={} live_sys={} \
pire_live_ns={} pire_tid={} pire_pid={} pire_noyau={} online={}",
                now, user_ns, avant_user, system_ns, avant_sys,
                cumul_user_seul, cumul_sys_seul, live_user, live_sys,
                pire_live, pire_tid, pire_pid, pire_noyau as u8, online,
            );
            for cpu in 0..online.min(MAX_CPUS) {
                crate::serial_println!(
                    "PROC_STAT_RECUL_CPU cpu={} cumul_user_ns={} cumul_noyau_ns={}",
                    cpu,
                    CUMUL_USER_NS[cpu].load(Ordering::Relaxed),
                    CUMUL_NOYAU_NS[cpu].load(Ordering::Relaxed),
                );
            }
            } // global_recul: raw diagnostic preserved, never clamped.
        }
    }
    let capacite = now.saturating_mul(online as u64);
    let occupe = user_ns.saturating_add(system_ns);
    // LE DEPASSEMENT NE DOIT PAS SE SATURER EN SILENCE.
    //
    // Voir `DEPASSEMENT_CAPACITE`. `saturating_sub` est le bon calcul -- une
    // inactivite negative n'a pas de sens -- mais il est muet : un double
    // comptage ferait passer `user + system` au-dessus du temps ecoule, et
    // `/proc/stat` aurait l'air sain avec `idle=0`.
    //
    // Une petite tolerance est laissee : `now` et les cumuls sont lus a des
    // instants legerement differents, et la tranche en cours est ajoutee
    // apres coup. Un ecart de quelques millisecondes par processeur est un
    // artefact de lecture, pas une faute de comptabilite.
    const TOLERANCE_NS: u64 = 8_000_000;
    let plafond = capacite.saturating_add(TOLERANCE_NS.saturating_mul(online as u64));
    if occupe > plafond {
        DEPASSEMENT_CAPACITE.fetch_add(1, Ordering::Relaxed);
        DEPASSEMENT_PIRE_NS.fetch_max(occupe - capacite, Ordering::Relaxed);
    }
    let idle_ns = capacite.saturating_sub(occupe);
    ProcCpuCumul { user_ns, system_ns, idle_ns, online, per_cpu_samples: causal_cpu }
}


// P13_P0_V16_PER_CPU_PUBLICATION
// Un scan SMP n'est pas une photographie atomique globale : le CPU 7 peut
// etre echantillonne avant CPU 0 dans un autre scan concurrent. Comparer les
// triplets GLOBAUX (V15) faisait ainsi reculer artificiellement l'idle.
//
// Chaque CPU fournit deja (timestamp, user, system) sous SON seqlock. Le
// point publie par CPU est coherent : idle = sampled_ns - (user + system).
// Accepter uniquement un successeur causal et physiquement admissible pour
// CE CPU, puis sommer les derniers points complets acceptes. Ce n'est PAS
// une fusion de maxima par composant. Les samples invalides sont conserves
// dans le journal et restent bloquants pour la qualification P13.
#[derive(Clone, Copy)]
struct P13PubCpu {
    stamp_ns: u64,
    user_ns: u64,
    system_ns: u64,
    idle_ns: u64,
    valid: bool,
}
const P13_PUB_CPU_ZERO: P13PubCpu = P13PubCpu {
    stamp_ns: 0, user_ns: 0, system_ns: 0, idle_ns: 0, valid: false,
};
struct P13PubState {
    per_cpu: [P13PubCpu; MAX_CPUS],
    online: usize,
    anomalies: u64,
}
static P13_PUBLIE_PAR_CPU: crate::kernel::sync::SpinLockIrq<P13PubState> =
    crate::kernel::sync::SpinLockIrq::new(P13PubState {
        per_cpu: [P13_PUB_CPU_ZERO; MAX_CPUS],
        online: 0,
        anomalies: 0,
    });

/// Cumuls par coeur logique `(user_ns, system_ns, idle_ns)`, tels que publies
/// par `proc_cpu_publie` : seulement des points coherents et causaux de CE coeur.
/// Un coeur sans point valide est omis (jamais rempli de zeros inventes).
/// Appeler `proc_cpu_publie` juste avant pour rafraichir les points.
pub fn proc_cpu_par_coeur() -> Vec<(usize, u64, u64, u64)> {
    let state = P13_PUBLIE_PAR_CPU.lock();
    let mut coeurs = Vec::new();
    for (indice, cpu) in state.per_cpu.iter().enumerate().take(state.online) {
        if cpu.valid {
            coeurs.push((indice, cpu.user_ns, cpu.system_ns, cpu.idle_ns));
        }
    }
    coeurs
}

/// Vue /proc/stat construite depuis les derniers triplets entiers et causaux
/// par CPU. La vue brute `proc_cpu_cumul` demeure distincte et instrumentee.
/// Une violation physique n'est JAMAIS requalifiee en succes par ce cache.
pub fn proc_cpu_publie() -> ProcCpuCumul {
    let raw = proc_cpu_cumul();
    // Ne jamais imprimer sous verrou IRQ-safe. Un seul verrou court pour
    // tous les CPU; aucun CPU writer/seqlock n'est acquis ici.
    let (answer, invalid, topology_change) = {
        let mut state = P13_PUBLIE_PAR_CPU.lock();
        let old_online = state.online;
        state.online = raw.online;
        let topology_change = old_online != 0 && old_online != raw.online;
        let mut invalid = [None; MAX_CPUS];
        for cpu in 0..raw.online {
            let (stamp, u, s) = raw.per_cpu_samples[cpu];
            let old = state.per_cpu[cpu];
            // Les deux lectures successives peuvent etre entrelacees. Ne
            // comparer les valeurs que lorsque le timestamp de CE CPU avance.
            let busy = u.checked_add(s);
            let idle = busy.and_then(|v| stamp.checked_sub(v));
            // Un scan perime doit etre ignore, mais jamais si son propre
            // triplet viole deja la capacite physique (preuve conservable).
            if old.valid && stamp <= old.stamp_ns && stamp != 0 && idle.is_some() {
                continue;
            }
            // Raisons : 1 recul user/system, 2 capacite physique depassee,
            // 3 recul idle du meme CPU, 4 horodatage non valide.
            let reason = if stamp == 0 { 4 }
                else if old.valid && (u < old.user_ns || s < old.system_ns) { 1 }
                else if idle.is_none() { 2 }
                else if old.valid && idle.unwrap_or(0) < old.idle_ns { 3 }
                else { 0 };
            if reason != 0 {
                state.anomalies = state.anomalies.saturating_add(1);
                invalid[cpu] = Some((state.anomalies, cpu, reason, stamp, u, s,
                    old.stamp_ns, old.user_ns, old.system_ns, old.idle_ns));
                // Conserver le triplet PRECEDENT coherent de ce coeur.
                // Ce rejet est un signal bloquant, pas une reparation du noyau.
                continue;
            }
            state.per_cpu[cpu] = P13PubCpu {
                stamp_ns: stamp, user_ns: u, system_ns: s,
                idle_ns: idle.unwrap_or(0), valid: true,
            };
        }
        let mut u_total = 0u64;
        let mut s_total = 0u64;
        let mut i_total = 0u64;
        // Conserver les contributions des CPU anciennement en ligne. Les
        // transitions hotplug ne sont PAS qualifiees (marqueur explicite).
        for cpu in state.per_cpu.iter() {
            if cpu.valid {
                u_total = u_total.saturating_add(cpu.user_ns);
                s_total = s_total.saturating_add(cpu.system_ns);
                i_total = i_total.saturating_add(cpu.idle_ns);
            }
        }
        let answer = ProcCpuCumul {
            user_ns: u_total, system_ns: s_total, idle_ns: i_total,
            online: raw.online, per_cpu_samples: raw.per_cpu_samples,
        };
        (answer, invalid, topology_change)
    };
    if topology_change {
        crate::serial_println!(
            "P13_P16_TOPOLOGY_UNQUALIFIED online={} (physical idle across hotplug not qualified)",
            raw.online,
        );
    }
    for issue in invalid.iter().flatten() {
        let &(n, cpu, reason, stamp, u, s, prev_stamp, prev_u, prev_s, prev_idle) = issue;
        crate::serial_println!(
            "P13_P16_CORE_INVALID n={} cpu={} reason={} stamp={} u={} s={} prev_stamp={} prev_u={} prev_s={} prev_idle={} raw_global_u={} raw_global_s={} raw_global_idle={}",
            n, cpu, reason, stamp, u, s, prev_stamp, prev_u, prev_s,
            prev_idle, raw.user_ns, raw.system_ns, raw.idle_ns,
        );
    }
    answer
}


pub fn proc_processus_cumul(pid: u32) -> Option<ProcProcessusCumul> {
    let now = crate::kernel::timer::monotonic_ns();
    let mut user_ns = 0u64;
    let mut system_ns = 0u64;
    let mut threads = 0usize;
    // Threads morts dont le temps est compte : publie pour que le lecteur
    // sache si le total en contient, plutot que de le deviner.
    let mut zombies = 0usize;
    let mut executable = false;
    let mut processus: Option<Arc<Process>> = None;

    // BOUCHAUD_C69_UN_TOTAL_PAR_PROCESSUS_NE_DOIT_PAS_RECULER
    //
    // Cette boucle SAUTAIT les threads zombies. Le total rendu perdait donc
    // le temps d'un thread des sa mort, alors que le processus, lui, vivait
    // toujours -- et un compteur cumulatif qui recule n'est pas un compteur.
    //
    // Observe au run 35948934416, deux releves du MEME processus :
    //
    //     t=337938 pid=17 WebWorker  user_ms=2722 sys_ms=3113
    //     t=342990 pid=17 WebWorker  user_ms= 262 sys_ms=8302
    //
    // Deux mille quatre cent soixante millisecondes de temps utilisateur
    // disparues entre deux echantillons, parce qu'un thread etait mort entre
    // les deux. La lecture « ce processus ne calcule presque pas » devenait
    // alors une consequence de la comptabilite, pas une mesure.
    //
    // Un thread zombie d'un processus vivant porte des compteurs DEFINITIFS :
    // sa tranche a ete repliee par `account_slice_end` a sa derniere
    // commutation. Les compter est juste. `lecture_compta` rend deja zero pour
    // une tache hors processeur, donc aucune tranche en vol n'est ajoutee
    // deux fois.
    //
    // Un emplacement RECYCLE ecrase l'incarnation precedente : ses compteurs
    // sont verses avant a `Process::temps_recycle` (BOUCHAUD_COMPTA_SEQLOCK_V1),
    // ajoute ci-dessous. Le total par processus ne perd donc plus rien.
    for task in tasks().iter() {
        if task.process.pid != pid {
            continue;
        }
        if processus.is_none() {
            processus = Some(Arc::clone(&task.process));
            // Les fils deja recycles, lus sous le MEME garde de registre que
            // le parcours : aucun recyclage ne peut s'intercaler.
            user_ns = user_ns.saturating_add(task.process.temps_recycle.user_ns.load(Ordering::Relaxed));
            system_ns = system_ns.saturating_add(task.process.temps_recycle.noyau_ns.load(Ordering::Relaxed));
        }
        if task.state == TaskState::Zombie {
            zombies += 1;
            // Une tache qui vient de passer `Zombie` d'elle-meme est encore
            // sur son coeur, sa derniere tranche pas repliee
            // (`meurt_soi_meme`) : lue brute, le total plongeait puis
            // rattrapait au repli (sonde compta-stress : 7 ticks en 8 ms pour
            // un processus de 4 fils). La lecture sous sequence ajoute cette
            // tranche tant qu'elle est vive.
            let lu = lecture_compta(task, now);
            user_ns = user_ns.saturating_add(lu.user_ns).saturating_add(lu.vivant_user);
            system_ns = system_ns.saturating_add(lu.noyau_ns).saturating_add(lu.vivant_noyau);
            continue;
        }
        threads += 1;
        executable |= task.state == TaskState::Ready || task.on_cpu >= 0;
        // BOUCHAUD_COMPTA_SEQLOCK_V1 : meme lecture d'un seul tenant.
        let lu = lecture_compta(task, now);
        user_ns = user_ns.saturating_add(lu.user_ns).saturating_add(lu.vivant_user);
        system_ns = system_ns.saturating_add(lu.noyau_ns).saturating_add(lu.vivant_noyau);
    }

    let processus = processus?;
    let usage = crate::kernel::resource::memory_usage(&processus);
    // BOUCHAUD_V13_2_PROC_METADATA_LIFETIME
    //
    // Ne pas laisser le garde `metadata` naitre dans le dernier champ de
    // l'expression `Some(...)`: Rust prolonge alors le temporaire jusqu'a la
    // fin du bloc et le garde peut etre detruit apres `processus`. Extraire le
    // nom dans un bloc force la liberation du verrou avant la construction du
    // resultat.
    let ppid = processus.parent;
    let nom = {
        let metadata = processus.metadata.lock();
        metadata.name.clone()
    };
    Some(ProcProcessusCumul {
        pid,
        ppid,
        nom,
        etat: if executable { b'R' } else { b'S' },
        user_ns,
        system_ns,
        threads,
        threads_zombies: zombies,
        vss_octets: usage.vss,
        rss_octets: usage.rss,
    })
}

/// Signale qu'une commutation est souhaitable au prochain point sur.
pub fn set_need_resched() {
    NEED_RESCHED[local_cpu()].store(true, Ordering::Release);
}

pub fn take_need_resched() -> bool {
    NEED_RESCHED[local_cpu()].swap(false, Ordering::AcqRel)
}

pub fn request_deferred_preempt() {
    DEFERRED_PREEMPTIONS.fetch_add(1, Ordering::Relaxed);
    set_need_resched();
}

pub fn current_is_kernel_task() -> bool {
    CURRENT_IS_KERNEL[local_cpu()].load(Ordering::Acquire)
}

pub fn note_wm_heartbeat() {
    WM_HEARTBEAT_TICK.store(crate::kernel::timer::ticks(), Ordering::Relaxed);
    WM_WATCHDOG_ARMED.store(true, Ordering::Release);
}

/// Tick du dernier battement du bureau. Deuxieme reponse de la chaine de
/// diagnostic : le noyau vit-il, et le fil du bureau vit-il ?
pub fn wm_heartbeat() -> u64 {
    WM_HEARTBEAT_TICK.load(Ordering::Relaxed)
}

pub fn watchdog_from_timer() {
    if !WM_WATCHDOG_ARMED.load(Ordering::Acquire) { return; }
    let now = crate::kernel::timer::ticks();
    let heartbeat = WM_HEARTBEAT_TICK.load(Ordering::Relaxed);
    let last_warning = WM_LAST_WARNING_TICK.load(Ordering::Relaxed);
    let silence = now.wrapping_sub(heartbeat);
    let seuil = 2 * crate::kernel::timer::TICKS_PER_SECOND;
    // V14: keep the 2 s detection threshold, but serialise at most one warning
    // every 10 s. Under TCG, printing diagnostics is itself emulated I/O.
    let periode_rapport = 10 * crate::kernel::timer::TICKS_PER_SECOND;
    if silence >= seuil && now.wrapping_sub(last_warning) >= periode_rapport {
        WM_LAST_WARNING_TICK.store(now, Ordering::Relaxed);
        crate::serial_println!(
            "[sched-watchdog] desktop sans heartbeat depuis {} ms ; switches={} irq-preempt={} deferred={} online={}",
            silence.saturating_mul(1000) / crate::kernel::timer::TICKS_PER_SECOND,
            CONTEXT_SWITCHES.load(Ordering::Relaxed),
            IRQ_PREEMPTIONS.load(Ordering::Relaxed),
            DEFERRED_PREEMPTIONS.load(Ordering::Relaxed),
            smp::schedulable_cpus(),
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct OrdonnanceurStats {
    pub switches: u64,
    pub irq_preemptions: u64,
    pub deferred_preemptions: u64,
    pub transitions: u64,
    pub transitions_refusees: u64,
    pub wm_age_ms: u64,
    pub ready: usize,
    pub live: usize,
}

pub fn diagnostic_ordonnanceur() -> OrdonnanceurStats {
    let now = crate::kernel::timer::ticks();
    let heartbeat = WM_HEARTBEAT_TICK.load(Ordering::Relaxed);
    OrdonnanceurStats {
        switches: CONTEXT_SWITCHES.load(Ordering::Relaxed),
        irq_preemptions: IRQ_PREEMPTIONS.load(Ordering::Relaxed),
        deferred_preemptions: DEFERRED_PREEMPTIONS.load(Ordering::Relaxed),
        transitions: TRANSITIONS_ORDONNANCEUR.load(Ordering::Relaxed),
        transitions_refusees: TRANSITIONS_ORDONNANCEUR_REFUSEES.load(Ordering::Relaxed),
        wm_age_ms: now.saturating_sub(heartbeat).saturating_mul(1000)
            / crate::kernel::timer::TICKS_PER_SECOND,
        ready: ready_count(),
        live: live_count(),
    }
}


/// L'etat des runqueues per-CPU du chantier 2.
///
/// `interactives`/`normales` sont les deux BANDES : c'est la mesure directe de
/// ce que la file precedente ne pouvait pas exprimer. `doublons` compte les
/// mises en file deduupliquees sans parcourir la file -- l'operation qui etait
/// un `contains()` lineaire --, et `anti_famine` les tours rendus a la bande
/// normale, donc la preuve que la priorite n'est pas une famine.
fn log_files_execution() {
    let online = smp::schedulable_cpus().min(MAX_CPUS);
    for cpu in 0..online {
        let Some(id) = crate::arch::x86_64::cpu_local::CpuId::from_index(cpu) else { continue };
        let c = crate::arch::x86_64::cpu_local::local(id).compteurs_file();
        crate::kernel::dmesg::log_fmt(format_args!(
            "[SCHED-NG-FILE] cpu={} interactives={} normales={} enfilees={} doublons={} defilees={} volees={} anti_famine={}",
            cpu, c.interactives, c.normales, c.enfilees, c.doublons,
            c.defilees, c.volees, c.anti_famine,
        ));
    }
}
