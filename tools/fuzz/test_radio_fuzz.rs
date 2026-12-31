//! Ce qui arrive par les airs, ou dans un fichier d'inconnu, lu par le noyau.
//!
//! Une clef USB se branche ; une trame Wi-Fi ou Bluetooth arrive de la rue. Ici
//! le hasard ne suffit pas : l'appareil d'en face suit le protocole, puis ment
//! (longueurs, numeros, repetitions). Exigences : aucune panique, aucune boucle
//! sans fin, aucune memoire que l'autre cote fait grossir a volonte.
//!
//! Le chiffrement et la poignee de main WPA2 : `tools/wifi/hote/tests/hostiles.rs`.
//! La graine vient de `BOUCHAUD_PROP_SEED`.
#![allow(dead_code)]
extern crate alloc;

#[path = "../../userland/services/bluetoothd/src/att.rs"]
mod att;
#[path = "../../userland/services/bluetoothd/src/enceinte.rs"]
mod enceinte;
#[path = "../../userland/services/bluetoothd/src/hci.rs"]
mod hci;
#[path = "../../userland/services/bluetoothd/src/l2cap.rs"]
mod l2cap;
#[path = "../../userland/services/bluetoothd/src/sbc.rs"]
mod sbc;
#[path = "../../userland/services/wifid/src/trame.rs"]
mod trame;
#[path = "../../userland/services/wifid/src/protocole.rs"]
mod protocole;
#[path = "../../src/net/wifi/memoire.rs"]
mod memoire;
#[path = "../../src/drivers/network/iwx/regs.rs"]
mod regs;
#[path = "../../src/drivers/network/iwx/fw.rs"]
mod fw;
#[path = "../../src/drivers/network/iwx/cmd.rs"]
mod cmd;
#[path = "../../userland/services/wifid/src/proto.rs"]
mod proto;
#[path = "../../src/drivers/network/iwx/carte.rs"]
mod carte;
#[path = "../../userland/services/wifid/src/scan.rs"]
mod scan;
#[path = "../../userland/services/wifid/src/assoc.rs"]
mod assoc;
#[path = "../../userland/services/wifid/src/nvm.rs"]
mod nvm;
#[path = "../../src/net/application/dhcp/options.rs"]
mod options;
#[path = "../../src/net/transport/reception.rs"]
mod reception;
#[path = "../../src/net/encoding/inflate.rs"]
pub mod inflate_reel;
#[path = "../../userland/libs/image/png.rs"]
mod png;

/// Les chemins que `png` nomme dans le noyau.
mod net {
    pub use crate::inflate_reel as inflate;
    pub mod encoding { pub use crate::inflate_reel as inflate; }
}

struct Alea(u64);
impl Alea {
    fn neuf(sel: u64) -> Self {
        let g: u64 = std::env::var("BOUCHAUD_PROP_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        Self((g ^ sel).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn n(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn sous(&mut self, n: usize) -> usize { (self.n() % n.max(1) as u64) as usize }
    fn oui(&mut self, sur: usize) -> bool { self.sous(sur) == 0 }
    fn octet(&mut self) -> u8 { match self.sous(6) { 0 => 0, 1 => 0xFF, 2 => 1, 3 => 0x7F, 4 => 0x80, _ => self.n() as u8 } }
    fn octets(&mut self, n: usize) -> Vec<u8> { (0..n).map(|_| self.octet()).collect() }
    fn au_plus(&mut self, n: usize) -> Vec<u8> { let n = self.sous(n + 1); self.octets(n) }
    /// Abime un message juste : octets changes, coupe, rallonge.
    fn abime(&mut self, m: &mut Vec<u8>) {
        for _ in 0..self.sous(4) {
            match self.sous(4) {
                0 if !m.is_empty() => { let n = self.sous(m.len()); m.truncate(n); }
                1 => { let q = self.au_plus(12); m.extend(q); }
                _ if !m.is_empty() => { let i = self.sous(m.len()); m[i] = self.octet(); }
                _ => {}
            }
        }
    }
}

const TOURS: usize = 1500;

// --- Bluetooth ---------------------------------------------------------------------

#[test]
fn les_evenements_du_controleur_ne_paniquent_jamais() {
    let mut a = Alea::neuf(0xB1);
    let (mut r, mut l) = (hci::Remontage::new(), l2cap::Reassemblage::new());
    for _ in 0..TOURS * 4 {
        let mut m = a.au_plus(80);
        if m.len() >= 2 && a.oui(2) { m[1] = (m.len() - 2) as u8; }
        let _ = hci::decode(&m);
        let _ = hci::nom_annonce(&m);
        let paquet = [0, 16, 64, 512][a.sous(4)];
        if let Some(e) = r.recoit(a.oui(2), &m, paquet) { let _ = l.recoit(&e); }
        let _ = l.recoit(&m);
    }
}

/// Un clavier Bluetooth LE hostile. La decouverte finit, quoi qu'il reponde.
#[test]
fn la_decouverte_d_un_clavier_hostile_finit_toujours() {
    let mut a = Alea::neuf(0xB2);
    for tour in 0..TOURS {
        let mut h = att::Hogp::new();
        let mut echanges = 0;
        // Un tour sur quatre, il repond toujours la meme chose.
        let tetu = tour % 4 == 0;
        let numero = a.n() as u16;
        while let Some(req) = h.prochaine_requete() {
            echanges += 1;
            assert!(echanges < 70_000, "decouverte sans fin");
            let curseur = u16::from_le_bytes([*req.get(1).unwrap_or(&0), *req.get(2).unwrap_or(&0)]);
            let mut p = match req[0] {
                0x10 => vec![0x11, 6],
                0x08 => vec![0x09, 7],
                0x04 => vec![0x05, 1],
                0x12 => vec![0x13],
                _ => vec![0x01],
            };
            for _ in 0..1 + a.sous(3) {
                let n = if tetu { numero } else if a.oui(3) { a.n() as u16 } else { curseur.wrapping_add(a.sous(3) as u16) };
                let (n, f) = (n.to_le_bytes(), if a.oui(2) { [0xFF, 0xFF] } else { curseur.wrapping_add(4).to_le_bytes() });
                match req[0] {
                    0x10 => p.extend([n[0], n[1], f[0], f[1], if a.oui(8) { 0x12 } else { 0 }, 0x18]),
                    0x08 => p.extend([n[0], n[1], 0x12, n[0], n[1], [0x22, 0x33, 0x4E][a.sous(3)], 0x2A]),
                    0x04 => p.extend([n[0], n[1], [2, 0][a.sous(2)], 0x29]),
                    _ => {}
                }
            }
            if !tetu && a.oui(6) { a.abime(&mut p); }
            h.recoit(&p);
            // Une reponse que rien n'attend : ignoree.
            if !tetu && a.oui(5) { let q = a.au_plus(30); h.recoit(&q); }
        }
        assert!(h.commandes_sans_reponse.len() <= 256, "l'appareil fait grossir la file");
    }
}

/// Une enceinte hostile : elle connait l'automate et lui repond presque juste.
#[test]
fn une_enceinte_hostile_ne_bloque_ni_ne_remplit_la_machine() {
    const PAIR: [u8; 6] = [1, 2, 3, 4, 5, 6];
    const FIL: [u8; 6] = [6, 5, 4, 3, 2, 1];
    let evt = |code: u8, c: Vec<u8>| { let mut v = vec![code, c.len() as u8]; v.extend(c); v };
    let mut a = Alea::neuf(0xB3);
    let mut jouees = 0;
    for _ in 0..TOURS / 2 {
        let tailles = a.au_plus(7);
        let mut e = enceinte::Enceinte::appelle(PAIR, a.oui(2).then_some([7; 16]), &tailles);
        let mut transaction = 0u8;
        let mut attendu = 1u8;
        let mut canal = 0x40u8;
        let mut id = 1u8;
        let genereuse = a.oui(2);
        for _ in 0..400 {
            // Ce que la machine vient de dire guide la reponse.
            let mut lus = 0;
            while let Some(m) = e.envoi() {
                lus += 1;
                assert!(lus < 4096, "file sans fin");
                if let enceinte::Envoi::Acl(t) = m {
                    if t.len() > 9 && t[6] == 1 && t[7] == 0 { id = t[9]; if t[8] == 2 && t.len() > 14 { canal = t[14]; } }
                    else if t.len() > 9 { transaction = t[8] >> 4; attendu = t[9] & 0x3F; }
                }
            }
            let honnete = genereuse || a.oui(3);
            if a.oui(3) {
                let mut m = match a.sous(10) {
                    0 | 1 => evt(0x03, [&[0, 0x2A, 0][..], &FIL, &[1, 0]].concat()),
                    2 => evt(0x06, vec![if honnete { 0 } else { a.octet() }, 0x2A, 0]),
                    3 => evt(0x08, vec![0, 0x2A, 0, 1]),
                    4 => evt(0x13, vec![1, 0x2A, 0, a.octet(), a.octet()]),
                    5 => evt(0x17, FIL.to_vec()),
                    6 => evt(0x18, [&FIL[..], &a.octets(17)].concat()),
                    // Le controleur, lui, est honnete ou ment sur la taille de la cle.
                    8 => evt(0x0E, vec![1, 0x08, 0x14, 0, 0x2A, 0, if honnete { 16 } else { a.octet() }]),
                    7 => evt(0x33, [&FIL[..], &a.octets(4)].concat()),
                    _ => { let n = a.octet(); let c = a.au_plus(40); evt(n, c) }
                };
                if !honnete { a.abime(&mut m); }
                e.evenement(&m);
                continue;
            }
            let (cid, mut c) = if a.oui(2) {
                let etape = a.sous(3);
                let mut corps = match etape {
                    0 => vec![0x80, 0, canal, 0, 0, 0, 0, 0],
                    1 => vec![canal, 0, 0, 0, 1, 2, a.octet(), a.octet()],
                    _ => vec![canal, 0, 0, 0, 0, 0],
                };
                if !honnete { a.abime(&mut corps); }
                let code = if honnete { 3 + etape as u8 } else { a.sous(14) as u8 };
                let l = (corps.len() as u16).to_le_bytes();
                (1u16, [&[code, id, l[0], l[1]][..], &corps].concat())
            } else {
                let corps = match attendu {
                    1 => vec![4, 8, 8, 8],
                    2 => vec![1, 0, 7, 6, 0, 0, 0xFF, 0xFF, 2, a.octet()],
                    _ => a.au_plus(12),
                };
                (0x40, [&[transaction << 4 | if honnete { 2 } else { a.sous(4) as u8 }, attendu][..], &corps].concat())
            };
            if !honnete { a.abime(&mut c); }
            let plafond = [8, 48, 300][a.sous(3)];
            for mut t in l2cap::encode(0x2A, cid, &c, plafond) {
                if a.oui(30) { a.abime(&mut t); }
                e.acl(&t);
            }
            let trame = a.octets(sbc::longueur(e.bitpool()));
            if e.par_paquet() >= 1 && !e.engorgee() { e.joue(&trame, 1); }
        }
        jouees += (e.etat == enceinte::Etat::Joue) as usize;
    }
    println!("RADIO_FUZZ enceintes_arrivees_au_son={jouees}");
    assert!(jouees > 0, "le banc n'atteint plus le bout de l'automate : il ne prouve plus rien");
}

/// Elle inonde sans jamais rendre de credit : ce qu'on lui repond reste borne.
#[test]
fn une_enceinte_qui_inonde_ne_remplit_pas_la_memoire() {
    let mut e = enceinte::Enceinte::appelle([1, 2, 3, 4, 5, 6], None, &[]);
    e.evenement(&[0x03, 11, 0, 0x2A, 0, 6, 5, 4, 3, 2, 1, 1, 0]);
    let mut echos = Vec::new();
    for i in 0..200u8 { echos.extend([8, i, 0, 0]); }
    for _ in 0..2_000 { for t in l2cap::encode(0x2A, 1, &echos, 1000) { e.acl(&t); } }
    let mut file = 0;
    e.evenement(&[0x13, 5, 1, 0x2A, 0, 0xFF, 0xFF]);
    while e.envoi().is_some() { file += 1; }
    assert!(file <= 256, "{file} reponses en attente");
}

#[test]
fn une_recherche_d_enceintes_hostile_finit() {
    let mut a = Alea::neuf(0xB4);
    for _ in 0..TOURS {
        let mut r = enceinte::Recherche::default();
        for _ in 0..60 {
            let mut m = vec![[2, 0x22, 0x2F, 1, 7, 0x0F, 0x0E][a.sous(7)], 0];
            m.extend(a.au_plus(255));
            m[1] = (m.len() - 2) as u8;
            if a.oui(4) { a.abime(&mut m); }
            let _ = r.evenement(&m);
        }
    }
}

// --- Wi-Fi --------------------------------------------------------------------------

#[test]
fn les_trames_wifi_ne_paniquent_jamais() {
    let mut a = Alea::neuf(0xC1);
    for _ in 0..TOURS * 4 {
        let mut t = a.au_plus(400);
        if t.len() > 36 && a.oui(2) {
            t[0] = 0x80;
            // Une suite d'elements bien formes, puis abimee.
            t.truncate(36);
            for _ in 0..a.sous(8) { let v = a.au_plus(40); t.push([0, 3, 48, 221, 7][a.sous(5)]); t.push(v.len() as u8); t.extend(v); }
            if a.oui(3) { a.abime(&mut t); }
        }
        let _ = trame::decode_balise(&t, a.octet() as i8);
        let _ = assoc::decode_auth(&t, [1; 6]);
        let _ = assoc::decode_assoc_resp(&t, [1; 6]);
        let _ = assoc::trame_80211_vers_eth(&t);
        let _ = assoc::eth_vers_80211(&t, [1; 6], [2; 6], a.oui(2));
        let _ = memoire::decode(&t);
        let _ = proto::decode_alive(&t);
        let _ = scan::decode_fin_scan(&t);
        let _ = nvm::decode_nvm_get_info(&t, a.oui(2));
        // Le descripteur du firmware annonce la longueur de la trame.
        let mut d = a.octets(48);
        d[12] |= 0x43;
        let l = (t.len() + a.sous(3)) as u16;
        d[..2].copy_from_slice(&l.to_le_bytes());
        d.extend(&t);
        if let Some(r) = scan::decode_rx_mpdu(&d) {
            let _ = trame::decode_balise(&r.trame, r.rssi);
            let _ = assoc::trame_80211_vers_eth(&r.trame);
        }
    }
}

/// Une rue pleine de faux points d'acces : la liste reste courte, et le reseau le
/// plus proche y reste.
#[test]
fn mille_faux_points_d_acces_ne_remplissent_pas_la_liste() {
    let mut liste = Vec::new();
    let balise = |i: u32, ssid: &[u8], rssi: i8| {
        let mut t = vec![0u8; 36];
        t[0] = 0x80;
        t[16..20].copy_from_slice(&i.to_le_bytes());
        t.extend([0, ssid.len() as u8]);
        t.extend(ssid);
        trame::decode_balise(&t, rssi).unwrap()
    };
    for i in 0..50_000 { trame::fusionne(&mut liste, balise(i, &[b'x'; 32], -80)); }
    trame::fusionne(&mut liste, balise(1 << 30, b"chez moi", -40));
    assert!(liste.len() <= 256, "{} reseaux retenus", liste.len());
    assert!(liste.iter().any(|r| r.ssid == b"chez moi"));
}

// --- Reseau et fichiers ----------------------------------------------------------------

#[test]
fn bail_dhcp_et_options_tcp_hostiles() {
    let mut a = Alea::neuf(0xD1);
    for _ in 0..TOURS * 4 {
        let mut b = a.au_plus(600);
        if b.len() > 240 && a.oui(2) {
            b[0] = 2;
            b[236..240].copy_from_slice(&[99, 130, 83, 99]);
        }
        let _ = options::parse_reply(&b);
        let _ = reception::accord(&b);
        let mut r = reception::Reception::neuve(a.n() as u32, reception::accord(&a.au_plus(40)));
        for _ in 0..20 {
            let d = a.au_plus(300);
            let seq = r.ack().wrapping_add((a.sous(4000) as u32).wrapping_sub(2000));
            r.accepte(seq, &d);
            let _ = r.fenetre();
        }
    }
}

#[test]
fn une_image_hostile_est_refusee_ou_bornee() {
    let mut a = Alea::neuf(0xE1);
    let vraie = include_bytes!("../../src/assets/atelier/apps/notes-18.png");
    assert!(png::decode(vraie).is_some());
    for _ in 0..TOURS {
        let mut p = vraie.to_vec();
        a.abime(&mut p);
        // L'en-tete ment sur la taille.
        if a.oui(3) && p.len() > 24 { let v = a.octets(8); p[16..24].copy_from_slice(&v); }
        if let Some(i) = png::decode(&p) { assert_eq!(i.pixels.len(), i.largeur * i.hauteur); }
        let _ = inflate_reel::inflate(&a.au_plus(300), 1 << 16);
        let _ = inflate_reel::gzip_decode_verifie(&a.au_plus(300), 1 << 16);
    }
}
