//! BOUCHAUD_ATELIER_DURABLE_V1 -- le format de `/home/atelier`, par le code du noyau.
//!
//! Coupure injectee a CHAQUE ecriture d'une suite de transactions : l'etat
//! relu est toujours l'ancien ou le nouveau, contenus compris.

extern crate alloc;
#[path = "../../src/fs/atelier_format.rs"]
mod format;
use format::*;
use std::collections::BTreeMap;

type Disque = BTreeMap<u64, [u8; SECTEUR]>;

fn ecrit(d: &mut Disque, lba: u64, octets: &[u8], budget: &mut usize) -> bool {
    for (i, m) in octets.chunks(SECTEUR).enumerate() {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let mut s = [0; SECTEUR];
        s[..m.len()].copy_from_slice(m);
        d.insert(lba + i as u64, s);
    }
    true
}

fn lit(d: &Disque, lba: u64, octets: usize) -> Vec<u8> {
    let mut v = Vec::new();
    for i in 0..octets.div_ceil(SECTEUR) as u64 {
        v.extend_from_slice(d.get(&(lba + i)).unwrap_or(&[0; SECTEUR]));
    }
    v.truncate(octets);
    v
}

fn relit(d: &Disque) -> Option<(usize, Superbloc, Vec<Entree>)> {
    let (a, b) = (lit(d, EMPLACEMENTS[0], SECTEUR), lit(d, EMPLACEMENTS[1], SECTEUR));
    let Etat::Valide(i, s) = etat(&a, &b) else { return None };
    let t = lit(d, s.table_lba, s.table_octets as usize);
    assert_eq!(somme(&t), s.somme_table, "table dechiree sous un superbloc valide");
    Some((i, s, decode_table(&t, s.entrees as usize).expect("table")))
}

fn contenu(d: &Disque) -> BTreeMap<String, Vec<u8>> {
    relit(d).map_or(BTreeMap::new(), |(_, _, es)| {
        es.into_iter()
            .map(|e| {
                let c = lit(d, e.contenu.lba, e.contenu.octets as usize);
                assert_eq!(somme(&c), e.contenu.somme, "contenu ecrase : {}", e.chemin);
                (e.chemin, c)
            })
            .collect()
    })
}

/// Le contenu d'un etat d'avant, par la meme lecture que l'etat courant.
fn contenu_avant(d: &Disque, a: &Avant) -> BTreeMap<String, Vec<u8>> {
    let t = lit(d, a.table_lba, a.table_octets as usize);
    assert_eq!(somme(&t), a.somme_table, "table d'avant ecrasee");
    decode_table(&t, a.entrees as usize).unwrap().into_iter().map(|e| {
        let c = lit(d, e.contenu.lba, e.contenu.octets as usize);
        assert_eq!(somme(&c), e.contenu.somme, "contenu d'avant ecrase : {}", e.chemin);
        (e.chemin, c)
    }).collect()
}

fn etendues(d: &Disque, a: &Avant) -> Vec<(u64, u64)> {
    let t = lit(d, a.table_lba, a.table_octets as usize);
    let mut v: Vec<_> = decode_table(&t, a.entrees as usize).unwrap().iter()
        .map(|e| (e.contenu.lba, secteurs(e.contenu.octets as usize))).collect();
    v.push((a.table_lba, secteurs(a.table_octets as usize)));
    v
}

/// La transaction du noyau : reprend les etendues inchangees, ecrit le reste.
fn transaction(d: &mut Disque, voulu: &BTreeMap<String, Vec<u8>>, budget: usize) -> bool {
    transaction_a(d, voulu, budget, 0)
}

fn transaction_a(d: &mut Disque, voulu: &BTreeMap<String, Vec<u8>>, mut budget: usize, date: u64) -> bool {
    let avant = relit(d);
    let anciennes = avant.as_ref().map_or(Vec::new(), |x| x.2.clone());
    let mut occ: Vec<_> = anciennes.iter().map(|e| (e.contenu.lba, secteurs(e.contenu.octets as usize))).collect();
    if let Some((_, s, _)) = &avant {
        occ.push((s.table_lba, secteurs(s.table_octets as usize)));
    }
    let mut jours: Vec<Avant> = avant.as_ref().map_or(vec![], |x| x.1.avant.iter().copied().filter(|a| a.table_octets != 0).collect());
    let listes: Vec<_> = jours.iter().map(|a| etendues(d, a)).chain([occ]).collect();
    let mut a = Allocateur::depuis(etendues_uniques(listes.iter().map(Vec::as_slice))).expect("etendues disjointes");
    let mut es = Vec::new();
    for (chemin, c) in voulu {
        let connue = anciennes.iter().find(|e| &e.chemin == chemin && e.contenu.octets == c.len() as u64 && e.contenu.somme == somme(c));
        let etendue = match connue {
            Some(e) => e.contenu,
            None => {
                let lba = a.alloue(secteurs(c.len())).unwrap();
                if !ecrit(d, lba, c, &mut budget) {
                    return false;
                }
                Etendue { lba, octets: c.len() as u64, somme: somme(c) }
            }
        };
        es.push(Entree { chemin: chemin.clone(), dossier: false, mode: 0o600, uid: 0, gid: 0, mtime: 7, mtime_ns: 9, contenu: etendue });
    }
    let t = encode_table(&es).unwrap();
    let lba = a.alloue(secteurs(t.len())).unwrap();
    if !ecrit(d, lba, &t, &mut budget) {
        return false;
    }
    if let Some((_, s, _)) = avant.as_ref().filter(|_| date != 0 && avant_du(jours.last().map(|a| a.date), date)) {
        jours.push(s.comme_avant());
    }
    let dates: Vec<u64> = jours.iter().map(|a| a.date).collect();
    for i in avant_a_oublier(&dates, date).into_iter().rev() { jours.remove(i); }
    let mut cases = [Avant::default(); AVANT_MAX];
    cases[..jours.len()].copy_from_slice(&jours);
    let (place, generation) = avant.map_or((0, 1), |(i, s, _)| (1 - i, s.generation + 1));
    let s = Superbloc { generation, table_lba: lba, table_octets: t.len() as u32, entrees: es.len() as u32, somme_table: somme(&t), date, chiffree: false, avant: cases };
    ecrit(d, EMPLACEMENTS[place], &s.encode(), &mut budget)
}

#[test]
fn coupure_a_chaque_ecriture() {
    let etats: Vec<BTreeMap<String, Vec<u8>>> = (0..8u8)
        .map(|n| {
            (0..6u8)
                .filter(|f| (n + f) % 4 != 0)
                .map(|f| (format!("d/f{f}"), vec![n.wrapping_mul(f); 300 + 700 * ((n ^ f) as usize)]))
                .collect()
        })
        .collect();
    let mut d = Disque::new();
    let mut avant = BTreeMap::new();
    for voulu in &etats {
        let mut budget = 0;
        loop {
            let mut essai = d.clone();
            let fini = transaction(&mut essai, voulu, budget);
            let relu = contenu(&essai);
            if fini {
                assert_eq!(&relu, voulu);
                d = essai;
                break;
            }
            assert_eq!(relu, avant, "coupure apres {budget} secteurs");
            // Une coupure, puis la meme transaction rejouee entiere.
            assert!(transaction(&mut essai, voulu, usize::MAX));
            assert_eq!(&contenu(&essai), voulu);
            budget += 1;
        }
        avant = voulu.clone();
    }
}

#[test]
fn superblocs() {
    let s = |generation| Superbloc { generation, table_lba: 16, table_octets: 10, entrees: 1, somme_table: 3, date: 8, chiffree: false, avant: [Avant::default(); AVANT_MAX] };
    let (vide, a, b) = ([0; SECTEUR], s(4).encode(), s(5).encode());
    assert_eq!(etat(&vide, &vide), Etat::Neuf);
    assert_eq!(etat(&[0x55; SECTEUR], &vide), Etat::Neuf);
    assert_eq!(etat(&a, &b), Etat::Valide(1, s(5)));
    assert_eq!(etat(&b, &a), Etat::Valide(0, s(5)));
    let mut dechire = b;
    dechire[100] ^= 1;
    assert_eq!(etat(&a, &dechire), Etat::Valide(0, s(4)));
    assert_eq!(etat(&dechire, &vide), Etat::Abime);
    let hors = Superbloc { table_lba: ZONE_SECTEURS, ..s(9) };
    assert_eq!(Superbloc::decode(&hors.encode()), None);
}

#[test]
fn les_etats_d_avant_survivent_aux_ecritures_et_aux_coupures() {
    let (mut d, mut attendus) = (Disque::new(), BTreeMap::<u64, BTreeMap<String, Vec<u8>>>::new());
    let t0 = 1_800_000_000;
    for n in 0..40u64 {
        let voulu: BTreeMap<_, _> = (0..5u64).filter(|f| (n + f) % 4 != 0)
            .map(|f| (format!("f{f}"), vec![(n / (f + 1)) as u8; 200 + 600 * f as usize])).collect();
        let date = t0 + n * 1000;
        // Une coupure n'importe ou laisse l'etat commis et tous ceux d'avant.
        for budget in [0, 1, 3, 7] {
            let mut essai = d.clone();
            if transaction_a(&mut essai, &voulu, budget, date) { continue; }
            if let Some((_, s, _)) = relit(&essai) {
                for a in s.avant.iter().filter(|a| a.table_octets != 0) { assert_eq!(contenu_avant(&essai, a), attendus[&a.date]); }
            }
        }
        assert!(transaction_a(&mut d, &voulu, usize::MAX, date));
        attendus.insert(date, voulu);
        let s = relit(&d).unwrap().1;
        let jours: Vec<_> = s.avant.iter().filter(|a| a.table_octets != 0).collect();
        assert_eq!(jours.len(), (n as usize).min(AVANT_MAX));
        for a in &jours { assert_eq!(contenu_avant(&d, a), attendus[&a.date]); }
        assert!(jours.windows(2).all(|w| w[0].date < w[1].date));
    }
}

#[test]
fn quels_etats_d_avant_on_garde() {
    assert!(avant_du(None, 0) && avant_du(Some(100), 100 + AVANT_ECART_S) && !avant_du(Some(100), 99 + AVANT_ECART_S));
    assert!(avant_du(Some(100), 50), "une horloge qui recule n'arrete pas l'historique");
    assert_eq!(avant_a_oublier(&[], 5), Vec::<usize>::new());
    assert_eq!(avant_a_oublier(&[10, 10 + AVANT_AGE_MAX_S], 11 + AVANT_AGE_MAX_S), [0], "deux mois au plus");
    // Un mois, un etat par quart d'heure, comme une machine qui sert sans arret.
    let mut jours: Vec<u64> = Vec::new();
    let mut t = 1_800_000_000;
    for _ in 0..30 * 96 {
        jours.push(t);
        t += AVANT_ECART_S;
        for i in avant_a_oublier(&jours, t).into_iter().rev() { jours.remove(i); }
        assert!(jours.len() <= AVANT_MAX);
    }
    let ages: Vec<u64> = jours.iter().map(|d| t - d).collect();
    assert!(ages[AVANT_MAX - 1] <= AVANT_ECART_S, "le plus recent reste");
    assert!(ages.iter().filter(|a| **a <= 86_400).count() >= 4, "la journee est detaillee : {ages:?}");
    assert!(ages.iter().any(|a| (2 * 86_400..15 * 86_400).contains(a)), "la semaine passee aussi : {ages:?}");
    assert!(ages[0] > 20 * 86_400, "et le debut du mois : {ages:?}");
}

#[test]
fn un_noyau_d_avant_relit_la_zone() {
    // Il ecrivait des zeros la ou vont les etats d'avant, et n'y regarde pas.
    let s = Superbloc { generation: 1, table_lba: 16, table_octets: 10, entrees: 1, somme_table: 3, date: 0, chiffree: false, avant: [Avant::default(); AVANT_MAX] };
    assert!(s.encode()[36..SECTEUR - 4].iter().all(|o| *o == 0));
    let mut plein = s;
    plein.avant = core::array::from_fn(|i| Avant { date: i as u64 + 1, table_lba: 16 + 8 * i as u64, table_octets: 5, entrees: 2, somme_table: 9 });
    assert_eq!(Superbloc::decode(&plein.encode()), Some(plein));
    // Une case hors bornes s'oublie seule.
    let mut faux = plein;
    faux.avant[3].table_lba = ZONE_SECTEURS;
    let lu = Superbloc::decode(&faux.encode()).unwrap();
    assert_eq!((lu.avant[3], lu.avant[4]), (Avant::default(), plein.avant[4]));
}

#[test]
fn table_hostile() {
    let e = |chemin: &str, lba, octets| Entree {
        chemin: chemin.into(), dossier: false, mode: 0o644, uid: 1, gid: 2, mtime: 3, mtime_ns: 4,
        contenu: Etendue { lba, octets, somme: 5 },
    };
    let bonne = [e("a/b", 16, 10), e("é", 24, 0)];
    let t = encode_table(&bonne).unwrap();
    assert_eq!(decode_table(&t, 2).unwrap(), bonne);
    for n in 0..t.len() {
        assert!(decode_table(&t[..n], 2).is_none());
    }
    assert!(decode_table(&t, 1).is_none());
    for c in ["", "/a", "a//b", "../x", "a/..", "a/./b", "a\0"] {
        assert!(decode_table(&encode_table(&[e(c, 16, 1)]).unwrap(), 1).is_none(), "{c:?}");
    }
    for (lba, n) in [(0, 1), (17, 1), (ZONE_SECTEURS, 1), (16, u64::MAX), (u64::MAX - 7, 1)] {
        assert!(decode_table(&encode_table(&[e("a", lba, n)]).unwrap(), 1).is_none());
    }
}

#[test]
fn allocation() {
    let mut a = Allocateur::depuis(vec![(16, 8), (40, 16)]).unwrap();
    assert_eq!(a.alloue(16), Some(24));
    assert_eq!(a.alloue(1), Some(56));
    assert_eq!(a.alloue(ZONE_SECTEURS), None);
    assert!(Allocateur::depuis(vec![(16, 16), (24, 8)]).is_none());
    assert!(Allocateur::depuis(vec![(8, 8)]).is_none());
}

#[test]
fn cache_et_disposition() {
    let b = Bande { empreinte: [7; 32], octets: 99, rang: 12 };
    let s = b.encode();
    assert_eq!(Bande::decode(&s), Some(b));
    for i in 0..56 {
        let mut x = s;
        x[i] ^= 4;
        assert_eq!(Bande::decode(&x), None);
    }
    let vieille = Bande { empreinte: [8; 32], rang: 3, ..b };
    assert_eq!(bande_a_remplacer(&[Some(b), None, Some(b)], &|_| true), 1);
    assert_eq!(bande_a_remplacer(&[Some(b), Some(vieille)], &|_| false), 1);
    // La plus ancienne sert encore : une plus recente, inutile, cede.
    assert_eq!(bande_a_remplacer(&[Some(b), Some(vieille)], &|e| *e == [8; 32]), 0);
    assert_eq!(bande_a_remplacer(&[Some(b), Some(vieille)], &|_| true), 1);
    assert!(bande_lba(CACHE_BANDES) <= ZONE_DEBUT);
    // Le STATE du Trigkey, et la zone /persist de l'autre slot intacte.
    assert!(tient(995_885_711, 262_144));
    assert!(!tient(ZONE_DEBUT + ZONE_SECTEURS + 262_143, 262_144));
    assert_eq!(somme(b"123456789"), 0xCBF4_3926);
}

#[test]
fn identifiants_jamais_plus_larges_que_600() {
    assert_eq!(mode_identifiant(".claude/.credentials.json", false, 0o644), 0o600);
    assert_eq!(mode_identifiant(".config/gh/hosts.yml", false, 0o666), 0o600);
    assert_eq!(mode_identifiant(".claude", true, 0o755), 0o700);
    assert_eq!(mode_identifiant(".config/gh", true, 0o775), 0o700);
    // Un mode deja plus strict est conserve ; le reste n'est pas touche.
    assert_eq!(mode_identifiant(".codex/auth.json", false, 0o400), 0o400);
    assert_eq!(mode_identifiant("bouchaud-os/README.md", false, 0o644), 0o644);
    assert_eq!(mode_identifiant("projet/.claude", true, 0o755), 0o755);
}

#[test]
fn copies_en_clair_non_persistees() {
    assert!(copie_refusee(".git-credentials"));
    assert!(copie_refusee(".netrc"));
    assert!(!copie_refusee("projet/.netrc"));
    assert!(!copie_refusee(".config/gh/hosts.yml"));
}
