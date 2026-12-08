# Trigkey Speed S5 · machine de référence

Le journal de démarrage de l’image `0d1be736` identifie un **AMD Ryzen 7 5800H with Radeon Graphics**, Zen 3, 8 cœurs et 16 processeurs logiques. La sonde CPUID donne `family=0x19 model=0x50 stepping=0 eax=0x00a50f00`. Source locale répétable en lecture seule : `~/.local/share/bouchaud-lab/runs/20261204-011722-0d1be736a2dc/t0/serie.log`, marqueur `BOUCHAUD_HWPROBE_CPUID`. Cette observation corrige la désignation commerciale employée dans les premières notes.

| Sous-système | Configuration et portée |
|---|---|
| Démarrage | UEFI, framebuffer GOP, système sur clé USB A/B. Le rapport du 4 décembre observe le passage du slot B au slot A. GOP 1920 × 1080, stride 1920, format Bgr (`BOUCHAUD_HWPROBE_DISPLAY`). |
| Stockage | Le guidage par GUID GPT limite les écritures à la clé autorisée. Le NVMe interne reste protégé au niveau du transport. Aucun essai de durabilité sur ce disque. |
| Réseau | RTL8111/8168, Ethernet vers la box. Le PC de développement rejoint le LAN en Wi-Fi. Le test du labo vérifie notamment que le pilote restitue des descripteurs RX après le premier tour d’anneau. |
| USB et affichage | Contrôleurs xHCI et entrées HID physiques. GOP assure l’affichage du bureau. L’identification PCI de l’iGPU Cezanne ne prouve aucune accélération AMD native. |
| Autres périphériques | Wi-Fi invité, HDA, changements de mode et veille/reprise restent à qualifier. Les résultats AC’97 et virtio-gpu sous QEMU ont un autre périmètre. |

La mémoire disponible après sortie des services UEFI dépend des réservations du firmware. L’inventaire PCI et le mode d’affichage de la campagne initiale sont conservés dans le [relevé matériel](../reference/TRIGKEY_SPEED_S5.md). Pour une version, conserver le SHA du noyau, son ELF exact, le manifeste de l’image, la séquence de release, le slot et le journal correspondant. [Journal des campagnes](TRIGKEY_CAMPAIGN.md) · [Laboratoire](PHYSICAL_LAB.md)
