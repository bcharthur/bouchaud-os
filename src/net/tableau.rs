//! Mesures passives. Aucun paquet, nom, port ou identifiant n'est conservé.
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Default)]
pub struct Sens {
    trames: AtomicU64,
    octets: AtomicU64,
    ipv4: AtomicU64,
    ipv6: AtomicU64,
    arp: AtomicU64,
    tcp: AtomicU64,
    udp: AtomicU64,
    icmp: AtomicU64,
    autres: AtomicU64,
}
#[derive(Clone, Copy, Default)]
pub struct Flux {
    pub trames: u64,
    pub octets: u64,
    pub ipv4: u64,
    pub ipv6: u64,
    pub arp: u64,
    pub tcp: u64,
    pub udp: u64,
    pub icmp: u64,
    pub autres: u64,
}
impl Sens {
    const fn neuf() -> Self {
        Self {
            trames: AtomicU64::new(0),
            octets: AtomicU64::new(0),
            ipv4: AtomicU64::new(0),
            ipv6: AtomicU64::new(0),
            arp: AtomicU64::new(0),
            tcp: AtomicU64::new(0),
            udp: AtomicU64::new(0),
            icmp: AtomicU64::new(0),
            autres: AtomicU64::new(0),
        }
    }
    pub fn lit(&self) -> Flux {
        Flux {
            trames: self.trames.load(Relaxed),
            octets: self.octets.load(Relaxed),
            ipv4: self.ipv4.load(Relaxed),
            ipv6: self.ipv6.load(Relaxed),
            arp: self.arp.load(Relaxed),
            tcp: self.tcp.load(Relaxed),
            udp: self.udp.load(Relaxed),
            icmp: self.icmp.load(Relaxed),
            autres: self.autres.load(Relaxed),
        }
    }
    pub fn note(&self, t: &[u8]) {
        self.trames.fetch_add(1, Relaxed);
        self.octets.fetch_add(t.len() as u64, Relaxed);
        let mut i = 12;
        // Ethernet puis au plus deux balises 802.1Q / 802.1ad.
        for _ in 0..2 {
            if matches!(t.get(i..i + 2), Some([0x81, 0] | [0x88, 0xa8])) {
                i += 4;
            } else {
                break;
            }
        }
        let ip = t.get(i + 2..).unwrap_or_default();
        let proto = match t.get(i..i + 2) {
            Some([8, 6]) => {
                self.arp.fetch_add(1, Relaxed);
                return;
            }
            Some([8, 0])
                if ip.len() >= 20
                    && ip[0] >> 4 == 4
                    && (5..=ip.len() / 4).contains(&((ip[0] & 15) as usize)) =>
            {
                self.ipv4.fetch_add(1, Relaxed);
                ip[9]
            }
            Some([0x86, 0xdd]) if ip.len() >= 40 && ip[0] >> 4 == 6 => {
                self.ipv6.fetch_add(1, Relaxed);
                ip[6]
            }
            _ => {
                self.autres.fetch_add(1, Relaxed);
                return;
            }
        };
        // Protocole annoncé, sans parcourir les extensions ni les données.
        match proto {
            6 => &self.tcp,
            17 => &self.udp,
            1 | 58 => &self.icmp,
            _ => return,
        }
        .fetch_add(1, Relaxed);
    }
}
pub static RX: Sens = Sens::neuf();
pub static TX: Sens = Sens::neuf();

macro_rules! mesures {
    ($($nom:ident),*)=>{
        #[allow(non_camel_case_types)]
        #[repr(usize)]
        pub enum Mesure { $($nom,)* Fin }
        static VALEURS:[AtomicU64;Mesure::Fin as usize]=[const{AtomicU64::new(0)};Mesure::Fin as usize];
        impl Mesure {
            pub fn ajoute(self,n:u64){VALEURS[self as usize].fetch_add(n,Relaxed);}
            pub fn note(self){self.ajoute(1);}
            pub fn lit(self)->u64{VALEURS[self as usize].load(Relaxed)}
        }
    }
}
mesures!(
    TlsOk,
    TlsErreur,
    Confiance,
    Reemploi,
    H2,
    DnsOk,
    DnsErreur,
    DnsCache,
    DecodeOk,
    DecodeErreur,
    Compresse,
    Decompresse,
    Http,
    OctetsHttp,
    Https,
    VideHttps,
    OctetsHttps
);

pub fn debit(avant: u64, apres: u64, ms: u64) -> Option<u64> {
    let delta = apres.checked_sub(avant)?;
    delta.saturating_mul(1000).checked_div(ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trames() {
        let s = Sens::neuf();
        let mut t = [0u8; 64];
        t[12] = 8;
        t[14] = 0x45;
        t[23] = 6;
        s.note(&t);
        t[23] = 17;
        s.note(&t);
        t[13] = 6;
        s.note(&t);
        t[12..23].copy_from_slice(&[0x88, 0xa8, 0, 0, 0x81, 0, 0, 0, 0x86, 0xdd, 0x60]);
        t[28] = 58;
        s.note(&t);
        let f = s.lit();
        assert_eq!(
            (f.trames, f.octets, f.arp, f.ipv4, f.ipv6, f.tcp, f.udp, f.icmp, f.autres),
            (4, 256, 1, 2, 1, 1, 1, 1, 0)
        );
    }
    #[test]
    fn tronque() {
        let s = Sens::neuf();
        let mut t = [0; 64];
        t[12] = 8;
        t[14] = 0x45;
        for i in 0..34 {
            s.note(&t[..i]);
        }
        assert_eq!(s.lit().autres, 34);
    }
    #[test]
    fn intervalles() {
        assert_eq!(debit(30, 90, 1500), Some(40));
        assert_eq!(debit(2, 1, 20), None);
        assert_eq!(debit(1, 1, 0), None);
    }
}
