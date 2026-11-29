// Disk I/O for an immutable transaction snapshot. Runs at BKL depth 0.

fn synchronise_snapshot(entrees: Vec<SnapshotEntree>) -> i64 {
    // AUCUNE ZONE N'EST PAS UN ECHEC D'ECRITURE.
    //
    // # Ce que la confusion a coute
    //
    // L'ecran d'extinction de la session physique du 17 septembre titrait
    // « Sauvegarde incomplete » sur une archive PARFAITE -- `draine=1
    // marque=1 sync=1`, quatre mille cinq cents enregistrements poses, zero
    // perdu. Le seul echec etait cette ligne, et elle disait « ECHEC d
    // ecriture, /persist n'est PAS a jour » sur une machine qui n'a
    // simplement pas de zone de persistance : le Stage 2 a cle unique n'en
    // demande aucune, et le dit lui-meme.
    //
    // Annoncer une panne la ou il n'y a rien a ecrire, c'est envoyer chercher
    // un defaut qui n'existe pas -- et, pire ici, faire douter d'une trace qui
    // etait intacte.
    let base = match debut() {
        Some(base) => base,
        None => {
            oublie_le_disque();
            return SANS_ZONE;
        }
    };
    if entrees.len() > ENTREES_MAX { oublie_le_disque(); return -1; }

    // BOUCHAUD_C5_COMMIT_AB_V1
    //
    // On ecrit dans la demi-zone INACTIVE. Celle dont depend le systeme monte
    // n'est pas touchee : une coupure ici n'abime que du contenu dont personne
    // ne depend, et le superbloc courant continue de designer l'ancien etat.
    let courant = superbloc_courant(base);
    let (emplacement, demi_prevue, generation) = prochain(courant);
    // La demi-zone doit preserver un eventuel etat V1 encore vivant : sur un
    // disque V1, la demi-zone 0 recouvre sa table des sa premiere ecriture,
    // alors que l'en-tete V1 dit toujours « valide ».
    let Some(demi) = demi_sure(demi_prevue) else {
        crate::kernel::dmesg::log(
            "persistance: contenu V1 trop grand pour une demi-zone, migration refusee");
        oublie_le_disque();
        return -1;
    };

    let secteurs_table = secteurs_table_utiles(entrees.len());
    let mut table = vec![0u8; secteurs_table * SECTOR_SIZE];
    let mut secteur = base + contenu_demi(demi);
    let fin_zone = base + fin_demi(demi);
    // Ne garder aucune ancienne entree de cette demi-zone en cas d'echec.
    // Les comparaisons de contenu s'executent hors SpinLock, sous TRANSACTION.
    let ancien = core::mem::take(&mut DISQUE.lock()[demi as usize]);
    let nombre_entrees = entrees.len();
    let mut nouveau = Vec::with_capacity(entrees.len());
    let mut octets_cache = 0;
    let mut ecrites = 0usize;
    let mut sautees = 0usize;

    for (index, entree) in entrees.into_iter().enumerate() {
        let octets = entree.chemin.as_bytes();
        if octets.len() >= CHEMIN_MAX { oublie_le_disque(); return -1; }
        let longueur = entree.contenu.len();
        let debut_entree = index * TAILLE_ENTREE;
        table[debut_entree..debut_entree + octets.len()].copy_from_slice(octets);
        ecrit_u64(&mut table[debut_entree + CHEMIN_MAX..debut_entree + CHEMIN_MAX + 8], longueur as u64);
        entree.meta.encode(&mut table[debut_entree + DEBUT_META..debut_entree + TAILLE_ENTREE]);

        let secteurs = ((longueur + SECTOR_SIZE - 1) / SECTOR_SIZE) as u64;
        if secteur + secteurs > fin_zone { oublie_le_disque(); return -1; }

        let comparaison = crate::kernel::timer::monotonic_ns();
        let identique = ancien.get(index).and_then(Option::as_ref).is_some_and(|connu| {
            connu.secteur == secteur && connu.chemin == entree.chemin && connu.contenu == entree.contenu
        });
        // Ancien nom de compteur conserve pour les analyseurs existants.
        TX_HASH_NS.fetch_add(crate::kernel::timer::monotonic_ns().saturating_sub(comparaison), Ordering::Relaxed);

        if secteurs != 0 {
            if identique {
                sautees += 1;
            } else {
                let longueur_disque = secteurs as usize * SECTOR_SIZE;
                let tampon = if longueur == longueur_disque {
                    alloc::borrow::Cow::Borrowed(entree.contenu.as_slice())
                } else {
                    let mut contenu = Vec::with_capacity(longueur_disque);
                    contenu.extend_from_slice(&entree.contenu);
                    contenu.resize(longueur_disque, 0);
                    alloc::borrow::Cow::Owned(contenu)
                };
                let io_start = crate::kernel::timer::monotonic_ns();
                let ecrits = volume_ecrit(secteur, secteurs as usize, &tampon);
                TX_IO_NS.fetch_add(crate::kernel::timer::monotonic_ns().saturating_sub(io_start), Ordering::Relaxed);
                if ecrits != secteurs as usize { oublie_le_disque(); return -1; }
                TX_BYTES.fetch_add(longueur as u64, Ordering::Relaxed);
                ecrites += 1;
            }
        }
        if secteurs != 0 && longueur <= CACHE_OCTETS_PAR_DEMI - octets_cache {
            octets_cache += longueur;
            nouveau.push(Some(SurDisque { chemin: entree.chemin, secteur, contenu: entree.contenu }));
        } else {
            nouveau.push(None);
        }
        secteur += secteurs;
    }

    if secteurs_table != 0 {
        let io_start = crate::kernel::timer::monotonic_ns();
        let ok = volume_ecrit(base + debut_demi(demi), secteurs_table, &table)
            == secteurs_table;
        TX_IO_NS.fetch_add(crate::kernel::timer::monotonic_ns().saturating_sub(io_start), Ordering::Relaxed);
        if !ok { oublie_le_disque(); return -1; }
    }

    // LA BARRIERE. L'ordre -- contenu, table, superbloc -- est le bon, et il ne
    // vaut rien face a un cache d'ecriture : un disque a le droit de rendre la
    // main avant que les octets soient sur le plateau. Une coupure pourrait
    // alors laisser le SUPERBLOC sur le plateau et le contenu qu'il designe
    // encore en cache, c'est-a-dire un etat coherent en apparence qui pointe
    // vers des secteurs jamais ecrits.
    //
    // Sans confirmation de durabilite, ne publie pas le superbloc.
    // P13_FSYNC_PHASE_V6: retain the mandatory durability barrier.
    let barrier_start = crate::kernel::timer::monotonic_ns();
    let contenu_durable = volume_barriere();
    let barrier_ns = crate::kernel::timer::monotonic_ns().saturating_sub(barrier_start);
    TX_BARRIER_NS.fetch_add(barrier_ns, Ordering::Relaxed);
    TX_BARRIER_MAX_NS.fetch_max(barrier_ns, Ordering::Relaxed);
    if !contenu_durable { oublie_le_disque(); return -1; }

    // LE COMMIT. Un seul secteur, ecrit dans l'emplacement de superbloc que le
    // montage courant n'utilise PAS. Tant qu'il n'a pas ete ecrit, le systeme
    // monte reste l'ancien -- entierement, jamais a moitie. Et s'il est
    // dechire, sa somme de controle le rejette et l'ancien reste le bon.
    let mut secteur_superbloc = vec![0u8; SECTOR_SIZE];
    let nouveau_superbloc = Superbloc {
        generation,
        demi,
        entrees: nombre_entrees as u32,
        secteurs_contenu: secteur.saturating_sub(base + contenu_demi(demi)),
        somme_table: somme_controle(&table),
    };
    if !nouveau_superbloc.encode(&mut secteur_superbloc) {
        oublie_le_disque();
        return -1;
    }
    let io_start = crate::kernel::timer::monotonic_ns();
    let commit_ok = volume_ecrit(base + emplacement as u64, 1, &secteur_superbloc) == 1;
    TX_IO_NS.fetch_add(crate::kernel::timer::monotonic_ns().saturating_sub(io_start), Ordering::Relaxed);
    if !commit_ok { oublie_le_disque(); return -1; }
    // Et une seconde barriere APRES : sans elle, le superbloc lui-meme peut
    // rester en cache, et `fsync` rendrait la main en annoncant durable un
    // etat qui ne l'est pas encore. C'est la promesse que `fsync` fait a son
    // appelant, pas une precaution supplementaire.
    // P13_FSYNC_PHASE_V6: retain the mandatory durability barrier.
    let barrier_start = crate::kernel::timer::monotonic_ns();
    let commit_durable = volume_barriere();
    let barrier_ns = crate::kernel::timer::monotonic_ns().saturating_sub(barrier_start);
    TX_BARRIER_NS.fetch_add(barrier_ns, Ordering::Relaxed);
    TX_BARRIER_MAX_NS.fetch_max(barrier_ns, Ordering::Relaxed);
    if !commit_durable {
        // Le superbloc a peut-etre atteint le disque : conserver cet etat
        // incertain, mais ne jamais annoncer un fsync durable.
        oublie_la_v1();
        oublie_le_disque(); return -1;
    }
    // Le commit a eu lieu : l'etat V1 vient d'etre remplace d'un seul secteur,
    // et il n'y a plus rien a preserver.
    oublie_la_v1();
    TX_COMMITS.fetch_add(1, Ordering::Relaxed);
    TX_GENERATION.store(generation, Ordering::Relaxed);

    if contenu_durable && commit_durable {
        DISQUE.lock()[demi as usize] = nouveau;
    }
    TX_WRITTEN.fetch_add(ecrites as u64, Ordering::Relaxed);
    TX_SKIPPED.fetch_add(sautees as u64, Ordering::Relaxed);
    nombre_entrees as i64
}
