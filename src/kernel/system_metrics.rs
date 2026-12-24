//! Shared, rate-limited system snapshots for user space and the desktop.

use crate::kernel::{sync::SpinLock, task, timer};
use alloc::{format, vec::Vec};
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub(crate) const PROC_PATH: &str = "/proc/bouchaud/metrics";
/// Les memes mesures, et leurs unites, pour un programme (`json`).
pub(crate) const PROC_JSON: &str = "/proc/bouchaud/metrics.json";

const PERIOD_NS: u64 = 1_000_000_000;
const SERIAL_PERIOD_NS: u64 = 5_000_000_000;
const PAGE_BYTES: u64 = 4096;

#[derive(Clone, Copy, Default)]
pub(crate) struct Sample {
    pub time_ns: u64,
    pub cpu_online: usize,
    pub cpu_user_ns: u64,
    pub cpu_system_ns: u64,
    pub cpu_idle_ns: u64,
    pub cpu_busy_pct: Option<u64>,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub ata_present: bool,
    pub ata_read_bytes: u64,
    pub ata_read_ops: u64,
    pub ata_read_ns: u64,
    pub ata_read_max_ns: u64,
    pub ata_read_bytes_per_sec: Option<u64>,
    pub nvme_read_bytes: u64,
    pub nvme_write_bytes: u64,
    pub nvme_read_bytes_per_sec: Option<u64>,
    pub nvme_write_bytes_per_sec: Option<u64>,
    pub persist_payload_bytes: u64,
    pub persist_payload_bytes_per_sec: Option<u64>,
    pub persist_commits: u64,
    pub persist_barriers: u64,
    pub persist_barriers_unavailable: u64,
    pub persist_available: bool,
    pub desktop_backend: &'static str,
    pub barrier_ns: u64,
    pub barrier_max_ns: u64,
    pub scheduler_wait_max_ns: u64,
    pub desktop_frames: u64,
    pub desktop_present_buckets_us: [Option<u64>; 3],
    pub nvme_present: bool,
    pub nvme_reads: u64,
    pub nvme_writes: u64,
    pub nvme_flushes: u64,
    pub virtio_presents: u64,
    pub virtio_errors: u64,
    pub virtio_present_ns: u64,
    pub virtio_present_us: Option<u64>,
    pub virgl_ready: bool,
    pub virgl_frames: u64,
    pub virgl_uploaded_pixels: u64,
    pub gpu_name: Option<&'static str>,
    pub gpu: Option<crate::drivers::amd::telemetrie::Mesures>,
    /// Memoire graphique des applications : prise, totale ; et leurs programmes.
    pub gpu_memory: Option<(u64, u64)>,
    pub gpu_clients: Option<u64>,
    pub gpu_jobs: u64,
    pub gpu_faults: u64,
    pub gpu_jobs_per_sec: Option<u64>,
    pub cpu_mhz: Option<(u64, u64)>,
    pub display_millihz: Option<u64>,
    pub display_missed: u64,
    pub desktop_fps: Option<u64>,
    pub net_present: bool,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub net_rx_bytes_per_sec: Option<u64>,
    pub net_tx_bytes_per_sec: Option<u64>,
}

static LAST: SpinLock<Option<Sample>> = SpinLock::new(None);
static REFRESHING: AtomicBool = AtomicBool::new(false);

fn collect(time_ns: u64, old: Option<Sample>) -> Sample {
    let cpu = task::proc_cpu_publie();
    let (used, total) = crate::kernel::vmm::frame_stats_relaxed();
    let (ata_read_ops, ata_read_bytes, ata_read_ns, ata_read_max_ns) =
        crate::fs::backing::disk_read_timing();
    let (nvme_reads, nvme_writes, nvme_flushes, _, _) = crate::drivers::nvme::stats();
    let (virtio_presents, virtio_errors, _, virtio_present_ns) =
        crate::drivers::virtio_gpu::compteurs();
    let (virgl_frames, _, _, virgl_uploaded_pixels, _, _, virgl_ready) =
        crate::drivers::virtio_gpu::compteurs_composition_gpu();
    let (nvme_read_bytes, nvme_write_bytes) = crate::drivers::nvme::octets_transferes();
    let (persist_payload_bytes, persist_commits, persist_available) = crate::fs::persistance::write_stats();
    let (persist_barriers, persist_barriers_unavailable) = crate::fs::persistance::volume_statistiques();
    let (barrier_ns, barrier_max_ns) = crate::fs::persistance::barrier_timing();
    let (_, scheduler_wait_max_ns, _) = task::compteurs_veille();
    let (desktop_frames, desktop_present_buckets_us) = crate::gui::composition::presentation_stats();
    let ouverte = crate::drivers::amd::clients::ouvert();
    let (travaux, fautes) = crate::drivers::amd::clients::cumuls();
    let (libre, total_gpu) = crate::drivers::amd::clients::place();
    // Carte reseau : octets cumules depuis le releve en LECTURE SEULE du pilote
    // (`releve` ne touche a aucun registre d'etat). Un `chip_cmd` nul est une
    // carte non initialisee : `releve` rend alors un releve vide, pas des
    // compteurs a zero -- on declare la carte absente plutot que de mesurer 0.
    let net = {
        let r = crate::drivers::rtl8168::releve();
        (r.chip_cmd != 0).then_some((r.rx_octets, r.tx_octets))
    };
    let mut new = Sample {
        time_ns,
        gpu_name: crate::drivers::amd::telemetrie::nom(),
        gpu: crate::drivers::amd::telemetrie::courantes(),
        gpu_memory: ouverte.then(|| (total_gpu.saturating_sub(libre), total_gpu)),
        gpu_clients: ouverte.then(|| u64::from(crate::drivers::amd::clients::clients())),
        gpu_jobs: travaux,
        gpu_faults: u64::from(fautes),
        cpu_mhz: crate::arch::x86_64::frequence::mhz(),
        display_millihz: Some(u64::from(crate::drivers::dcn_mode::mesure_mhz())).filter(|m| *m != 0),
        display_missed: crate::gui::mesures_sortie::reference::cumul().1,
        net_present: net.is_some(),
        net_rx_bytes: net.map_or(0, |n| n.0),
        net_tx_bytes: net.map_or(0, |n| n.1),
        cpu_online: cpu.online,
        cpu_user_ns: cpu.user_ns,
        cpu_system_ns: cpu.system_ns,
        cpu_idle_ns: cpu.idle_ns,
        ram_used_bytes: used.min(total) * PAGE_BYTES,
        ram_total_bytes: total * PAGE_BYTES,
        ata_present: {
            use crate::drivers::ata::{self, Drive};
            ata::present(Drive::Master) || ata::present(Drive::Slave)
        },
        ata_read_ops,
        ata_read_bytes,
        ata_read_ns,
        ata_read_max_ns,
        nvme_read_bytes,
        nvme_write_bytes,
        persist_payload_bytes,
        persist_commits,
        persist_barriers,
        persist_barriers_unavailable,
        persist_available,
        desktop_backend: crate::gui::composition::presentation_backend(),
        barrier_ns,
        barrier_max_ns,
        scheduler_wait_max_ns,
        desktop_frames,
        desktop_present_buckets_us,
        nvme_present: crate::drivers::nvme::present(),
        nvme_reads,
        nvme_writes,
        nvme_flushes,
        virtio_presents,
        virtio_errors,
        virtio_present_ns,
        virgl_ready,
        virgl_frames,
        virgl_uploaded_pixels,
        ..Sample::default()
    };
    if let Some(old) = old {
        if old.cpu_online == new.cpu_online {
            new.cpu_busy_pct = (|| {
                let user = new.cpu_user_ns.checked_sub(old.cpu_user_ns)?;
                let system = new.cpu_system_ns.checked_sub(old.cpu_system_ns)?;
                let idle = new.cpu_idle_ns.checked_sub(old.cpu_idle_ns)?;
                let busy = user.saturating_add(system);
                busy.saturating_mul(100).checked_div(busy.saturating_add(idle))
            })();
        }
        let rate = |new: u64, old_value: u64| {
            new.checked_sub(old_value)?
                .saturating_mul(PERIOD_NS).checked_div(time_ns.saturating_sub(old.time_ns))
        };
        new.desktop_fps = rate(new.desktop_frames, old.desktop_frames);
        new.gpu_jobs_per_sec = ouverte.then(|| rate(new.gpu_jobs, old.gpu_jobs)).flatten();
        if old.ata_present && new.ata_present {
            new.ata_read_bytes_per_sec = rate(new.ata_read_bytes, old.ata_read_bytes);
        }
        if old.nvme_present && new.nvme_present {
            new.nvme_read_bytes_per_sec = rate(new.nvme_read_bytes, old.nvme_read_bytes);
            new.nvme_write_bytes_per_sec = rate(new.nvme_write_bytes, old.nvme_write_bytes);
        }
        if old.net_present && new.net_present {
            new.net_rx_bytes_per_sec = rate(new.net_rx_bytes, old.net_rx_bytes);
            new.net_tx_bytes_per_sec = rate(new.net_tx_bytes, old.net_tx_bytes);
        }
        if old.persist_available && new.persist_available {
            new.persist_payload_bytes_per_sec = rate(new.persist_payload_bytes, old.persist_payload_bytes);
        }
        new.virtio_present_us = (|| {
            let frames = new.virtio_presents.checked_sub(old.virtio_presents)?;
            let ns = new.virtio_present_ns.checked_sub(old.virtio_present_ns)?;
            Some(ns.checked_div(frames)? / 1000)
        })();
    }
    new
}

/// None is possible only when the first refresh is already running elsewhere.
pub(crate) fn current() -> Option<Sample> {
    let time_ns = timer::monotonic_ns();
    let old = *LAST.lock();
    if old.is_some_and(|s| time_ns.saturating_sub(s.time_ns) < PERIOD_NS) {
        return old;
    }
    if REFRESHING.swap(true, Ordering::Acquire) {
        return old;
    }
    // A different caller may have finished a refresh before we acquired it.
    let old = *LAST.lock();
    if old.is_some_and(|s| time_ns.saturating_sub(s.time_ns) < PERIOD_NS) {
        REFRESHING.store(false, Ordering::Release);
        return old;
    }
    let sample = collect(time_ns, old);
    *LAST.lock() = Some(sample);
    REFRESHING.store(false, Ordering::Release);
    Some(sample)
}

pub(crate) fn value(value: Option<u64>) -> alloc::string::String {
    value.map_or_else(|| "N/A".into(), |n| format!("{n}"))
}

pub(crate) fn proc_snapshot() -> Vec<u8> {
    let Some(s) = current() else {
        return b"SYSTEM_METRICS version=1 state=refreshing\n".to_vec();
    };
    records(s, true).into_bytes()
}

pub(crate) struct Available(pub Option<u64>);

impl fmt::Display for Available {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(value) => value.fmt(f),
            None => f.write_str("N/A"),
        }
    }
}

impl Sample {
    pub(crate) fn ram_used_pct(self) -> Option<u64> {
        self.ram_used_bytes.saturating_mul(100).checked_div(self.ram_total_bytes)
    }
}

fn records(s: Sample, scheduler: bool) -> alloc::string::String {
    use core::fmt::Write;
    let mut out = format!(
        "SYSTEM_METRICS version=1 monotonic_ns={} cpu_online={} cpu_busy_pct={} cpu_user_ns={} cpu_system_ns={} cpu_idle_ns={} ram_used_bytes={} ram_free_bytes={} ram_total_bytes={} ram_used_pct={}\n\
         DISK_METRICS monotonic_ns={} ata_present={} ata_backing_read_ops={} ata_backing_read_bytes={} ata_backing_read_ns={} ata_backing_read_max_ns={} ata_backing_read_bytes_per_sec={} nvme_present={} nvme_reads={} nvme_writes={} nvme_flushes={} persist_barrier_ns={} persist_barrier_max_ns={} nvme_read_bytes_per_sec={} nvme_write_bytes_per_sec={} persist_payload_bytes_per_sec={} persist_commits={} persist_barriers={} persist_barriers_unavailable={}\n\
         GPU_METRICS monotonic_ns={} desktop_backend={} vulkan_render=N/A utilization_pct={} virgl_ready={} virgl_frames={} virgl_uploaded_pixels={} virtio_presents={} virtio_errors={} virtio_present_ns={} virtio_present_mean_us={} desktop_frames={} desktop_present_p50_bucket_us={} desktop_present_p95_bucket_us={} desktop_present_p99_bucket_us={}\n\
         NET_METRICS monotonic_ns={} nic_present={} rx_bytes={} tx_bytes={} rx_bytes_per_sec={} tx_bytes_per_sec={}\n",
        s.time_ns, s.cpu_online, value(s.cpu_busy_pct), s.cpu_user_ns, s.cpu_system_ns,
        s.cpu_idle_ns, s.ram_used_bytes, s.ram_total_bytes - s.ram_used_bytes, s.ram_total_bytes, Available(s.ram_used_pct()),
        s.time_ns, u8::from(s.ata_present), s.ata_read_ops, s.ata_read_bytes, s.ata_read_ns, s.ata_read_max_ns,
        value(s.ata_read_bytes_per_sec), u8::from(s.nvme_present), s.nvme_reads, s.nvme_writes,
        s.nvme_flushes, s.barrier_ns, s.barrier_max_ns,
        Available(s.nvme_read_bytes_per_sec), Available(s.nvme_write_bytes_per_sec),
        Available(s.persist_payload_bytes_per_sec), Available(s.persist_available.then_some(s.persist_commits)),
        Available(s.persist_available.then_some(s.persist_barriers)), Available(s.persist_available.then_some(s.persist_barriers_unavailable)),
        s.time_ns, s.desktop_backend, Available(s.gpu.map(|g| u64::from(g.occupation_pct))), u8::from(s.virgl_ready), s.virgl_frames, s.virgl_uploaded_pixels,
        s.virtio_presents, s.virtio_errors, s.virtio_present_ns, value(s.virtio_present_us), s.desktop_frames,
        value(s.desktop_present_buckets_us[0]), value(s.desktop_present_buckets_us[1]),
        value(s.desktop_present_buckets_us[2]),
        s.time_ns, u8::from(s.net_present), Available(s.net_present.then_some(s.net_rx_bytes)),
        Available(s.net_present.then_some(s.net_tx_bytes)),
        Available(s.net_rx_bytes_per_sec), Available(s.net_tx_bytes_per_sec),
    );
    let g = |f: fn(crate::drivers::amd::telemetrie::Mesures) -> u16| Available(s.gpu.map(|m| u64::from(f(m))));
    let _ = writeln!(out, "GPU_DEVICE monotonic_ns={} clock_mhz={} memory_clock_mhz={} video_pct={} temperature_c={} package_c={} package_power_w={} power_limit_w={} voltage_mv={} throttle_bits={} memory_used_bytes={} memory_total_bytes={} clients={} jobs={} jobs_per_sec={} faults={} display_millihz={} display_missed={} desktop_fps={} name={}",
        s.time_ns, g(|m| m.mhz), g(|m| m.memoire_mhz), g(|m| m.video_pct), g(|m| m.temperature_c), g(|m| m.puce_c), g(|m| m.puissance_w), g(|m| m.limite_w),
        g(|m| m.tension_mv), g(|m| m.bride), Available(s.gpu_memory.map(|m| m.0)), Available(s.gpu_memory.map(|m| m.1)), Available(s.gpu_clients),
        s.gpu_jobs, Available(s.gpu_jobs_per_sec), s.gpu_faults, Available(s.display_millihz), s.display_missed, Available(s.desktop_fps), s.gpu_name.unwrap_or("N/A"));
    let _ = writeln!(out, "CPU_DEVICE monotonic_ns={} max_mhz={} mean_mhz={} temperature_c={}", s.time_ns,
        Available(s.cpu_mhz.map(|m| m.0)), Available(s.cpu_mhz.map(|m| m.1)), g(|m| m.coeur_c));
    if scheduler {
        let _ = writeln!(out, "SCHED_METRICS max_observed_runnable_wait_ns={}", s.scheduler_wait_max_ns);
    }
    out
}

/// Un objet JSON par ouverture : ce qu'un programme, ou une intelligence qui
/// surveille la machine, a besoin de lire. `null` : non mesure, jamais zero.
pub(crate) fn json() -> Vec<u8> {
    use core::fmt::Write;
    struct N(Option<u64>);
    impl fmt::Display for N {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { match self.0 { Some(v) => v.fmt(f), None => f.write_str("null") } }
    }
    let Some(s) = current() else { return b"{\"schema\":\"bouchaud.metrics/1\",\"etat\":\"en_cours\"}\n".to_vec() };
    let g = |f: fn(crate::drivers::amd::telemetrie::Mesures) -> u16| N(s.gpu.map(|m| u64::from(f(m))));
    let mut o = alloc::string::String::new();
    let _ = write!(o, "{{\"schema\":\"bouchaud.metrics/1\",\"t_ns\":{},\"commit\":\"{}\"", s.time_ns, crate::kernel::blackbox::BUILD_COMMIT);
    let _ = write!(o, ",\"cpu\":{{\"coeurs\":{},\"occupation_pct\":{},\"max_mhz\":{},\"moyenne_mhz\":{},\"temperature_c\":{},\"attente_max_ns\":{}}}",
        s.cpu_online, N(s.cpu_busy_pct), N(s.cpu_mhz.map(|m| m.0)), N(s.cpu_mhz.map(|m| m.1)), g(|m| m.coeur_c), s.scheduler_wait_max_ns);
    let _ = write!(o, ",\"memoire\":{{\"utilisee_octets\":{},\"totale_octets\":{}}}", s.ram_used_bytes, s.ram_total_bytes);
    let _ = write!(o, ",\"gpu\":{{\"nom\":");
    let _ = match s.gpu_name { Some(n) => write!(o, "\"{n}\""), None => write!(o, "null") };
    let _ = write!(o, ",\"occupation_pct\":{},\"video_pct\":{},\"mhz\":{},\"memoire_mhz\":{},\"temperature_c\":{},\"tension_mv\":{},\"memoire_utilisee_octets\":{},\"memoire_totale_octets\":{},\"programmes\":{},\"travaux\":{},\"travaux_par_s\":{},\"fautes\":{}}}",
        g(|m| m.occupation_pct), g(|m| m.video_pct), g(|m| m.mhz), g(|m| m.memoire_mhz), g(|m| m.temperature_c), g(|m| m.tension_mv),
        N(s.gpu_memory.map(|m| m.0)), N(s.gpu_memory.map(|m| m.1)), N(s.gpu_clients), s.gpu_jobs, N(s.gpu_jobs_per_sec), s.gpu_faults);
    let _ = write!(o, ",\"puce\":{{\"puissance_w\":{},\"limite_w\":{},\"temperature_c\":{},\"bride\":{}}}", g(|m| m.puissance_w), g(|m| m.limite_w), g(|m| m.puce_c), g(|m| m.bride));
    let _ = write!(o, ",\"ecran\":{{\"millihz\":{},\"images_par_s\":{},\"images\":{},\"creneaux_manques\":{},\"composition\":\"{}\",\"presentation_p95_us\":{}}}",
        N(s.display_millihz), N(s.desktop_fps), s.desktop_frames, s.display_missed, s.desktop_backend, N(s.desktop_present_buckets_us[1]));
    let _ = write!(o, ",\"disque\":{{\"nvme\":{},\"lecture_octets_par_s\":{},\"ecriture_octets_par_s\":{}}}", s.nvme_present, N(s.nvme_read_bytes_per_sec), N(s.nvme_write_bytes_per_sec));
    let _ = writeln!(o, ",\"reseau\":{{\"carte\":{},\"recu_octets_par_s\":{},\"emis_octets_par_s\":{}}}}}", s.net_present, N(s.net_rx_bytes_per_sec), N(s.net_tx_bytes_per_sec));
    o.into_bytes()
}

static SERIAL_SAMPLE_NS: AtomicU64 = AtomicU64::new(0);
static SERIAL_LOG_NS: AtomicU64 = AtomicU64::new(0);

/// Called by services-metrics in task context. The serial prefix only reads
/// the already formatted snapshot, including during early boot and panics.
pub(crate) fn publish_serial() {
    let now = timer::monotonic_ns();
    let last = SERIAL_SAMPLE_NS.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < PERIOD_NS {
        return;
    }
    let Some(sample) = current() else { return };
    SERIAL_SAMPLE_NS.store(now, Ordering::Relaxed);
    crate::kernel::journal::publish_metrics(sample);
    let last_log = SERIAL_LOG_NS.load(Ordering::Relaxed);
    if last_log == 0 || now.saturating_sub(last_log) >= SERIAL_PERIOD_NS {
        SERIAL_LOG_NS.store(now, Ordering::Relaxed);
        for line in records(sample, false).lines() {
            crate::serial_println!("{}", line);
        }
        if let Some(ligne) = crate::arch::x86_64::frequence::ligne() {
            crate::serial_println!("{}", ligne);
        }
    }
}
