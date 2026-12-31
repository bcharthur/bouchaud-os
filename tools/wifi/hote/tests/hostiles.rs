//! La poignee de main WPA2, l'appairage et la liaison Bluetooth LE face a un pair
//! qui ment. Suite de `tools/fuzz/test_radio_fuzz.rs`, pour ce qui a besoin d'AES.
use wifi_hote::{ccmp, eapol, smp};

struct Alea(u64);
impl Alea {
    fn n(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn sous(&mut self, n: usize) -> usize { (self.n() % n.max(1) as u64) as usize }
    fn octet(&mut self) -> u8 { match self.sous(5) { 0 => 0, 1 => 0xFF, 2 => 0x80, _ => self.n() as u8 } }
    fn octets(&mut self, n: usize) -> Vec<u8> { (0..n).map(|_| self.octet()).collect() }
    fn au_plus(&mut self, n: usize) -> Vec<u8> { let n = self.sous(n + 1); self.octets(n) }
    fn abime(&mut self, m: &mut Vec<u8>) {
        match self.sous(3) {
            0 if !m.is_empty() => { let n = self.sous(m.len()); m.truncate(n); }
            1 => { let q = self.au_plus(20); m.extend(q); }
            _ if !m.is_empty() => { let i = self.sous(m.len()); m[i] = self.octet(); }
            _ => {}
        }
    }
}

/// Sans la cle, un faux point d'acces n'obtient jamais une session etablie.
#[test]
fn un_faux_point_d_acces_n_etablit_rien() {
    let mut a = Alea(0x5EED);
    for _ in 0..3_000 {
        let mut d = eapol::Demandeur::new([9; 32], [1; 6], [2; 6], eapol::ie_rsn_wpa2_psk(), eapol::ie_rsn_wpa2_psk(), [3; 32]);
        for _ in 0..12 {
            let nonce: [u8; 32] = a.octets(32).try_into().unwrap();
            let kck: [u8; 16] = a.octets(16).try_into().unwrap();
            let donnees = a.au_plus(120);
            let info = [0x008A, 0x13CA, 0x1382, a.n() as u16][a.sous(4)];
            let mut m = eapol::construit_pour_banc(info, a.sous(4) as u64, &nonce, &donnees, (a.sous(2) == 0).then_some(&kck));
            if a.sous(3) == 0 { a.abime(&mut m); }
            let _ = d.recoit(&m);
            assert!(!d.etabli(), "etabli sans connaitre la cle");
        }
        let q = a.au_plus(200);
        let _ = eapol::trouve_gtk(&q);
        let _ = ccmp::lit_entete(&q);
        let _ = ccmp::desenveloppe_cle(&kek(&mut a), &q);
    }
}

fn kek(a: &mut Alea) -> [u8; 16] { a.octets(16).try_into().unwrap() }

/// Un appairage force ne donne une cle qu'apres la confirmation juste.
#[test]
fn un_appairage_hostile_ne_donne_pas_de_cle() {
    let mut a = Alea(0xB1E);
    for _ in 0..5_000 {
        let mut s = smp::Smp::new([1; 6], 0, [2; 6], 1, [4; 16]);
        s.demarre();
        for _ in 0..10 {
            let op = a.sous(16) as u8;
            let n = [6, 16, a.sous(30)][a.sous(3)];
            let r = s.recoit(&[&[op][..], &a.octets(n)].concat());
            assert!(r.stk.is_none() && s.ltk.is_none(), "une cle sans confirmation juste");
            assert!(r.envoyer.len() <= 4);
        }
        s.recoit(&[]);
    }
}
