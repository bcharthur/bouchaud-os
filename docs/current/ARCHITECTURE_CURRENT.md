# Du démarrage à une page web

Lecture du noyau publié sur [main au 4 décembre 2026](https://github.com/bcharthur/bouchaud-os/tree/9549e5f17035a6b5d5e03f4826f2e5a9ae5e9f38). Les images composées du laboratoire ont leur propre [registre](TRIGKEY_CAMPAIGN.md).

## Deux chemins de démarrage

```mermaid
flowchart TD
    BIOS[BIOS et bootimage] --> K[Entrée noyau Rust et BootInfo]
    EFI[UEFI sur USB A/B] --> Shim[BOOTX64.EFI lit META]
    Shim --> Slot[Slot actif ou candidat avec essai consommé]
    Shim --> Rec[Partition de récupération]
    Slot --> Loader[Chargeur du slot et ramdisk]
    Rec --> Loader
    Loader --> K
    K --> VM[Tas, mémoire physique et VMM]
    VM --> PC[Chemin PC classique]
    VM --> S[Stage2 UEFI reference-desktop]
    PC --> Shell[Shell]
    S --> Recovery[Console recovery si demandée]
    S --> Bureau[Atelier sur GOP]
```

Le préchargeur A/B choisit un slot sur le support d’amorçage et transmet son identité au noyau dans une page réservée. Il consomme durablement une tentative avant de rendre la main au candidat. Le noyau initialise série, horloge, journal, tas, mémoire physique et VMM. Avec le profil de référence UEFI, `stage2::run` prend définitivement la main. Il initialise GDT, IDT, interruptions et entrée utilisateur, RAMFS, processus, PCI et périphériques, puis monte le volume adapté au support. Le démarrage classique poursuit ses propres initialisations. Sur main, `vdso::init` et le lancement du fil `services-metrics` figurent après la bifurcation. #401 porte le fil sur Stage2 et #402 y initialise le vDSO. Le fil de diagnostic est déjà lancé des deux côtés. [Entrée commune](../../src/main.rs) · [Stage2](../../src/platform/pc/stage2.rs) · [Santé et confirmation du slot](UPDATE_RECOVERY.md)

## Du réveil à l’élection

Une attente IPC, un événement ou une échéance rend un fil éligible. Sa publication dans une file par CPU respecte le masque d’affinité. L’électeur traite les bandes de priorité, le vol de travail et les migrations admissibles. Une remise en file protège le fil prêt rejeté lors de l’élection. Le changement de contexte transfère la responsabilité du fil entre CPU. Depuis #404, le détecteur relit état, CPU, file, identité et date de publication avant de confirmer la perte au cours du **même épisode prêt**. Un réveil et une prise de CPU sont deux instants mesurables distincts. [Ordonnancement](../../src/kernel/process/thread/ordonnancement.rs) · [Files](../../src/kernel/scheduler/runqueue.rs) · [CPU Fabric](CPU_FABRIC.md)

Les timers LAPIC locaux déclenchent les échéances et la préemption. Le noyau utilise TSC-deadline si disponible ou le compteur LAPIC périodique. Sur le 5800H du labo, le quantum périodique est de 4 ms. #407 essaie un tir one-shot avancé sur cœur occupé en conservant la phase du quantum. Le TSC sert aussi à l’horloge monotone. Le vDSO projette du code de lecture du temps en espace utilisateur pour éviter l’entrée noyau sur les appels couverts. Les IPI portent notamment les demandes de réordonnancement et d’invalidation. Sous hyperviseur compatible, x2APIC écrit l’ICR via MSR. En xAPIC, le couple destination/commande MMIO doit être écrit interruptions masquées. [LAPIC et SMP](../../src/arch/x86_64/smp.rs) · [vDSO](../../src/kernel/memory/vdso.rs)

## Du fichier ELF à la restitution d’une frame

L’allocateur physique distribue les frames à partir de la carte mémoire de boot. L’espace d’adressage d’un processus associe tables de pages x86_64, régions virtuelles (VMA) et suivi des pages. Plusieurs fils peuvent utiliser le même espace. La carte VMA conserve un index des débuts et des bornes de recouvrement. En cas de chevauchement, le rang d’insertion décide quelle région s’applique. Après découpage, un fragment conserve le rang de sa région. L’extraction d’une fenêtre pour une faute sur fichier conserve ces rangs, y compris pour les segments ELF superposés. Les pages propres projetées depuis des fichiers sont indexées par adresse pour limiter les parcours de plage. [Allocation](../../src/kernel/memory/physical.rs) · [Carte VMA](../../src/kernel/memory/carte_vma.rs) · [Espace virtuel](../../src/kernel/memory/virtual.rs)

Une faute résout la promesse, vérifie les permissions et prépare la page zéro ou le contenu fichier avant publication de la PTE. Le préremplissage peut traiter une fenêtre voisine. Au fork, les projections privées autorisées en écriture passent en copie sur écriture. Une faute d’écriture prépare le remplacement, invalide puis rend l’ancienne référence. Les mappings partagés conservent leur backing commun. La cohérence entre `pread/pwrite` et les pages `MAP_SHARED` d’un memfd fait partie du candidat Cranelift #400. [Défauts mémoire](../../src/kernel/process/thread/faute_memoire.rs) · [COW](../../src/kernel/process/thread/cow_faute.rs) · [Cache](../../src/kernel/memory/page_cache.rs)

Au démontage, retirer une PTE, invalider une traduction distante et rendre une frame sont trois opérations ordonnées. Le noyau publie les modifications, lit le masque cible après barrière et attend les acquittements des CPU concernés. Une invalidation peut être évitée en l’absence de retrait de PTE présente et d’invalidation en vol. Le portage des tables vides dans #397 impose en plus de vérifier qu’aucune table intermédiaire n’a été détachée. Le retrait d’un espace entier dispose de sa barrière CR3. [Protocole TLB](../architecture/TLB_SHOOTDOWN.md) · [Réconciliation des deux arbres](https://github.com/bcharthur/bouchaud-os/pull/406#issuecomment-7395611777)

## Autorités et espace utilisateur

Le noyau, les pilotes, le réseau natif et une partie du bureau partagent le ring 0. Un ELF utilisateur démarre avec son espace virtuel, une pile et un profil de droits. Le dispatch Linux/POSIX sert les binaires portés (fichiers, descripteurs, sockets, signaux, futex, processus). L’ABI native **1.8** expose des objets par handles typés, droits atténués, canaux, mémoire partagée et waitsets à masque d’intérêt. Un appel refusé renvoie une erreur du contrat correspondant. Un échec de copie au retour d’une réception IPC doit restituer message et handles. Les permissions des pages, W^X, les profils d’exécution et `no_new_privs` limitent l’autorité après exec. [Contrat et SDK](NATIVE_ABI.md) · [Couche Linux](../../src/compat/linux) · [Sécurité](SECURITY_MODEL.md)

`serviced` supervise `healthd`, `updated` et `logd` en ring 3. Le commit de santé confirme le slot effectivement démarré. L’agent OTA récupère la version signée, l’installation cible le slot inactif et STATE conserve les données. Le gardien surveille les services et l’auditeur noyau émet un verdict diagnostique. La boîte noire conserve les événements nécessaires à l’analyse d’un gel. La confirmation d’un slot et la qualification de la navigation ont des critères indépendants. [Services](../../userland/services) · [Gardien](../../src/kernel/services/gardien.rs) · [Auditeur](../../src/kernel/debug/lab/auditeur.rs)

## Entrées-sorties et affichage

- **Stockage.** ATA (DMA/repli PIO), NVMe et USB mass-storage alimentent la couche bloc. RAMFS sert l’arbre vivant. La persistance écrit données et table dans une demi-zone avant de publier le superbloc alternatif. Sur main, les deux appels à la barrière dans `synchronise_snapshot` ignorent leur résultat. #397 reprend leur contrôle. L’atomicité du changement de slot et la durabilité des données utilisateur se vérifient séparément. [Persistance](../../src/fs/persistance/io.rs) · [Stockage](NETWORK_STORAGE.md)
- **Réseau.** La réception Ethernet passe par le pilote (e1000 de référence sous QEMU, RTL8168 physique), ARP, IP, DHCP, DNS, sockets TCP et le client TLS utilisé. BRDP sert au diagnostic du labo. Le bail renouvelable, la découverte authentifiée et la télémétrie de #398 permettent au PC en Wi-Fi de retrouver la machine en Ethernet. [Réseau et stockage](NETWORK_STORAGE.md) · [Laboratoire](PHYSICAL_LAB.md)
- **Graphique.** Stage2 utilise le framebuffer GOP. Atelier compose les fenêtres et gère les entrées. Navigateur sépare BrowserHost, WebContent, RequestServer et les auxiliaires. Le rendu CPU et le chemin VIRGL de composition de textures ont des contrats distincts. Venus transporte des commandes Vulkan vers le renderer hôte, qui peut être logiciel (Lavapipe). Le compositeur expérimental en ring 3 a un périmètre borné. Aucun résultat de cette chaîne virtuelle ne qualifie un pilote AMD natif. [Graphisme](GRAPHICS_AUDIO_INPUT.md) · [Composition ring 3](P10_GPU_RING3.md)
- **État lisible par un programme.** `/proc/bouchaud/osi` (droit `DEBUG`) donne la machine et les sept couches réseau, une mesure par ligne, séparée par des tabulations ; le format est décrit en tête de `src/net/releve_osi.rs`. Le noyau relève, `/bin/osi-gui` (anneau 3) affiche.
