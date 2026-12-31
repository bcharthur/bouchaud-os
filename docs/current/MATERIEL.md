# Matériel : ce qui marche, et sur quoi c'est prouvé

**30 décembre 2026.** Une seule machine réelle est qualifiée, le Trigkey. Tout le reste est démontré dans des PC virtuels, ou pas démontré du tout. Un composant absent d'ici n'est pas pris en charge.

## Le socle universel

Sans aucun pilote propre à la machine, il faut : un PC 64 bits à micrologiciel UEFI, Secure Boot désactivé, 2 Go de mémoire. L'image tient sur une clé USB et le système vit en mémoire ; l'écran passe par le mode que le micrologiciel a posé (GOP).

`tools/ci/run_pc_divers.py` démarre la même image sur douze PC virtuels. Chacun est jugé par des gestes : le bureau apparaît, la souris ouvre le lanceur, le clavier y tape un nom, l'application s'ouvre.

| PC virtuel (KVM, 7602430e) | Résultat | Bureau |
|---|---|---|
| Fixe, clavier et souris USB | OK | 6 s |
| Portable, clavier et pavé PS/2, 1280 × 800 | OK | 5 s |
| Démarré depuis un disque SATA | OK | 6 s |
| Démarré depuis un disque NVMe | OK | 6 s |
| Disque interne déjà occupé | OK, disque identique à l'octet près | 10 s |
| Un cœur, 2 Go | OK | 9 s |
| Seize cœurs, 8 Go | OK | 6 s |
| Processeur Intel de 2011 | OK | 6 s |
| Processeur AMD de 2017 | OK | 6 s |
| Carte graphique sans pilote | OK | 6 s |
| Écran 4K | OK | 6 s |
| Chipset sans PCI Express | OK | 6 s |

Le banc prouve le noyau et le bureau, pas les défauts propres aux micrologiciels et aux puces d'ASUS, HP ou Lenovo : sur ces machines, `NOT_RUN`.

## Composants

| Composant | Pris en charge | Preuve | Manque |
|---|---|---|---|
| Écran | GOP partout ; AMD Cezanne accéléré | PHYSICAL | Intel et NVIDIA : image fixe du micrologiciel, sans changement de mode |
| Clavier, souris | USB (xHCI), PS/2, Bluetooth LE | PHYSICAL | Pavés tactiles sur USB ou SMBus. Le pavé I2C a son pilote, jamais essayé sur un vrai portable : prévoir une souris |
| Disque | NVMe ; clés USB | PHYSICAL | Intel RST/VMD |
| Disque SATA (AHCI) | Démarrage, installation, données gardées après coupure | KVM | Essai sur une machine réelle |
| Réseau câblé Realtek RTL8168 | Oui | PHYSICAL | |
| Réseau câblé Intel 82574 (e1000e) | Oui | KVM | Essai sur une machine réelle |
| Réseau câblé Intel I217, I218, I219 | Écrit, jamais essayé | COMPILÉ | Tout essai : aucun émulateur ne les imite |
| Réseau câblé Intel 82576 (`igb`) | Oui | KVM | Essai sur une machine réelle |
| Réseau câblé Intel I210, I211, I350, I225, I226 | Écrit, jamais essayé. Même moteur que la 82576 ; 2,5 Gbit/s pour les I225 et I226 | COMPILÉ | Tout essai : aucun émulateur ne les imite |
| Wi‑Fi, Bluetooth | Intel AX200 | PHYSICAL | AX210, AX211, Realtek, MediaTek, Qualcomm |
| Wi‑Fi des portables Intel de 10e et 11e génération : AX201, 9461, 9462, 9560 (`BOUCHAUD_IWX_CARTES_V1`) | Même pilote que l'AX200 ; seuls changent le réveil, l'horloge et le fichier du firmware | HOST : contre une carte simulée, et les six vrais firmwares Intel annoncent les mêmes versions de commandes que celui de l'AX200 | Tout essai sur une vraie machine |
| Son | HD Audio | PHYSICAL | Son numérique des portables récents (SOF) |
| Énergie | Arrêt, redémarrage. Mise en veille (`BOUCHAUD_VEILLE_V1`) : applications gelées, écran éteint | PHYSICAL ; veille : TCG/KVM, extinction de l'écran `NOT_RUN` sur machine réelle | Veille S3/S0ix |
| Portables | Batterie et autonomie, chargeur, alertes à 15 % et 5 %, capot (fermé : veille, ouvert : réveil), bouton de marche (`BOUCHAUD_PORTABLE_V1`) | TCG/KVM sur un faux portable (`tools/ci/banc_portable.py`) ; les tables de 361 vrais portables (ASUS, HP, Lenovo, Dell, Acer…, [linuxhw/ACPI](https://github.com/linuxhw/ACPI)) lues en entier : HOST (`cargo run --example corpus`, dans `system/aml-core`) ; contrôleur embarqué : HOST ; vrai portable : `NOT_RUN` | Touches de luminosité, température |
| Pavé tactile I2C | Pavés de précision (HID over I2C, contrôleur DesignWare des portables Intel et AMD) : pointeur, toucher, défilement à deux doigts, clic droit à deux doigts (`BOUCHAUD_PAVE_TACTILE_V1`) | HOST, contre un faux contrôleur registre par registre ; découverte par les tables : KVM ; vrai pavé : `NOT_RUN` | Gestes à trois doigts, écrans tactiles |

## Sur votre machine

`diagnostic materiel`, dans le Terminal, nomme les composants sans pilote, avec leurs numéros et ce qu'on peut faire en attendant (câble au lieu du Wi‑Fi, réglage RAID du BIOS…). Ces lignes suffisent à remplir la fiche d'une machine. Le relevé dit si un pilote existe et s'il a déjà été essayé sur ce modèle, pas si le composant fonctionne ; les pavés tactiles I2C, caméras et batteries n'y paraissent pas. Rien n'est envoyé (`BOUCHAUD_MATERIEL_V1`, `system/agent-core/src/materiel.rs`).

## Certifier une machine

Une machine entre dans le tableau « qualifiée » quand, sur elle et au même SHA : cinquante démarrages d'affilée arrivent au bureau ; installation, mise à jour et retour arrière sont joués ; chaque composant de sa fiche est essayé à la main ; vingt-quatre heures passent sans panique. Une étape non jouée s'écrit `NOT_RUN`.

| Machine | État |
|---|---|
| Trigkey (Ryzen 7 5800H) | Machine de référence : [TRIGKEY_REFERENCE.md](TRIGKEY_REFERENCE.md) ; 24 heures `NOT_RUN` |
