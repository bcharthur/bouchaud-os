const SECTOR_SIZE: usize = 512;
include!("../../src/fs/persistance/ecrit_contenu.rs");

#[test]
fn prefixe_emprunte_et_dernier_secteur_complete() {
    for taille in [0, 1, 511, 512, 513, 1023, 1024, 3 * 1024 * 1024 + 1] {
        let donnees: Vec<u8> = (0..taille).map(|i| (i % 251 + 1) as u8).collect();
        let mut prochain = 56;
        let mut lus = 0;
        let mut copies = 0;
        assert!(ecrit_contenu(56, &donnees, |lba, n, octets| {
            assert_eq!(lba, prochain);
            assert_eq!(octets.len(), n * SECTOR_SIZE);
            let utiles = octets.len().min(taille - lus);
            assert_eq!(&octets[..utiles], &donnees[lus..lus + utiles]);
            assert!(octets[utiles..].iter().all(|&b| b == 0));
            if utiles == octets.len() {
                assert_eq!(octets.as_ptr(), donnees[lus..].as_ptr());
            } else {
                assert_eq!(octets.len(), SECTOR_SIZE);
                copies += utiles;
            }
            prochain += n as u64;
            lus += utiles;
            n
        }));
        assert_eq!((lus, copies), (taille, taille % SECTOR_SIZE));
    }
}

#[test]
fn arret_des_la_premiere_ecriture_courte() {
    for panne in 1..=2 {
        let mut appels = 0;
        assert!(!ecrit_contenu(56, &[0; 1025], |_, n, _| {
            appels += 1;
            if appels == panne { n - 1 } else { n }
        }));
        assert_eq!(appels, panne);
    }
}
