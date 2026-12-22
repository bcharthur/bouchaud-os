# Feuille de route

Au 22 décembre 2026, dans l'ordre :

1. **Réglages complets** ([audit](REGLAGES.md)) : Wi-Fi avec mot de passe à l'écran, appairage Bluetooth, clavier et souris, date et langue, mises à jour et redémarrage depuis l'interface.
2. **Son** : trouver pourquoi rien ne sort (HDMI et jack), détecter la prise.
3. **Navigateur au quotidien** : vidéo fluide mesurée, onglets multiples, téléchargements.
4. **GPU AMD** : activer au démarrage le 100 Hz et les copies SDMA une fois l'endurance acquise, puis ouvrir le moteur 3D pour le fond, la transparence et le flou.
5. **Matériel** : capteurs, nom des ports USB.
6. **Se développer lui-même** : écrire une demande dans Bouchaud OS, faire modifier et construire le code, installer la mise à jour et redémarrer depuis la machine.

## Jalons de fond

Les objectifs se ferment sur des comportements mesurés. Une qualification concerne l’image et le matériel du banc. Le [registre Fabric](FABRIC_STATUS.md) et le [journal des campagnes](TRIGKEY_CAMPAIGN.md) donnent les références actuelles.

| Jalon | Existant | Partiel | Expérimental | À développer et à qualifier |
|---|---|---|---|---|
| **1 · Fondations consolidées** | SMP, VM, IPC, Ethernet, A/B signé, confirmation de santé et récupération sur USB | Durabilité de la persistance, restitution des tables et visibilité des pertes console | Intégration #397, politiques de réveil #407 et réseau autonome #398 | Qualifier les Fabric ensemble, stabilité et précision SMP8 sur leurs environnements, coupures et reprise sur support autorisé |
| **2 · Web Daily Driver** | Navigateur multiprocessus, HTTPS, GitHub et Wikipédia chargés sur le Trigkey | Téléchargements, sessions multi-onglets, temps de réponse sous charge | Cranelift #400, purge 10 ms et comparaisons KVM/Linux | Résoudre LibJS et YouTube, vérifier téléchargements intègres, fluidité et mémoire bornée sur de longues sessions du même SHA |
| **3 · Bouchaud Desktop** | Atelier, applications et services natifs, GOP, pilotes de bloc et USB | Composition ring 3, intégration des volumes et périphériques | VIRGL et Venus/Vulkan dans l’environnement virtuel | Construire le pilote AMD, le stockage généraliste, l’audio et la vidéo matériels, la gestion énergétique et qualifier un parcours quotidien complet |
| **4 · Différenciation** | Diagnostics, boîte noire, séparation des droits et restauration A/B | Résilience des services et autonomie vis-à-vis du PC | Réactivité périodique sous charge, découverte du laboratoire | Démontrer la récupération en conditions dégradées, développer et isoler des services d’intelligence locale, mesurer leur coût et leurs autorisations |

Le premier critère produit pour le Web est un parcours répété sur la même image : ouvrir plusieurs sites et onglets, naviguer et télécharger, constater le rendu, vérifier la mémoire et retrouver ses données après redémarrage. Les bancs de coût de faute, de réveil ou de lecture GPU éclairent des étapes précises de ce parcours.
