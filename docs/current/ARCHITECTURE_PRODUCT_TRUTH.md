# Architecture produit · frontières vérifiées

Sur main `9549e5f1`, la frontière privilégiée englobe pilotes, ordonnanceur, espace virtuel, réseau natif et la composition habituelle d’Atelier. En ring 3, les processus du navigateur et les services supervisés ont leurs espaces d’adressage et leurs contrats de communication. La politique A/B est partagée avec le chargeur via `update-core`. La capacité de confirmer la santé est distincte du droit d’installer dans le slot inactif. Les directions de migration du compositeur et de la politique réseau ne valent que pour les tranches effectivement exercées. [Parcours du code](ARCHITECTURE_CURRENT.md) · [Contrat produit et preuves](CODE_DOC_CONCORDANCE.md)

| Propriété observable | Preuve et frontière |
|---|---|
| Exécuter un client natif | ABI 1.8 commune au noyau et au SDK, objets, droits et masque d’intérêt. [ABI](NATIVE_ABI.md) |
| Confirmer ou retirer une mise à jour | OTA et santé sur la clé A/B réelle, reprise observée sur un lot en échec. La tenue à toutes les coupures secteur reste à qualifier. [Campagnes](TRIGKEY_CAMPAIGN.md) |
| Ouvrir des pages modernes | GitHub et Paris rendus sur le lot du 4 décembre, exception JavaScript sur YouTube et défaut multi-onglets ouvert. [Mesures](PERF_LADYBIRD.md) |
| Afficher le bureau sur machine réelle | GOP physique, composition VIRGL sur machine virtuelle, essais Vulkan sur renderer identifié. Le pilote AMD et le bureau quotidien restent des objectifs. [Graphisme](GRAPHICS_AUDIO_INPUT.md) |

## Archive de la revue P1 du 16 octobre

## Revue critique externe (16 octobre 2026)

Les deux revues ont correctement identifié des **risques structurants** :
absence de système de fichiers disque général et de cache fichier/mmap unifié,
composants graphiques encore liés au noyau, lints désactivés au niveau crate,
manque de surface de documentation orientée contributeur, largeur matérielle
insuffisante, maintien long terme des ABI et qualité du processus de revue.

**Correction d'un contresens :** `src/kernel/syscall/legacy.rs` n'est PAS la
liste réelle des syscalls Bouchaud OS. L'entrée ring3 existe dans
`src/arch/x86_64/usermode.rs`, le dispatch de compatibilité dans
`src/compat/linux/` et l'ABI native 1.0 dans `src/kernel/native/abi/`.
Un code présent n'est pas un run : la preuve négative CPL3/SMEP, la gestion
des fautes et l'isolation de WebContent restent à qualifier sur les images.

## Ce que ce patch corrige

1. **IPC natif** : une erreur de copie vers l'espace utilisateur lors de
   `CHANNEL_RECV` ne doit ni perdre le message ni laisser une installation de
   handles : rollback et remise en file. La taille est revalidée après le
   retrait de la file (le `front_sizes` antérieur n'est pas atomique).
2. **Mémoire partagée** : `SHM_WRITE` rejette les offsets et tailles hors
   borne AVANT de copier depuis l’espace utilisateur (prévention d’un coût de
   lecture/allocation sans aucune chance de réussite).
3. **Compatibilité ABI native** : gel explicite des IDs de syscalls, droits,
   catégories d'objets, codes erreurs, structures filaires. Toute modification
   ancienne casse la CI; un nouvel appel exige au moins une version mineure.
4. **Lisibilité** : l'ancien module syscall est identifié comme historique,
   au lieu d'annoncer que l'entrée ring3 serait encore à créer.
5. **Audit continu portable** : scripts Python de contrôle, automatiquement
   découverts par `tools/ci/run_architecture_guards.sh`.

## Ce qui reste un vrai chantier architectural

- **P2 — VFS** : spécifier `inode`, `dentry`, `mount`, cache de pages liées aux
  fichiers, cohérence `read/write/mmap`, eviction et cycle transactionnel disque.
  Préserver l'A/B persistant actuel ; démontrer coupure entre les étapes de
  commit et comparaison SHA après deux boots. Ne pas remplacer `/persist` par un
  filesystem ad hoc non éprouvé.
- **P3 — Services ring3** : isoler progressivement les parties UI et TLS du
  noyau. Débuter par un service peu privilégié, avec contrat IPC, superviseur
  et tests d'injection de crash. `src/gui/` compilé dans le noyau est un sujet
  d'architecture ; `WebContent` déjà en ring3 n'est pas à recoder.
- **P4 — Pilotes** : interface bus/driver, politique DMA/IOMMU, arrêt du device
  sur fault, stratégie de récupération. Prioriser Trigkey réel et NVMe/xHCI.
- **P5 — Qualité** : réduction de `allow(static_mut_refs)` et de `dead_code`
  **module par module** ; traiter les `unsafe` via contrats mémoire et tests
  négatifs avant suppression de suppressions globales.
- **P6 — Distribution** : docs pour contributeurs humains, quickstart,
  licences des dépendances, SBOM/reproductibilité, CI publique, roadmap modeste.

## Commandes reproductibles

```bash
python3 tools/verifie-contrat-abi-v1.py
python3 tools/verifie-reception-ipc-atomique.py
python3 tools/architecture_audit_product.py --repo . --json target/architecture-product-audit.json
# Exécuter ensuite les tests existants ; pas de faux vert runtime :
# tools/test.sh --quick  (nécessite les artefacts de boot et une VM)
```

**Interdictions** : pas de `reset --hard`, `clean -fd`, push sur main, flash ou
écriture NVMe depuis un patch de durcissement architectural.
