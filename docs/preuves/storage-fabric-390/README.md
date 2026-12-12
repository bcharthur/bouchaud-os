# Fsync sur image ATA virtuelle

Le noyau emprunte les secteurs entiers du snapshot et complète uniquement son dernier secteur sur la pile. Pour un fichier de 3 Mio + 1 octet, la mise à l’alignement copiait 3 145 729 octets dans un second vecteur. Elle copie maintenant un octet et soumet le dernier secteur séparément. Le test hôte vérifie l’adresse du préfixe emprunté, le contenu de chaque secteur, ses zéros de fin et l’arrêt après une écriture courte. La collecte du snapshot RAMFS garde son propre coût.

Sous WSL, QEMU 10.2.1 TCG SMP2, 1 Gio invité, affinité hôte 8–11, quatre démarrages ABBA ont chacun mesuré huit `fsync` après modification du fichier. La médiane des 16 opérations par bras passe de 12 599 à 9 309 µs. Le maximum passe de 41 648 à 15 760 µs. Le faible effectif ramène P95 et P99 au maximum avec la méthode du rang supérieur. Chaque bras démarre sur une copie du même disque initial. [Relevés invités](fsync-tcg.tsv)

L’injecteur conserve les écritures dans un cache NBD volatil jusqu’à sa vidange effective. Il refuse successivement l’écriture du contenu, sa première barrière, l’écriture du superbloc et sa seconde barrière. L’application a reçu EIO dans les quatre cas. Après la mort de la VM et du serveur NBD, chaque redémarrage a retrouvé les 8 197 octets de l’ancienne version. Le témoin nominal a validé les deux barrières et retrouvé la nouvelle version. Six coupures supplémentaires à des instants variables et le test de débordement du cache persistant ont aussi réussi. Le contrôle porte sur ce modèle de disque et ces points de panne. [Résultats des injections](barrieres-tcg.txt)

## Reproduction

Compiler les deux noyaux avec `cargo bootimage --locked`. La référence est `d82b932970dfb769c53ccc62664f8603028bcf29`. Les bancs demandent QEMU x86, musl-gcc et Python. L’injecteur utilise également nbdkit et son plugin Python. Les répertoires de sortie sont créés à chaque campagne.

```bash
rustc --edition=2021 --test tools/fs/test_ecrit_contenu.rs -o /tmp/test-ecrit-contenu
/tmp/test-ecrit-contenu
taskset -c 8-11 python3 tools/ci/stockage/mesure_fsync.py "$REFERENCE" "$CANDIDAT" target/mesures-fsync
python3 tools/ci/stockage/test_barrieres.py "$CANDIDAT" target/barrieres
COUPURE_SORTIE=target/coupures bash tools/ci/run_coupure_persistance.sh "$CANDIDAT" 6
```

Le scénario `barriere-superbloc-apres` rend EIO après avoir rendu les octets durables. La nouvelle version est alors lisible au redémarrage. Le scénario `reprise` rend EIO avant cette durabilité, conserve le processus et son descripteur ouverts, rétablit le disque pendant la soumission d’un troisième contenu, puis vérifie que le second fsync réussit. Après redémarrage, les 8 197 octets correspondent au troisième contenu.

## Contention NVMe sous TCG

Huit tâches noyau se disputent quatre tampons DMA. Quand ils sont occupés, le demandeur prend un ticket, draine la file, vérifie à nouveau le masque, puis dort. La restitution publie le bit libre avant de réveiller un demandeur. Un réveil borné permet de drainer une file dont tous les propriétaires ont déjà expiré. Le suivi des identifiants évite de parcourir les 255 entrées lorsque sa quarantaine est vide.

Le profil facultatif `banc-nvme-lectures` fait trois passages de 1 024 lectures de 4 Kio, en ordre séquentiel puis permuté puis séquentiel. Les huit mots de chaque ligne de 64 octets doivent tous correspondre au LBA du secteur. Chaque requête est chronométrée autour de l’appel réel au pilote. Le débit inclut la création et l’ordonnancement des lecteurs ainsi que la vérification des octets. Chaque passage calcule les percentiles par rang supérieur. [Douze distributions invitées](nvme-tcg.tsv)

Sous WSL et QEMU 10.2.1 TCG SMP4, 2 Gio invités, affinité hôte 4–11, l’ordre des boots est A/B/B/A. A utilise le pilote de `56bb8c1d` et la même sonde que B. Pour le reconstruire, appliquer les modifications du profil Cargo, le module `banc_lectures.rs` et les modifications de la section « Combien de lecteurs la sonde lance » de `nvme.rs` à cette référence. Utiliser le même script de création d’image et le même profil pour les deux bras.

| Médiane par passage | IOPS A → B | Débit Kio/s A → B | P50 ms A → B | P95 ms A → B | P99 ms A → B |
| --- | ---: | ---: | ---: | ---: | ---: |
| Séquentiel, 4 passages par bras | 88 → 6 157,5 | 354,5 → 24 632,5 | 13,36 → 0,51 | 416,69 → 3,67 | 755,71 → 11,48 |
| Permuté, 2 passages par bras | 103,5 → 7 304 | 415 → 29 217,5 | 14,08 → 0,48 | 350,77 → 4,02 | 548,22 → 9,09 |

Les douze passages ont rendu leurs quatre emplacements et vérifié chaque secteur. Un essai NBD distinct retient exactement une lecture jusqu’au signal d’expiration du pilote. Il exige la restitution tardive du même identifiant, 3 071 lectures intactes et deux passages complets après l’erreur. Le profil de production conserve sa sonde historique à quatre lecteurs. Ces débits caractérisent le pilote sous contention sur un contrôleur virtuel, avec un fichier image en cache hôte. Le SSD physique, les écritures NVMe et la navigation Navigateur demandent leurs propres mesures.

```bash
cargo bootimage --locked --features banc-nvme-lectures
boot=target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
BO_NVME_MESURE=1 taskset -c 4-11 bash tools/ci/run_nvme_parallele.sh "$boot" target/nvme-charge/serie.log
BO_NVME_MESURE=1 BO_NVME_RETARD=1 bash tools/ci/run_nvme_parallele.sh "$boot" target/nvme-retard/serie.log
```

La vérification finale utilise le prédicat de cession de l’ordonnanceur avant de dormir ou de céder le cœur. Il exclut notamment les IRQ, les verrous tournants et les lectures du registre des tâches. Sur une deuxième campagne ABBA complète, la médiane des P95 séquentiels passe de 338.85 à 3.93 ms et celle des P95 permutés de 403.58 à 3.65 ms. Le témoin, l’affinité et les images de données reprennent le protocole ci-dessus. Le scénario négatif observe une échéance et une restitution tardive pour le même CID. [Deuxième série brute](nvme-cession-tcg.tsv)
