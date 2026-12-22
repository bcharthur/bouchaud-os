//! Echantillonnage passif du chemin local et de la sortie distante.
//! Compteurs cumulés OSI, sans adresse ou contenu. Aucune attente du vblank.
use crate::{
    drivers::{dcn_cadence as dcn, dcn_edid, e1000, gfx},
    kernel::{sync::SpinLock, timer},
    net::{
        self,
        tableau::{Mesure::*, RX, TX},
    },
};
#[derive(Clone, Copy)]
struct Photo {
    ns: u64,
    trames: u64,
    images: u32,
    pixels: u64,
    copie: u64,
    vue: u64,
    utiles: u64,
}
static DERNIERE: SpinLock<Option<Photo>> = SpinLock::new(None);
pub fn journal(n: u64, periode: u64, p95_us: u64, pertes: u64) {
    let Some(images) = dcn::compteur() else {
        return;
    };
    let ns = timer::monotonic_ns();
    crate::gui::frame_clock::journal_dcn(ns/1_000_000);
    let (copie, vue) = gfx::temps_sorties_ns();
    let pixels = gfx::trace_present().2;
    let utiles = crate::gui::frame_clock::snapshot().frames_useful;
    let photo = Photo {
        ns,
        trames: n,
        images,
        pixels,
        copie,
        vue,
        utiles,
    };
    let ancien = DERNIERE.lock().replace(photo);
    let Some(a) = ancien else { return };
    let dt = ns.saturating_sub(a.ns);
    if dt == 0 || n <= a.trames {
        return;
    }
    let nb = n - a.trames;
    let otg = images.wrapping_sub(a.images) & dcn::MASQUE_COMPTEUR;
    let mhz = |n: u64| (n as u128 * 1_000_000_000_000 / dt as u128) as u64;
    let octets = pixels.saturating_sub(a.pixels) * 4;
    let present = copie.saturating_sub(a.copie);
    let distant = vue.saturating_sub(a.vue);
    let (utilise, total) = crate::kernel::vmm::frame_stats_relaxed();
    let max = dcn_edid::max_1080_mhz();
    let actif = dcn::frequence_mhz_mesuree().unwrap_or(0);
    crate::serial_println!("BOUCHAUD_SORTIE t_ms={} dt_us={} edid_max_1080_millihz={} otg_demarrage_millihz={} images_otg={} trames={} utiles={} rendu_millihz={} p95_us={} creneaux_manques={} cpu_pct={} ram_pages={}/{} lfb_octets={} copie_us_trame={} copie_mio_s={} brdp_us_trame={} flux={} mode_sous_max={} cout_sup_periode={}",
        ns/1_000_000,dt/1000,max,actif,otg,nb,utiles.saturating_sub(a.utiles),mhz(nb),p95_us,pertes,timer::cpu_load_pct(),utilise,total,octets,present/nb/1000,
        (octets as u128 * 1_000_000_000).checked_div(present as u128).unwrap_or(0)/1048576,distant/nb/1000,
        net::diag_distant::VUE.active(),actif!=0 && actif+500<max as u64,p95_us*1000>periode);
    if ns / 10_000_000_000 == a.ns / 10_000_000_000 {
        return;
    }
    let t = ns / 1_000_000;
    let r = RX.lit();
    let e = TX.lit();
    let wifi = e1000::wifi_porte_le_trafic();
    let (renvois, rapides, _, srtt, rto, _, _) = net::transport::retransmission::stats();
    let (conn, ok, ko, cmd) = net::diag_distant::serveur::compteurs();
    let (_, _, _, _, _, pertes, file) = net::diag_distant::etat_ingress();
    let (diag, abandons) = net::rx_recuperation::compteurs();
    let d = net::dhcp::compteurs();
    crate::serial_println!(
        "BOUCHAUD_OSI t_ms={} L1 pilote={} lien={} mbps={} reprises_ok={} reprises_ko={}",
        t,
        if e1000::is_ready() {
            e1000::nom_pilote()
        } else {
            "aucun"
        },
        e1000::link_up(),
        if wifi { 0 } else { e1000::vitesse_mbps() },
        diag,
        abandons
    );
    crate::serial_println!("BOUCHAUD_OSI t_ms={} L2 rx={} tx={} rx_octets={} tx_octets={} arp_rx={} arp_tx={} tx_sature={}",t,r.trames,e.trames,r.octets,e.octets,r.arp,e.arp,e1000::tx_anneau_plein());
    crate::serial_println!("BOUCHAUD_OSI t_ms={} L3 ipv4_pret={} ipv4_rx={} ipv4_tx={} ipv6_rx={} ipv6_tx={} icmp_rx={} icmp_tx={} diag_file={} diag_pertes={}",t,net::ipv4_ready(),r.ipv4,e.ipv4,r.ipv6,e.ipv6,r.icmp,e.icmp,file,pertes);
    crate::serial_println!("BOUCHAUD_OSI t_ms={} L4 tcp_rx={} tcp_tx={} udp_rx={} udp_tx={} tcp_natif_renvois={} rapides={} srtt_ms={} rto_ms={}",t,r.tcp,e.tcp,r.udp,e.udp,renvois,rapides,srtt,rto);
    crate::serial_println!("BOUCHAUD_OSI t_ms={} L5 brdp_conn={} auth_ok={} auth_ko={} tls_natif_ok={} tls_natif_ko={} reutilisations={}",t,conn,ok,ko,TlsOk.lit(),TlsErreur.lit(),Reemploi.lit());
    crate::serial_println!(
        "BOUCHAUD_OSI t_ms={} L6 h2_natif={} decode_ok={} decode_ko={} entree={} sortie={}",
        t,
        H2.lit(),
        DecodeOk.lit(),
        DecodeErreur.lit(),
        Compresse.lit(),
        Decompresse.lit()
    );
    crate::serial_println!("BOUCHAUD_OSI t_ms={} L7 commandes_brdp={} dns_natif_ok={} dns_natif_ko={} dhcp_ack={} http_natif={} https_natif={} https_vide={}",t,cmd,DnsOk.lit(),DnsErreur.lit(),d.acks_vus,Http.lit(),Https.lit(),VideHttps.lit());
}

/// Cout de TOUTES les trames depuis la derniere remise a zero, par classes de
/// 10 us : des centiles exacts a la classe pres sur dix minutes, la ou la
/// ligne `BOUCHAUD_SORTIE` ne voit que 64 trames.
pub mod reference {
    use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
    const CLASSES: usize = 3000;
    static HISTO: [AtomicU32; CLASSES] = [const { AtomicU32::new(0) }; CLASSES];
    static PIRE_US: AtomicU64 = AtomicU64::new(0);
    static MANQUES: AtomicU64 = AtomicU64::new(0);
    static MANQUES_DEPART: AtomicU64 = AtomicU64::new(u64::MAX);
    static DEPART_NS: AtomicU64 = AtomicU64::new(0);
    static TRAMES: AtomicU64 = AtomicU64::new(0);

    /// `manques` : compteur cumule des creneaux perdus.
    pub fn note(ns: u64, manques: u64) {
        let us = ns / 1000;
        HISTO[(us as usize / 10).min(CLASSES - 1)].fetch_add(1, Relaxed);
        PIRE_US.fetch_max(us, Relaxed);
        TRAMES.fetch_add(1, Relaxed);
        // Un compteur qui recule vient d'une cadence remise a neuf.
        if MANQUES_DEPART.load(Relaxed) > manques {
            MANQUES_DEPART.store(manques, Relaxed);
        }
        MANQUES.store(manques, Relaxed);
    }

    /// Trames composees depuis le demarrage, creneaux perdus cumules.
    pub fn cumul() -> (u64, u64) {
        (TRAMES.load(Relaxed), MANQUES.load(Relaxed))
    }

    pub fn remet_a_zero() {
        HISTO.iter().for_each(|c| c.store(0, Relaxed));
        PIRE_US.store(0, Relaxed);
        MANQUES_DEPART.store(MANQUES.load(Relaxed), Relaxed);
        DEPART_NS.store(crate::kernel::timer::monotonic_ns(), Relaxed);
    }

    pub fn releve_json(t: &mut impl core::fmt::Write) {
        let n: u64 = HISTO.iter().map(|c| c.load(Relaxed) as u64).sum();
        let centile = |p: u64| {
            let rang = (n * p).div_ceil(1000).max(1);
            let mut cumul = 0;
            for (i, c) in HISTO.iter().enumerate() {
                cumul += c.load(Relaxed) as u64;
                if cumul >= rang {
                    return (i as u64 + 1) * 10;
                }
            }
            0
        };
        let (total, brdp) = crate::drivers::gfx::temps_sorties_ns();
        let _ = write!(t, ",\"reference\":{{\"duree_ms\":{},\"trames\":{},\"p50_us\":{},\"p95_us\":{},\"p99_us\":{},\"p999_us\":{},\"pire_us\":{},\"creneaux_manques\":{},\"copie_ns\":{},\"brdp_ns\":{}}}",
            (crate::kernel::timer::monotonic_ns() - DEPART_NS.load(Relaxed)) / 1_000_000, n,
            centile(500), centile(950), centile(990), centile(999), PIRE_US.load(Relaxed),
            MANQUES.load(Relaxed).saturating_sub(MANQUES_DEPART.load(Relaxed)), total, brdp);
    }
}
