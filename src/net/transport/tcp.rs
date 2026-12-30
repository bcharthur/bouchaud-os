//! Client TCP minimal (suffisant pour un GET HTTP).
//!
//! Implemente la poignee de main (SYN/SYN-ACK/ACK), l'envoi d'une requete et la
//! reception/ack des segments jusqu'au FIN.
//!
//! # Chantier 9 : ce qui vient d'apparaitre
//!
//! Cet en-tete disait « Pas de retransmission ni de controle de congestion ».
//! La premiere moitie n'est plus vraie : `transport::retransmission` tient la
//! file des segments ENVOYES ET NON ACQUITTES, mesure le RTT (algorithme de
//! Karn), calcule le RTO (RFC 6298) et le double a chaque expiration. Le SYN et
//! la requete y sont enregistres, et sont RENVOYES quand ils expirent -- avant,
//! un `GET` perdu faisait attendre les trente secondes du delai d'inactivite.
//!
//! BOUCHAUD_TCP_SOCKETS_FIABLES_V1 : cela ne valait que pour `fetch`. Le TCP
//! des sockets d'anneau 3 -- `TcpConn`, donc Ladybird -- n'avait AUCUNE file :
//! une trame de donnees que `send_ip_immediat` ne pouvait pas emettre (entree
//! ARP de la passerelle expiree, anneau plein) etait perdue sans trace, le
//! numero de sequence avancait quand meme, et le pair attendait l'octet
//! manquant jusqu'a fermer la connexion. Consentement YouTube, 18/11 : trois
//! POST figes quatre minutes, debloques par l'echeance d'inactivite de Google.
//! `TcpConn` enregistre desormais chaque segment AVANT de l'emettre, traite les
//! ACK dans `pump` et renvoie a l'echeance ou sur trois ACK purs dupliques.
//! Preuve : `tools/net/verifie-tcp-perte.sh` (rouge avant, vert apres).
//!
//! La seconde moitie reste vraie : il n'y a toujours pas de controle de
//! congestion. `cwnd` demande de decider quand REDUIRE le debit, et cette
//! decision se prend sur des mesures qu'on n'a pas encore ; la file d'emission
//! est ce qui la rendra possible.
//!
//! # Le busy-poll
//!
//! L'attente etait un `pause` en boucle pendant huit secondes, choisi parce
//! qu'on ne savait pas combien de temps attendre. Le RTO le dit maintenant :
//! l'attente active est bornee par lui, ce qui la ramene a l'ordre du RTT reel
//! au lieu d'une constante. Elle est aussi COMPTEE -- `[NET-TCP] busy_poll_tours=`
//! --, sans quoi « le busy-poll a disparu » resterait une affirmation.

use crate::arch::x86_64::cpu;
use crate::net::transport::fermees::{Arret, Fermees, Reponse};
use crate::net::transport::reception::{self, Reception, OPTIONS_SYN};
use crate::net::transport::retransmission::{self, Emission, Expiration, Sonde};
use crate::net::ipv4::Ipv4Addr;
use crate::net;
use crate::kernel::sync::SpinLock;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

const FIN: u8 = 0x01;
const SYN: u8 = 0x02;
const RST: u8 = 0x04;
const PSH: u8 = 0x08;
const ACK: u8 = 0x10;

fn checksum(src: &Ipv4Addr, dst: &Ipv4Addr, seg: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    sum += ((src[0] as u32) << 8) | src[1] as u32;
    sum += ((src[2] as u32) << 8) | src[3] as u32;
    sum += ((dst[0] as u32) << 8) | dst[1] as u32;
    sum += ((dst[2] as u32) << 8) | dst[3] as u32;
    sum += 6; // proto TCP
    sum += seg.len() as u32;
    let mut i = 0;
    while i + 1 < seg.len() {
        sum += ((seg[i] as u32) << 8) | seg[i + 1] as u32;
        i += 2;
    }
    if i < seg.len() {
        sum += (seg[i] as u32) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

#[allow(clippy::too_many_arguments)]
fn build(buf: &mut [u8], dst: &Ipv4Addr, sport: u16, dport: u16, seq: u32, ack: u32,
         flags: u8, window: u16, payload: &[u8]) -> usize {
    build_options(buf, dst, sport, dport, seq, ack, flags, window, &[], payload)
}

/// `options` : longueur multiple de quatre.
#[allow(clippy::too_many_arguments)]
fn build_options(buf: &mut [u8], dst: &Ipv4Addr, sport: u16, dport: u16, seq: u32, ack: u32,
                 flags: u8, window: u16, options: &[u8], payload: &[u8]) -> usize {
    let entete = 20 + options.len();
    let total = entete + payload.len();
    buf[0] = (sport >> 8) as u8; buf[1] = sport as u8;
    buf[2] = (dport >> 8) as u8; buf[3] = dport as u8;
    buf[4..8].copy_from_slice(&seq.to_be_bytes());
    buf[8..12].copy_from_slice(&ack.to_be_bytes());
    buf[12] = (entete as u8 / 4) << 4; // data offset, en mots
    buf[13] = flags;
    buf[14] = (window >> 8) as u8; buf[15] = window as u8;
    buf[16] = 0; buf[17] = 0; // checksum
    buf[18] = 0; buf[19] = 0; // urgent
    buf[20..entete].copy_from_slice(options);
    buf[entete..total].copy_from_slice(payload);
    let c = checksum(&net::our_ip(), dst, &buf[..total]);
    buf[16] = (c >> 8) as u8; buf[17] = c as u8;
    total
}

struct Seg {
    sport: u16,
    dport: u16,
    seq: u32,
    ack: u32,
    flags: u8,
    fenetre: u16,
    data_off: usize,
}

fn parse(seg: &[u8]) -> Option<Seg> {
    if seg.len() < 20 { return None; }
    let data_off = ((seg[12] >> 4) as usize) * 4;
    if data_off < 20 || data_off > seg.len() { return None; }
    Some(Seg {
        sport: ((seg[0] as u16) << 8) | seg[1] as u16,
        dport: ((seg[2] as u16) << 8) | seg[3] as u16,
        seq: u32::from_be_bytes([seg[4], seg[5], seg[6], seg[7]]),
        ack: u32::from_be_bytes([seg[8], seg[9], seg[10], seg[11]]),
        flags: seg[13],
        fenetre: u16::from_be_bytes([seg[14], seg[15]]),
        data_off,
    })
}

// Fenetre de reception annoncee, au maximum. Combinee a l'option MSS 1460
// (segments plus gros -> ~31 segments pour un PNG de 44 Ko, ce qui tient dans
// l'anneau RX de 64 descripteurs) et au reassemblage HORS-ORDRE ci-dessous, le
// pair (SLIRP) peut envoyer tout le corps en une rafale qu'on draine en une
// passe. Une fenetre PLUS PETITE etait contre-productive : elle forcait SLIRP
// a envoyer par petites tranches espacees de plusieurs secondes (cwnd bloquee),
// faisant durer un transfert de 44 Ko plus de 2 minutes.
const WINDOW: u16 = 65535;

/// Le SYN de `fetch`, avec l'option MSS seule : ce chemin ne sait ni l'echelle
/// de fenetre ni l'acquittement selectif, il ne les annonce donc pas.
fn build_syn(buf: &mut [u8], dst: &Ipv4Addr, sport: u16, dport: u16, isn: u32) -> usize {
    build_options(buf, dst, sport, dport, isn, 0, SYN, WINDOW, &OPTIONS_SYN[..4], &[])
}

/// Ouvre une connexion, envoie `request`, accumule la reponse dans `out`.
/// Renvoie true si la poignee de main a reussi.
/// Recolle les segments recus en avance devenus contigus avec `ack` : tant
/// qu'un segment memorise commence exactement a `ack`, on l'ajoute au flux et
/// on avance. Les doublons/segments deja couverts sont ecartes.
fn drain_ooo(ooo: &mut Vec<(u32, Vec<u8>)>, ack: &mut u32, out: &mut Vec<u8>) {
    loop {
        let mut best: Option<usize> = None;
        for (i, (s, _)) in ooo.iter().enumerate() {
            if *s == *ack {
                best = Some(i);
                break;
            }
        }
        match best {
            Some(i) => {
                let (_, data) = ooo.remove(i);
                *ack = ack.wrapping_add(data.len() as u32);
                out.extend_from_slice(&data);
            }
            None => {
                // Ecarte les segments deja entierement couverts (seq < ack).
                ooo.retain(|(s, d)| {
                    let rel = s.wrapping_sub(*ack) as i32;
                    rel >= 0 || (rel + d.len() as i32) > 0
                });
                break;
            }
        }
    }
}

/// Millisecondes ecoulees, telles que la retransmission les compte.
fn maintenant_ms() -> u64 {
    use crate::kernel::timer;
    let par_seconde = timer::TICKS_PER_SECOND.max(1) as u64;
    (timer::ticks() as u64).saturating_mul(1000) / par_seconde
}

pub fn fetch(dst: Ipv4Addr, port: u16, request: &[u8], out: &mut Vec<u8>) -> bool {
    let sport = crate::net::port_ephemere();
    let isn = cpu::rdtsc() as u32;
    let mut seg = [0u8; 1600];
    let mut rb = [0u8; 2048];

    // La file des segments non acquittes. Le SYN et la requete y entrent ; sans
    // elle, un `GET` perdu n'etait jamais renvoye et la connexion attendait ses
    // trente secondes d'inactivite avant d'abandonner.
    let mut emission = Emission::neuve(isn);
    let mut busy_poll_tours = 0u64;
    let mut attentes_dormies = 0u64;

    // --- SYN (avec option MSS) ---
    let l = build_syn(&mut seg, &dst, sport, port, isn);
    net::send_ip(dst, 6, &seg[..l]);
    // Le SYN consomme un numero de sequence sans porter d'octet : c'est
    // exactement ce que `controle` decrit, et c'est ce qui permet a l'ACK du
    // SYN-ACK de le retirer de la file et d'en tirer le PREMIER echantillon de
    // RTT -- celui qui remplace le RTO initial d'une seconde.
    let syn_index = emission.enregistre(isn, &[], true, maintenant_ms());

    // --- attend SYN-ACK ---
    let mut their_seq = 0u32;
    let mut established = false;
    for _ in 0..8_000_000u32 {
        if let Some((_, n)) = net::poll_ip(6, Some(dst), &mut rb) {
            if let Some(h) = parse(&rb[..n]) {
                if h.dport == sport {
                    if h.flags & RST != 0 { return false; }
                    if h.flags & SYN != 0 && h.flags & ACK != 0 {
                        their_seq = h.seq;
                        emission.acquitte(h.ack, maintenant_ms());
                        established = true;
                        break;
                    }
                }
            }
        }
        // Le SYN peut se perdre. Sans retransmission, la boucle tournait ses
        // huit millions de tours puis rendait `false` : une connexion refusee
        // pour un paquet perdu.
        if let Expiration::Retransmettre(index) = emission.expire(maintenant_ms()) {
            if Some(index) == syn_index {
                let l = build_syn(&mut seg, &dst, sport, port, isn);
                net::send_ip(dst, 6, &seg[..l]);
                emission.note_retransmission(index, maintenant_ms());
            }
        }
    }
    if !established {
        retransmission::note_connexion(&emission, busy_poll_tours, attentes_dormies);
        return false;
    }

    let my_seq = isn.wrapping_add(1);
    let mut my_ack = their_seq.wrapping_add(1);

    // --- ACK de la poignee + envoi de la requete (PSH|ACK) ---
    let l = build(&mut seg, &dst, sport, port, my_seq, my_ack, ACK, WINDOW, &[]);
    net::send_ip(dst, 6, &seg[..l]);
    let l = build(&mut seg, &dst, sport, port, my_seq, my_ack, PSH | ACK, WINDOW, request);
    net::send_ip(dst, 6, &seg[..l]);
    // La requete tient dans un segment (un `GET` fait quelques centaines
    // d'octets). Elle entre dans la file : c'est elle qui, perdue, coutait le
    // plus cher.
    let requete_index = if request.len() <= retransmission::CHARGE_MAX {
        emission.enregistre(my_seq, request, false, maintenant_ms())
    } else {
        None
    };
    let mut my_seq = my_seq.wrapping_add(request.len() as u32);

    // --- reception ---
    // Reassemblage HORS-ORDRE : les segments qui arrivent en avance (gap) sont
    // MEMORISES (`ooo`) au lieu d'etre jetes. Sans ca, un seul segment reordonne
    // faisait re-ACKer l'ancienne position et attendre le RTO de retransmission
    // du pair (backoff exponentiel) -> un PNG de 44 Ko mettait ~250 s. Avec le
    // buffer, une rafale reordonnee est recollee sans retransmission.
    //
    // Econome en CPU : on draine tout ce qui est dispo sans dormir ; quand il
    // n'arrive plus rien on met le CPU en veille (`hlt`) jusqu'a la prochaine
    // interruption. Timeout d'INACTIVITE repousse a chaque octet recu (un gros
    // transfert n'est jamais coupe).
    use crate::kernel::timer;
    let deadline = 30 * timer::TICKS_PER_SECOND.max(1);
    let mut last = timer::ticks();
    // Segments recus en avance, tries par numero de sequence.
    let mut ooo: Vec<(u32, Vec<u8>)> = Vec::new();
    loop {
        let mut got = false;
        let mut advanced = false;
        // Draine tout ce qui est dispo SANS dormir tant qu'il arrive des paquets.
        for _ in 0..8192u32 {
            match net::poll_ip(6, Some(dst), &mut rb) {
                Some((_, n)) => {
                    if let Some(h) = parse(&rb[..n]) {
                        if h.dport != sport { continue; }
                        got = true;
                        // Tout ACK nourrit la file d'emission : c'est de la
                        // qu'on tire le RTT, et c'est la que les doublons se
                        // comptent.
                        if h.flags & ACK != 0 {
                            emission.acquitte(h.ack, maintenant_ms());
                            if let Some(index) = emission.retransmission_rapide() {
                                if let Some(perdu) = emission.segment(index) {
                                    let (pseq, pdata, pctrl) =
                                        (perdu.seq, perdu.charge().to_vec(), perdu.controle);
                                    let l = if pctrl {
                                        build_syn(&mut seg, &dst, sport, port, pseq)
                                    } else {
                                        build(&mut seg, &dst, sport, port, pseq, my_ack,
                                              PSH | ACK, WINDOW, &pdata)
                                    };
                                    net::send_ip(dst, 6, &seg[..l]);
                                    emission.note_retransmission(index, maintenant_ms());
                                }
                            }
                        }
                        let plen = n - h.data_off;
                        if plen > 0 {
                            let rel = h.seq.wrapping_sub(my_ack) as i32;
                            if h.seq == my_ack {
                                // Segment attendu : on l'ajoute puis on recolle
                                // les segments en avance devenus contigus.
                                out.extend_from_slice(&rb[h.data_off..n]);
                                my_ack = my_ack.wrapping_add(plen as u32);
                                advanced = true;
                                drain_ooo(&mut ooo, &mut my_ack, out);
                            } else if rel > 0 && (rel as usize) < 2 * 1024 * 1024 {
                                // Segment en avance (gap) : on le memorise au lieu
                                // de le jeter. Dedup par seq, buffer borne.
                                if !ooo.iter().any(|(s, _)| *s == h.seq) && ooo.len() < 512 {
                                    ooo.push((h.seq, rb[h.data_off..n].to_vec()));
                                }
                            }
                            // ACK cumulatif de tout ce qui est en ordre.
                            let a = build(&mut seg, &dst, sport, port, my_seq, my_ack, ACK, WINDOW, &[]);
                            net::send_ip(dst, 6, &seg[..a]);
                        }
                        if h.flags & FIN != 0 && ooo.is_empty() {
                            my_ack = my_ack.wrapping_add(1);
                            let a = build(&mut seg, &dst, sport, port, my_seq, my_ack, ACK, WINDOW, &[]);
                            net::send_ip(dst, 6, &seg[..a]);
                            let f = build(&mut seg, &dst, sport, port, my_seq, my_ack, FIN | ACK, WINDOW, &[]);
                            net::send_ip(dst, 6, &seg[..f]);
                            retransmission::note_connexion(
                                &emission, busy_poll_tours, attentes_dormies);
                            return true;
                        }
                        if h.flags & RST != 0 {
                            retransmission::note_connexion(
                                &emission, busy_poll_tours, attentes_dormies);
                            return true;
                        }
                    }
                }
                None => break, // plus rien a lire pour l'instant
            }
        }
        // Plafond du corps : assez large pour une image PNG de page rendue.
        if out.len() > 4_000_000 { break; }
        if got {
            last = timer::ticks();
            let _ = advanced;
        } else {
            // Rien a lire pour l'instant. On NE DORT PAS via `hlt` tant que le
            // transfert est jeune : `enable_and_hlt` ne rend la main qu'a la
            // prochaine interruption timer (~55 ms), ce qui RETARDE nos ACK
            // d'autant -> le pair (SLIRP) mesure un RTT enorme, garde une fenetre
            // de congestion de 1 segment et envoie ~1 segment/3,7 s (44 Ko en
            // ~130 s). En occupant le CPU (`pause`) on ACKe instantanement : la
            // fenetre grossit et le transfert passe a < 1 s. Apres une periode
            // d'inactivite reelle (le proxy reflechit, page vide...), on repasse
            // en veille pour ne pas chauffer un coeur inutilement.
            let idle = timer::ticks().wrapping_sub(last);
            if idle > deadline { break; }

            // Un segment expire se renvoie, meme au milieu de la reception :
            // c'est le cas d'une requete perdue apres que le pair a commence a
            // repondre a une precedente.
            let ms = maintenant_ms();
            match emission.expire(ms) {
                Expiration::Retransmettre(index) => {
                    if let Some(perdu) = emission.segment(index) {
                        let (pseq, pdata, pctrl) =
                            (perdu.seq, perdu.charge().to_vec(), perdu.controle);
                        let l = if pctrl {
                            build_syn(&mut seg, &dst, sport, port, pseq)
                        } else {
                            build(&mut seg, &dst, sport, port, pseq, my_ack,
                                  PSH | ACK, WINDOW, &pdata)
                        };
                        net::send_ip(dst, 6, &seg[..l]);
                        emission.note_retransmission(index, ms);
                    }
                }
                Expiration::Abandon(_) => break,
                Expiration::Rien => {}
            }

            // BOUCHAUD_C9_BUSY_POLL_BORNE_PAR_LE_RTO_V1
            //
            // L'attente active durait huit secondes, en dur, parce qu'on ne
            // savait pas combien de temps attendre. Le RTO le dit maintenant.
            //
            // Elle n'est pas supprimee, et c'est deliberе : le pair (SLIRP)
            // fait grossir sa fenetre de congestion sur le RTT qu'il mesure sur
            // NOS ACK. Dormir jusqu'au prochain tick timer (~55 ms) les retarde
            // d'autant, il garde cwnd=1 et espace ses envois de plusieurs
            // secondes -- un transfert de 44 Ko passait alors a plus de deux
            // minutes. Ce qui change, c'est qu'elle est BORNEE PAR UNE MESURE et
            // COMPTEE : `[NET-TCP] busy_poll_tours=` face a `sommeils=` dit ce qui
            // reste a gagner, la ou une constante ne disait rien.
            let fenetre_active_ticks = {
                let rto_ticks = emission.rto_ms().saturating_mul(
                    timer::TICKS_PER_SECOND.max(1) as u64) / 1000;
                rto_ticks.max(1).min(8 * timer::TICKS_PER_SECOND.max(1) as u64)
            };
            if (idle as u64) < fenetre_active_ticks {
                busy_poll_tours += 1;
                for _ in 0..1000 {
                    unsafe { core::arch::asm!("pause", options(nomem, nostack)); }
                }
            } else {
                attentes_dormies += 1;
                x86_64::instructions::interrupts::enable_and_hlt();
            }
        }
    }

    // Fermeture propre.
    let f = build(&mut seg, &dst, sport, port, my_seq, my_ack, FIN | ACK, WINDOW, &[]);
    net::send_ip(dst, 6, &seg[..f]);
    let _ = &mut my_seq;
    let _ = requete_index;
    retransmission::note_connexion(&emission, busy_poll_tours, attentes_dormies);
    true
}

/// BOUCHAUD_TCP_CONNEXION_ASYNCHRONE_V1 : une connexion en train de s'ouvrir.
///
/// Rien n'attend ici : `poll`, `epoll` ou un `connect` bloquant la font avancer.
/// Un socket non bloquant ne fige donc plus son programme jusqu'a la reponse du
/// serveur (`wineserver`, et avec lui tout Wine, s'arretait 20 s).
pub struct Poignee {
    dst: Ipv4Addr,
    sport: u16,
    dport: u16,
    isn: u32,
    /// SYN deja partis.
    envois: usize,
    envoi_ms: u64,
    /// Le dernier SYN a quitte la carte. Non : l'adresse materielle du prochain
    /// saut n'etait pas connue, et sa demande est partie a la place.
    parti: bool,
}

pub enum Avancee {
    EnCours,
    Ouverte(TcpConn),
    /// Un RST : personne n'ecoute sur ce port.
    Refusee,
    /// Aucune reponse a aucun SYN.
    Expiree,
}

/// Attente apres chaque SYN. La premiere est courte : le premier paquet vers un
/// hote inconnu part souvent avant que son adresse materielle soit resolue.
const PATIENCE_SYN_MS: [u64; 6] = [250, 1_000, 2_000, 4_000, 8_000, 8_000];

impl Poignee {
    /// Envoie le premier SYN.
    pub fn commence(dst: Ipv4Addr, port: u16) -> Poignee {
        // BOUCHAUD_PORT_EPHEMERE_MONOTONE_V1 : voir `net::port_ephemere`.
        let mut p = Poignee { dst, sport: crate::net::port_ephemere(), dport: port, isn: cpu::rdtsc() as u32, envois: 0, envoi_ms: 0, parti: false };
        p.emet_syn();
        p
    }

    /// BOUCHAUD_POIGNEE_SANS_ATTENDRE_ARP_V1 : jamais d'attente ici. L'appelant
    /// tient le verrou de la prise, et `connect` non bloquant doit rendre la
    /// main ; il attendait la reponse ARP du premier paquet vers chaque hote.
    fn emet_syn(&mut self) {
        let mut seg = [0u8; 64];
        let l = build_options(&mut seg, &self.dst, self.sport, self.dport, self.isn, 0, SYN, WINDOW, &OPTIONS_SYN, &[]);
        // Horloge MONOTONE, jamais le tick PIT, qui retarde quand la machine peine.
        self.envoi_ms = crate::kernel::timer::monotonic_ms();
        self.envois += 1;
        self.parti = net::send_ip_immediat(self.dst, 6, &seg[..l]);
    }

    /// Lit ce qui est arrive, renvoie le SYN s'il est du. Ne bloque jamais.
    /// Apres une issue, la poignee ne sert plus.
    pub fn avance(&mut self) -> Avancee {
        let mut rb = [0u8; 2048];
        // Meme hote, autre connexion : rendus apres la boucle, comme `pump`.
        let mut differes: Vec<Vec<u8>> = Vec::new();
        let mut issue = Avancee::EnCours;
        for _ in 0..20_000 {
            let Some((_, n)) = net::poll_ip(6, Some(self.dst), &mut rb) else { break };
            let Some(h) = parse(&rb[..n]) else { continue };
            if h.dport != self.sport {
                differes.push(rb[..n].to_vec());
                continue;
            }
            // Une reponse a un autre SYN que les notres ne compte pas.
            if h.flags & ACK == 0 || h.ack != self.isn.wrapping_add(1) {
                continue;
            }
            if h.flags & RST != 0 {
                issue = Avancee::Refusee;
                break;
            }
            if h.flags & SYN != 0 {
                issue = Avancee::Ouverte(self.ouvre(&h, &rb[20..h.data_off]));
                break;
            }
        }
        for segment in differes {
            net::depose_en_attente(6, self.dst, &segment);
        }
        let maintenant = crate::kernel::timer::monotonic_ms();
        if matches!(issue, Avancee::EnCours) {
            // L'adresse materielle vient d'arriver : le SYN retenu part, sans
            // attendre l'echeance ni compter comme un renvoi.
            if !self.parti && net::saut_connu(&self.dst) {
                let depuis = self.envoi_ms;
                self.envois -= 1;
                self.emet_syn();
                if !self.parti {
                    self.envoi_ms = depuis; // la carte refuse : l'echeance court toujours
                }
                if self.parti || maintenant.saturating_sub(depuis) < PATIENCE_SYN_MS[self.envois - 1] {
                    return issue;
                }
            }
            if maintenant.saturating_sub(self.envoi_ms) < PATIENCE_SYN_MS[self.envois - 1] {
                return issue;
            }
            if self.envois < PATIENCE_SYN_MS.len() {
                self.emet_syn();
                return issue;
            }
            issue = Avancee::Expiree;
        }
        // BOUCHAUD_C13_RTT_DE_POIGNEE_V1 : SYN -> SYN-ACK est un aller-retour
        // complet. Algorithme de Karn : apres un renvoi, on ne sait pas auquel
        // des SYN on repond ; l'echantillon est ecarte, la perte est comptee.
        let ouverte = matches!(issue, Avancee::Ouverte(_));
        retransmission::note_poignee(
            (ouverte && self.envois == 1).then(|| maintenant.saturating_sub(self.envoi_ms)),
            self.envois as u64 - 1);
        issue
    }

    fn ouvre(&self, h: &Seg, options: &[u8]) -> TcpConn {
        let (seq, ack) = (self.isn.wrapping_add(1), h.seq.wrapping_add(1));
        let mut conn = TcpConn {
            dst: self.dst, sport: self.sport, dport: self.dport, seq,
            reception: Reception::neuve(ack, reception::accord(options)),
            peer_fin: false, closed: false, rst_seen: false, fin_seen: false,
            emission: Emission::neuve(seq), abandonnee: false,
        };
        // Dans un SYN, la fenetre se lit sans echelle.
        conn.emission.annonce(seq, h.fenetre as u32);
        conn.emet(ACK);
        conn
    }
}

/// Le port vise, si ce segment demande une connexion (SYN seul).
pub fn port_demande(segment: &[u8]) -> Option<u16> {
    parse(segment).filter(|h| h.flags & (SYN | ACK | RST | FIN) == SYN).map(|h| h.dport)
}

/// BOUCHAUD_SERVICE_V1 : quelqu'un demande une connexion ; nous avons repondu et
/// attendons sa confirmation. `net::ecoute` les tient.
pub struct Demie { src: Ipv4Addr, sport: u16, port: u16, leur_seq: u32, accord: reception::Accord, isn: u32, envois: usize, envoi_ms: u64 }

pub enum Issue { EnCours, Ouverte(TcpConn), Perdue }

/// Attente apres chaque SYN-ACK.
const PATIENCE_ACCUEIL_MS: [u64; 5] = [250, 1_000, 2_000, 4_000, 4_000];

impl Demie {
    pub fn neuve(src: Ipv4Addr, segment: &[u8]) -> Option<Demie> {
        let h = parse(segment)?;
        let mut d = Demie { src, sport: h.sport, port: h.dport, leur_seq: h.seq, accord: reception::accord(&segment[20..h.data_off]),
            isn: cpu::rdtsc() as u32, envois: 0, envoi_ms: 0 };
        d.repond();
        Some(d)
    }

    pub fn est(&self, src: Ipv4Addr, segment: &[u8]) -> bool {
        parse(segment).is_some_and(|h| (src, h.sport, h.seq) == (self.src, self.sport, self.leur_seq))
    }
    pub fn qui(&self) -> Ipv4Addr { self.src }

    /// SYN-ACK. On n'y offre que ce que l'autre a propose.
    pub fn repond(&mut self) {
        let (mut options, mut n) = ([1u8; 12], 4);
        options[..4].copy_from_slice(&OPTIONS_SYN[..4]);
        if self.accord.sack { options[n..n + 4].copy_from_slice(&OPTIONS_SYN[4..8]); n += 4; }
        if self.accord.echelle.is_some() { options[n..n + 4].copy_from_slice(&OPTIONS_SYN[8..]); n += 4; }
        let mut seg = [0u8; 64];
        let l = build_options(&mut seg, &self.src, self.port, self.sport, self.isn, self.leur_seq.wrapping_add(1), SYN | ACK, WINDOW, &options[..n], &[]);
        self.envoi_ms = crate::kernel::timer::monotonic_ms();
        self.envois += 1;
        net::send_ip_immediat(self.src, 6, &seg[..l]);
    }

    pub fn avance(&mut self) -> Issue {
        let mut rb = [0u8; 2048];
        let mut autres: Vec<Vec<u8>> = Vec::new();
        let mut issue = Issue::EnCours;
        while let Some((_, n)) = net::poll_ip(6, Some(self.src), &mut rb) {
            let Some(h) = parse(&rb[..n]) else { continue };
            let notre = (h.sport, h.dport) == (self.sport, self.port);
            if notre && h.flags & RST != 0 { issue = Issue::Perdue; break; }
            // Rendu a la file meme quand il nous confirme : il porte peut-etre
            // deja des octets, que la connexion lira.
            autres.push(rb[..n].to_vec());
            if notre && h.flags & (SYN | ACK) == ACK && h.ack == self.isn.wrapping_add(1) {
                let seq = h.ack;
                let mut conn = TcpConn {
                    dst: self.src, sport: self.port, dport: self.sport, seq,
                    reception: Reception::neuve(self.leur_seq.wrapping_add(1), self.accord),
                    peer_fin: false, closed: false, rst_seen: false, fin_seen: false,
                    emission: Emission::neuve(seq), abandonnee: false,
                };
                conn.emission.annonce(seq, conn.reception.fenetre_pair(h.fenetre));
                issue = Issue::Ouverte(conn);
                break;
            }
        }
        for segment in autres { net::depose_en_attente(6, self.src, &segment); }
        if matches!(issue, Issue::EnCours) {
            let attendu = crate::kernel::timer::monotonic_ms().saturating_sub(self.envoi_ms);
            if attendu >= PATIENCE_ACCUEIL_MS[self.envois.min(PATIENCE_ACCUEIL_MS.len()) - 1] {
                if self.envois >= PATIENCE_ACCUEIL_MS.len() { return Issue::Perdue; }
                self.repond();
            }
        }
        issue
    }
}

/// Connexion TCP avec etat (necessaire pour TLS : plusieurs envois/receptions).
pub struct TcpConn {
    dst: Ipv4Addr,
    sport: u16,
    dport: u16,
    seq: u32,         // notre prochain numero de sequence
    /// Octets recus, remise en ordre et fenetre annoncee.
    reception: Reception,
    pub peer_fin: bool,
    pub closed: bool,
    pub rst_seen: bool,
    pub fin_seen: bool,
    /// BOUCHAUD_TCP_SOCKETS_FIABLES_V1 : les segments de donnees envoyes et
    /// pas encore acquittes. Sans elle, une trame qui ne partait pas --
    /// entree ARP expiree, anneau plein -- etait perdue SANS TRACE et le
    /// numero de sequence avancait quand meme : le pair attendait l'octet
    /// manquant jusqu'a fermer la connexion. C'est le consentement YouTube
    /// bloque quatre minutes du 18/11.
    emission: Emission,
    /// La connexion a ete abandonnee : un segment n'a jamais ete acquitte
    /// apres `RETRANSMISSIONS_MAX` renvois.
    pub abandonnee: bool,
}

/// Duree pendant laquelle un emetteur qui PEUT attendre (la poignee TLS du
/// noyau) patiente sans progres quand la file d'emission est pleine.
const ATTENTE_FILE_PLEINE_MS: u64 = 5_000;

impl TcpConn {
    /// Ouvre une connexion (poignee SYN/SYN-ACK/ACK).
    /// Attend la fin de la poignee en rendant le processeur.
    pub fn connect(dst: Ipv4Addr, port: u16) -> Option<TcpConn> {
        let mut p = Poignee::commence(dst, port);
        loop {
            match p.avance() {
                Avancee::EnCours => net::attente_cedante(),
                Avancee::Ouverte(conn) => return Some(conn),
                Avancee::Refusee | Avancee::Expiree => return None,
            }
        }
    }

    /// Emet un segment de donnees deja enregistre dans la file. Rend `false`
    /// si la trame n'est pas partie ; le segment reste alors en file et
    /// repartira a son echeance.
    fn emet_donnees(&mut self, seq: u32, charge: &[u8]) -> bool {
        let mut seg = [0u8; 1600];
        let l = build(&mut seg, &self.dst, self.sport, self.dport, seq, self.reception.ack(), PSH | ACK,
                      self.reception.fenetre(), charge);
        net::send_ip_immediat(self.dst, 6, &seg[..l])
    }

    /// Un segment sans donnees : l'acquittement, la place qui reste et, s'il
    /// manque un segment, ce qui est arrive apres lui.
    fn emet(&mut self, drapeaux: u8) {
        let mut options = [0u8; reception::OPTIONS_MAX];
        let n = self.reception.options(&mut options);
        let mut seg = [0u8; 64];
        let l = build_options(&mut seg, &self.dst, self.sport, self.dport, self.seq, self.reception.ack(), drapeaux,
                              self.reception.fenetre(), &options[..n], &[]);
        net::send_ip_immediat(self.dst, 6, &seg[..l]);
    }

    /// Octets recus en ordre, pas encore lus.
    pub fn rx(&self) -> &[u8] { &self.reception.rx }

    /// Met un morceau en file PUIS l'emet. L'ordre compte : un segment emis
    /// sans etre enregistre ne serait jamais renvoye.
    ///
    /// Rend `false` si la file est pleine ; rien n'a alors ete consomme.
    fn enfile_et_emet(&mut self, charge: &[u8]) -> bool {
        let maintenant = crate::kernel::timer::monotonic_ms();
        if self.emission.enregistre(self.seq, charge, false, maintenant).is_none() {
            return false;
        }
        if !self.emet_donnees(self.seq, charge) {
            // L'ancien chemin s'arretait la : perte silencieuse. Le segment
            // est en file, il repartira -- et on le compte.
            retransmission::note_socket_non_parti();
        }
        self.seq = self.seq.wrapping_add(charge.len() as u32);
        true
    }

    /// Envoie ce qui tient dans la file d'emission, SANS JAMAIS ATTENDRE.
    ///
    /// Pour les sockets : l'appelant tient le verrou de la socket et ne peut
    /// pas dormir. Rend le nombre d'octets acceptes -- tous, sauf quand 64
    /// segments sont deja en vol sans acquittement ou que le pair n'a plus de
    /// place ; c'est alors une ecriture partielle, et `writable` cesse
    /// d'annoncer `POLLOUT`.
    pub fn ecrit(&mut self, data: &[u8]) -> usize {
        if self.closed { return 0; }
        let mss = self.reception.mss_pair();
        let mut off = 0;
        while off < data.len() {
            let mut n = self.emission.permis(mss, data.len() - off);
            if n == 0 {
                // Un passage de pompe traite les ACK deja arrives.
                self.pump(200_000);
                if self.closed { break; }
                n = self.emission.permis(mss, data.len() - off);
            }
            self.emission.retient(n == 0);
            if n == 0 {
                if !self.emission.a_de_la_place() { retransmission::note_socket_file_pleine(); }
                break;
            }
            if !self.enfile_et_emet(&data[off..off + n]) { break; }
            off += n;
            // Petite fenetre de drainage des ACK/segments entrants.
            self.pump(200_000);
        }
        off
    }

    /// Peut-on ecrire sans que tout reste en attente ?
    pub fn peut_ecrire(&self) -> bool {
        self.closed || self.emission.permis(self.reception.mss_pair(), usize::MAX) != 0
    }

    /// Il repond, mais n'a plus de place : l'attendre n'est pas une panne.
    pub fn pair_plein(&self) -> bool { !self.closed && self.emission.pair_plein() }

    /// Envoie des donnees (segmente si necessaire), en attendant de la place
    /// dans la file si besoin. Reserve aux appelants qui PEUVENT dormir : la
    /// poignee TLS du noyau, qui possede sa `TcpConn` et ne tient aucun verrou.
    pub fn send(&mut self, data: &[u8]) -> bool {
        if self.closed { return false; }
        let mut off = 0;
        let mut progres = crate::kernel::timer::monotonic_ms();
        while off < data.len() {
            let n = self.ecrit(&data[off..]);
            off += n;
            if off >= data.len() { break; }
            if self.closed { return false; }
            let maintenant = crate::kernel::timer::monotonic_ms();
            if n != 0 {
                progres = maintenant;
            } else if maintenant.saturating_sub(progres) >= ATTENTE_FILE_PLEINE_MS {
                return false;
            } else {
                net::attente_cedante();
            }
        }
        true
    }

    /// Envoie des donnees sans drainer les paquets entrants juste apres.
    /// Utile pour le Finished TLS 1.3 : on veut enchainer le premier record
    /// applicatif sans laisser un gros trou temporel cote client.
    pub fn send_no_pump(&mut self, data: &[u8]) -> bool {
        if self.closed { return false; }
        let mss = self.reception.mss_pair();
        let mut off = 0;
        while off < data.len() {
            let end = (off + mss).min(data.len());
            if self.emission.permis(mss, end - off) < end - off || !self.enfile_et_emet(&data[off..end]) {
                // Plus de place : le chemin qui sait attendre prend le reste.
                return self.send(&data[off..]);
            }
            off = end;
        }
        true
    }

    /// Sonde debug : draine les segments entrants sans consommer `rx`.
    /// Utilise par la trace TLS pour observer l'etat TCP juste apres le Finished client.
    pub fn poll_debug(&mut self, budget: u32) {
        self.pump(budget);
    }

    /// Prochain octet attendu : avance a chaque donnee et au FIN du pair.
    pub fn prochain_recu(&self) -> u32 {
        self.reception.ack()
    }

    /// Fait avancer la connexion : lit les segments disponibles, acquitte, et
    /// range les donnees dans `rx`.
    ///
    /// Publique parce que la couche socket en a besoin : c'est elle qui decide
    /// combien de temps un `recv` accepte d'attendre.
    ///
    /// `budget` borne le nombre de segments traites en un passage — une rafale
    /// ne doit pas retenir l'appelant dans le noyau indefiniment. Ce n'est pas
    /// une attente : `poll_ip` est **non bloquant**, et quand il rend `None`
    /// l'anneau est vide a cet instant. Le rappeler ne peut rien faire arriver.
    ///
    /// La boucle epuisait pourtant son budget entier dans ce cas. Avec un
    /// budget de 20 000 appele depuis `poll` a chaque tick — mille fois par
    /// seconde — cela faisait vingt millions de lectures d'un anneau vide par
    /// seconde et par connexion ouverte. C'est le meme defaut que M13 a corrige
    /// pour UDP, reste ici : une attente comptee en tours de boucle n'est pas
    /// une attente, c'est du processeur brule.
    pub fn pump(&mut self, budget: u32) {
        let mut rb = [0u8; 2048];
        // Segments en ordre pas encore acquittes : un ACK pour deux suffit.
        let mut dus = 0u32;
        // Segments du bon hote mais d'une autre connexion. Ils sont remis a
        // disposition **apres** la boucle, jamais pendant : les rendre tout de
        // suite les ferait reprendre au tour suivant par ce meme appel, qui les
        // redeposerait, indefiniment. Un differe borne evite ce va-et-vient.
        let mut differes: alloc::vec::Vec<alloc::vec::Vec<u8>> = alloc::vec::Vec::new();
        let maintenant = crate::kernel::timer::monotonic_ms();

        for _ in 0..budget {
            // Anneau vide : insister ne fait rien arriver.
            let Some((_src, n)) = net::poll_ip(6, Some(self.dst), &mut rb) else {
                break;
            };
            let Some(h) = parse(&rb[..n]) else { continue };
            // Les deux ports : un service a plusieurs clients sur le sien.
            if (h.dport, h.sport) != (self.sport, self.dport) {
                differes.push(rb[..n].to_vec());
                continue;
            }
            if h.flags & RST != 0 {
                self.closed = true;
                self.peer_fin = true;
                self.rst_seen = true;
                break;
            }
            let plen = n - h.data_off;
            // L'ACK du pair libere la file d'emission et mesure le RTT. Un
            // segment de donnees qui le repete n'est pas un doublon.
            if h.flags & ACK != 0 {
                let fenetre = if h.flags & SYN != 0 { h.fenetre as u32 } else { self.reception.fenetre_pair(h.fenetre) };
                self.emission.recoit(h.ack, plen > 0, fenetre, maintenant);
            }
            if plen > 0 {
                let attendu = h.seq == self.reception.ack();
                let trou = self.reception.trou();
                self.reception.accepte(h.seq, &rb[h.data_off..n]);
                dus += 1;
                // Hors sequence, ou trou en cours : le pair doit le savoir tout
                // de suite, un ACK par segment.
                if dus >= 2 || !attendu || trou {
                    self.emet(ACK);
                    dus = 0;
                }
            }
            if h.flags & FIN != 0 && h.seq.wrapping_add(plen as u32) == self.reception.ack() {
                self.reception.fin();
                self.peer_fin = true;
                self.fin_seen = true;
                self.emet(ACK);
                dus = 0;
            }
        }
        if dus != 0 { self.emet(ACK); }

        for segment in differes {
            net::depose_en_attente(6, self.dst, &segment);
        }

        self.renvoie_si_besoin(maintenant);
    }

    /// Renvoie ce que la file reclame : trou signale par trois ACK purs, ou
    /// echeance du RTO. Appele a chaque pompe -- donc toutes les deux
    /// millisecondes tant que l'application attend sur `poll`.
    fn renvoie_si_besoin(&mut self, maintenant: u64) {
        if self.closed || self.rst_seen { return; }
        match self.emission.sonde(maintenant) {
            Sonde::Rien => {}
            Sonde::Envoie => {
                // Un numero deja acquitte : il doit y repondre, sans rien recevoir.
                let mut seg = [0u8; 20];
                let l = build(&mut seg, &self.dst, self.sport, self.dport, self.seq.wrapping_sub(1), self.reception.ack(), ACK,
                              self.reception.fenetre(), &[]);
                net::send_ip_immediat(self.dst, 6, &seg[..l]);
            }
            Sonde::Abandon => return self.abandonne(),
        }
        if self.emission.vide() { return; }
        let (dst, sport, dport, ack) = (self.dst, self.sport, self.dport, self.reception.ack());
        let fenetre = self.reception.fenetre();
        let bilan = self.emission.renvoie(maintenant, |seq, charge| {
            let mut seg = [0u8; 1600];
            let l = build(&mut seg, &dst, sport, dport, seq, ack, PSH | ACK, fenetre, charge);
            net::send_ip_immediat(dst, 6, &seg[..l])
        });
        if bilan.renvoyes != 0 || bilan.abandon {
            retransmission::note_socket_renvoi(&bilan);
        }
        if bilan.abandon { self.abandonne(); }
    }

    /// Le pair ne repond plus : le dire, a l'application comme a lui, plutot que
    /// d'attendre en silence. Les lectures rendront la fin du flux.
    fn abandonne(&mut self) {
        self.rompt();
        self.abandonnee = true;
        self.peer_fin = true;
    }

    /// Attend qu'au moins `want` octets soient disponibles (ou FIN/timeout).
    /// Renvoie true si `rx.len() >= want`.
    ///
    /// Patient : tolere un aller-retour reseau complet (la reponse applicative
    /// arrive apres un RTT, contrairement au flight de handshake qui suit
    /// immediatement le ServerHello).
    pub fn fill(&mut self, want: usize) -> bool {
        use crate::kernel::timer;
        // Timeout base sur l'horloge PIT (avance via IRQ0, independamment du
        // niveau d'optimisation) : abandonne apres ~3 s SANS progres. La date
        // limite est repoussee a chaque octet recu, donc les gros transferts
        // par morceaux ne sont jamais coupes.
        let deadline = 3 * timer::TICKS_PER_SECOND.max(1);
        let mut last = timer::ticks();
        while self.rx().len() < want && !self.peer_fin && !self.closed {
            let before = self.rx().len();
            self.pump(100_000);
            if self.rx().len() != before {
                last = timer::ticks();
            } else if timer::ticks().wrapping_sub(last) >= deadline {
                break;
            } else {
                // Trois secondes d'attente sur l'horloge, sans jamais rendre le
                // gros verrou, gelaient tous les autres CPU -- la meme panne de
                // vivacite que l'attente ARP. `attente_cedante` suspend la
                // profondeur COMPLETE du verrou externe avant de dormir un
                // tick, et ne restaure que celle-la au reveil.
                //
                // Sur : depuis que `sys_recvfrom` pompe lui-meme, `fill` n'est
                // plus appele que depuis la poignee de main TLS, qui possede sa
                // `TcpConn` en propre et ne tient aucun verrou tournant.
                net::attente_cedante();
            }
        }
        self.rx().len() >= want
    }

    /// Consomme `n` octets en tete du tampon de reception.
    pub fn take(&mut self, n: usize) -> Vec<u8> {
        let out = self.reception.rx.prend(n);
        if !self.closed && !self.peer_fin && self.reception.a_rouvrir() { self.emet(ACK); }
        out
    }

    /// Ferme la connexion (FIN).
    pub fn close(&mut self) {
        if self.closed { return; }
        self.oublie(false);
        self.emet(FIN | ACK);
    }

    /// Arrete tout, sans attendre : l'autre l'apprend aussitot, meme en plein envoi.
    pub fn rompt(&mut self) {
        if self.closed { return; }
        // Le numero qu'il attend, pas celui ou nous en sommes : au-dela de sa
        // fenetre, il ecarterait le RST.
        if !self.emission.vide() { self.seq = self.emission.snd_una; }
        self.oublie(true);
        self.emet(RST | ACK);
    }

    /// A appeler avant d'emettre le dernier mot ([`Fermees::ferme`]).
    fn oublie(&mut self, rompue: bool) {
        self.closed = true;
        let arret = Arret { seq: self.seq.wrapping_add(!rompue as u32), ack: self.reception.ack(), rompue, pair_fini: self.peer_fin };
        FERMEES.lock().ferme((self.dst, self.dport, self.sport), arret, crate::kernel::timer::monotonic_ms());
        DES_FERMEES.store(true, Ordering::Release);
    }
}

static FERMEES: SpinLock<Fermees> = SpinLock::new(Fermees::neuves());
/// Evite un verrou par segment quand rien n'a ete ferme.
static DES_FERMEES: AtomicBool = AtomicBool::new(false);
/// Reponses a emettre, hors du verrou de reception. Bornee : l'autre renverra.
static A_REPONDRE: SpinLock<Vec<(Ipv4Addr, u16, u16, Reponse)>> = SpinLock::new(Vec::new());

/// Un segment pour une connexion que nous avons fermee ? Appele sous le verrou de
/// reception ; [`repond_aux_orphelins`] emet la reponse.
pub fn orphelin(src: Ipv4Addr, segment: &[u8]) -> bool {
    if !DES_FERMEES.load(Ordering::Acquire) { return false; }
    let Some(h) = parse(segment) else { return false };
    let reponse = {
        let mut f = FERMEES.lock();
        let r = f.voit((src, h.sport, h.dport), h.flags, h.seq, h.ack, (segment.len() - h.data_off) as u32, crate::kernel::timer::monotonic_ms());
        DES_FERMEES.store(!f.vides(), Ordering::Release);
        r
    };
    let Some(reponse) = reponse else { return false };
    let mut file = A_REPONDRE.lock();
    if file.len() < 32 { file.push((src, h.dport, h.sport, reponse)); }
    true
}

pub fn repond_aux_orphelins() {
    if !DES_FERMEES.load(Ordering::Acquire) { return; }
    let mut file = core::mem::take(&mut *A_REPONDRE.lock());
    file.extend(FERMEES.lock().a_redire(crate::kernel::timer::monotonic_ms()).into_iter().map(|((ip, eux, nous), r)| (ip, nous, eux, r)));
    for (dst, sport, dport, reponse) in file {
        let (seq, ack, drapeaux) = match reponse {
            Reponse::Rompt { seq } => (seq, 0, RST),
            Reponse::Acquitte { seq, ack } => (seq, ack, ACK),
            Reponse::Finit { seq, ack } => (seq, ack, FIN | ACK),
        };
        let mut seg = [0u8; 20];
        let l = build(&mut seg, &dst, sport, dport, seq, ack, drapeaux, 0, &[]);
        net::send_ip_immediat(dst, 6, &seg[..l]);
    }
}

/// BOUCHAUD_TCP_FIN_A_LA_FERMETURE_V1 : `close()` et la mort d'un programme
/// laissaient tomber la connexion sans un mot. En face, elle restait ouverte
/// jusqu'a son propre delai de garde.
impl Drop for TcpConn {
    fn drop(&mut self) { self.close(); }
}
