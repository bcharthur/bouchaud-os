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
