# TRIGKEY Speed S5 — référence physique actuelle

La TRIGKEY Speed S5 est la **machine physique de référence** de Bouchaud OS.

Ce document sépare volontairement la configuration de référence déclarée des
mesures issues d'anciens boots afin de ne pas transformer une incohérence de
journal en vérité matérielle.

## Configuration de référence

| Composant | Référence actuelle |
|---|---|
| Machine | TRIGKEY Speed S5 |
| CPU | **AMD Ryzen 7 5800H** (Zen 3 « Cezanne », 8 cœurs / 16 fils, TSC 3,194 GHz) — relevé CPUID, voir ci-dessous |
| CPU logiques | 16 |
| Stockage | NVMe interne |
| Ethernet | Realtek RTL8111/8168 (`10ec:8168`) |
| Boot | UEFI |
| Affichage de base | GOP UEFI |

## Processeur : incohérence levée (2026-12-03)

La fiche commerciale de la TRIGKEY Speed S5 annonçait un **Ryzen 7 5700U** ;
le dépôt a longtemps répété cette valeur. Le processeur réellement présent est
un **Ryzen 7 5800H**. Preuve PHYSICAL : les 26 démarrages enregistrés par le
laboratoire (`~/.local/share/bouchaud-lab/runs/*/t0/serie.log`, du
2026-12-03) publient tous, à l'identique :

```text
BOUCHAUD_HWPROBE_CPUID brand="AMD Ryzen 7 5800H with Radeon Graphics" family=0x19 model=0x50 stepping=0 eax=0x00a50f00
BOUCHAUD_CPU_ISA hyperviseur=aucun fournisseur=AuthenticAMD ... avx=1 avx2=1 avx512f=0
BOUCHAUD_TSC_CONTROLE hz=3194137833 source=pit2 ...
BOUCHAUD_SMP_DECOUVERTE count=16 source=madt madt_actifs=16 ... cpuid_logiques=16
```

Un 5700U (Zen 2 « Lucienne ») rendrait family `0x17`, model `0x68`, et une
fréquence de base de 1,8 GHz ; family `0x19` model `0x50` et un TSC à
3,19 GHz sont ceux du 5800H (Zen 3 « Cezanne », base 3,2 GHz).
`hyperviseur=aucun` exclut un relevé pris sous QEMU.

Restent à relever au prochain banc (non joués) : RAM utilisable après
ExitBootServices, identités PCI détaillées, résolution GOP.

## Ce qui a déjà motivé le bring-up TRIGKEY

La machine physique a imposé des travaux qui n'existent pas dans un simple boot
QEMU :

- topologie PCIe réelle ;
- RTL8111/8168 ;
- NVMe ;
- plusieurs contrôleurs xHCI ;
- HID physique ;
- 16 CPU logiques ;
- diagnostic sans dépendre uniquement d'une console série ;
- blackbox persistante ;
- télémétrie réseau ;
- BRDP ;
- image UEFI reproductible ;
- manifeste et noyau non strippé pour symbolisation.

## Affichage

Le chemin physique courant repose sur le **framebuffer GOP initialisé par
l'UEFI**.

Ce qui n'est pas revendiqué :

- pilote AMD natif ;
- accélération GPU ;
- changement dynamique de mode ;
- gestion multi-écran qualifiée.

Le chantier virtio-gpu de QEMU est distinct.

## Stockage

La TRIGKEY utilise un **NVMe**. Il doit être testé indépendamment des bancs ATA
de QEMU.

Les propriétés recherchées physiquement sont :

- détection fiable ;
- lecture ;
- écriture ;
- flush/durabilité ;
- erreurs/timeouts ;
- reboot ;
- persistance du profil navigateur.

## USB / xHCI / HID

Le matériel possède une chaîne USB réelle qui ne se comporte pas nécessairement
comme le xHCI virtuel.

Les tests physiques doivent qualifier :

- contrôleurs ;
- ports ;
- clavier ;
- souris ;
- hubs/récepteurs ;
- déconnexion/reconnexion ;
- stabilité sous charge.

## Ethernet

Le chemin physique de référence est **RTL8111/8168**.

La validation complète doit distinguer :

```text
PCI
→ BAR
→ IRQ
→ RX/TX
→ ARP
→ DHCP
→ DNS
→ TCP
→ TLS
→ navigateur
```

Une page qui ne s'affiche pas ne suffit jamais à accuser la couche Ethernet.

## Wi-Fi

Aucun support Wi-Fi complet n'est revendiqué dans la documentation courante.

## Audio

Le chemin AC'97 utilisé sous QEMU ne correspond pas à la chaîne audio de la
TRIGKEY. Le support matériel HDA reste un chantier distinct.

## GPU

Le périphérique virtio-gpu de QEMU et l'iGPU AMD physique sont deux cibles
différentes.

`GET_DISPLAY_INFO` sous virtio ne constitue aucune preuve concernant le GPU
physique.

## Diagnostic physique

La machine doit rester débogable même lorsque l'interface ou le navigateur ne
fonctionnent pas.

Outils de référence :

- framebuffer de diagnostic ;
- blackbox ;
- télémétrie ;
- BRDP ;
- extraction de blackbox ;
- symbolisation par le kernel ELF exact ;
- manifeste de l'image.

## Image de référence

Builder :

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\reference\IMAGE-TRIGKEY.ps1
```

Avant flash :

```powershell
.\tools\reference\run-trigkey-single-usb-qemu.ps1 -Accel tcg -SkipBuild
```

À conserver ensemble :

```text
image
SHA256
manifest
HEAD Bouchaud
SHA Ladybird
kernel ELF non strippé
```

## Ordre du prochain passage physique

1. boot UEFI ;
2. identification RAM/PCI (CPU résolu : Ryzen 7 5800H, voir plus haut) ;
3. GOP natif ;
4. SMP ;
5. USB/HID ;
6. NVMe ;
7. RTL8168 ;
8. DHCP ;
9. DNS ;
10. TLS ;
11. desktop ;
12. Bouchaud Navigateur ;
13. Example Domain ;
14. Wikipedia peinte ;
15. scroll/clic ;
16. onglets/process swaps ;
17. workers/sandbox ;
18. persistance ;
19. reboot ;
20. endurance ;
21. récupération blackbox/télémétrie.

Le GPU matériel et l'audio HDA viennent ensuite et ne bloquent pas la première
validation générale du système.
