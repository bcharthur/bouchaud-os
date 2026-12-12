# Performances du Navigateur et de son noyau hôte

## Wikipédia Paris · Memory Fabric, 4 décembre

La mesure `sys/faute` divise le temps CPU système de WebContent par son nombre de fautes. Elle inclut le travail noyau du processus dans la fenêtre. La durée de navigation va du départ à la fin de chargement observée. Le volume de fautes varie avec les purges de l’allocateur. Les écarts relatifs ci-dessous utilisent la référence indiquée pour chaque ligne.

| Plateforme et scénario | Référence → arbre mesuré | n | Mesure | Différence |
|---|---|---|---|---|
| KVM local, SMP16, 8 Gio, Paris, fenêtre 130 s | `49123198` → `2c5bcd5f`, VMA et pages propres | 3 par bras, entrelacées | médiane 21,6 → 17,7 µs/faute | −3,9 µs (−18 %) |
| Même banc, IPI ciblés | `2c5bcd5f` → `de3e7355` | 3 par bras, nouvelle série | médiane 15,2 → 4,4 µs/faute | −10,8 µs (−71 %) |
| Même banc, x2APIC invité | `de3e7355` → `c7f67eaf` | 3 par bras, nouvelle série | médiane 4,35 → 3,54 µs/faute | −0,81 µs (−19 %). Chargement médian 47,2 → 47,4 s |
| Trigkey 5800H, USB A/B, Paris, 130 s | `cdb228a4` → `0d1be736` | 3 par image | CPU système médian 15,7 → 9,2 s | −6,5 s (−41 %) |
| Même campagne physique | mêmes images | 3 par image | ≈6,0 → 2,7–3,1 µs/faute | −2,9 à −3,3 µs (≈48–55 %). Chargement à chaud 48 → 53 s |

La série KVM complète passe de 21,6 à environ 3,5 µs/faute (−18,1 µs, −84 %). Les références de deux séries consécutives peuvent différer même sur le même commit. Le Trigkey reste en xAPIC. Sur `bfc84cd4`, le coût baissait déjà à 3,4–3,7 µs, mais **aucun des trois chargements n’aboutissait**. Seule différence du candidat suivant, `60a7aa5d` protège les deux écritures ICR contre une interruption. La page charge alors 3/3. Le gain physique porte sur le CPU noyau, sans amélioration établie du temps de chargement. [VMA](https://github.com/bcharthur/bouchaud-os/pull/406#issuecomment-7389539877) · [IPI](https://github.com/bcharthur/bouchaud-os/pull/406#issuecomment-7389966125) · [x2APIC](https://github.com/bcharthur/bouchaud-os/pull/406#issuecomment-7390485735) · [Trigkey et ICR](https://github.com/bcharthur/bouchaud-os/pull/406#issuecomment-7396883877)

## Décomposer les coûts sur le Trigkey · 3 décembre

Même page Paris, paramètre de navigation unique, navigateur relancé, trois passages par variante. Le premier suit le démarrage, les deux suivants réutilisent le cache de ressources. Les durées et le CPU système viennent des `rep1.log` à `rep3.log`, agrégés dans `~/.local/share/bouchaud-lab/preuves-locales/ladybird-campagne-20261203/resultats.json`. Le lot de référence a le fil de mesures de #401. Ces variantes peuvent cumuler plusieurs différences. La dernière colonne compare la moyenne des deux chargements à chaud avec celle de la référence du jour (57,5 s).

| Variante (dossier) | SHA du lot | Chargement froid / chaud 1 / chaud 2 (s) | CPU système WebContent correspondant (s) | Écart à chaud |
|---|---|---|---|---|
| avant-metriques | `8b67d10bebf8` | 104,8 / 73,3 / 39,0 | 49,7 / 17,4 / 10,3 | -1,4 s (-2 %) |
| ref | `9789ea034132` | 88,3 / 73,9 / 41,1 | 38,0 / 38,1 / 12,0 | 0,0 s (+0%) |
| vma1 | `49379a331563` | 97,1 / 39,3 / 66,9 | 44,2 / 10,9 / 31,8 | -4,4 s (-8 %) |
| vma2 | `e8d5ba600cf1` | 43,6 / 37,9 / 58,4 | 10,1 / 8,0 / 22,1 | -9,4 s (-16 %) |
| ref-vdso | `44e56d88b343` | 106,0 / 91,6 / 39,9 | 56,3 / 49,5 / 13,2 | +8,2 s (+14 %) |
| vdso-cumul | `cdb228a4ba70` | 84,8 / 52,6 / 36,2 | 30,1 / 17,0 / 9,0 | -13,1 s (-23 %) |
| ref-purge | `f1be478b6845` | 55,3 / 37,4 / 30,7 | 4,1 / 3,0 / 2,6 | -23,5 s (-41 %) |
| purge-cumul | `097c4d73e794` | 41,1 / 45,7 / 39,1 | 1,9 / 2,1 / 2,1 | -15,1 s (-26 %) |
| retour | `cdb228a4ba70` | 61,5 / 36,7 / 67,1 | 20,2 / 9,0 / 28,1 | -5,6 s (-10 %) |

Le fichier `build.txt` de `vdso-cumul` identifie `cdb228a4ba70`. Le lot, déjà présent sur la machine, a été mesuré sans nouveau rapport de bascule dans ce dossier. Les deux essais à chaud du bras cumul à 10 ms moyennent 42,4 s, ceux du bras de référence à 10 ms 34,1 s. La forte dispersion sur une même image limite l’attribution d’un gain à une seule modification. Le préchauffage n’a pas ici de paire isolée. La branche publiée `claude/essai-purge-10ms` porte l’essai séparé `d4e2c207`. Le diagnostic C22 KVM associé à la tête #402 `e8dcd54e` (checkout de fusion `e01dc116`) a réussi 6/6 à 10 ms. La qualification prolongée reste locale et inachevée dans `bo-purge`, le profil produit reste à 0 ms. [Diagnostic CI](https://github.com/bcharthur/bouchaud-os/actions/runs/47171220940/job/144538127384) · [Réconciliation VMA et vDSO](https://github.com/bcharthur/bouchaud-os/pull/402#issuecomment-7394974156)

## Navigation et expériences comparatives

| Environnement et image | Scénario et observation | Limite de la comparaison |
|---|---|---|
| PHYSICAL `8b67d10b`, 5800H | GitHub dépôt Navigateur sans fin à 75 s, Paris 38,9 s, YouTube sans fin en 60–75 s. Sept ouvertures du site bcharthur, dont trois après YouTube, et quatre de YouTube sans faute processus. | Un onglet à la fois, binaire différent du crash initial. La cause du SIGSEGV LibJS en multi-onglets reste ouverte. |
| PHYSICAL `0d1be736`, même machine | GitHub 2/2 en 3,7–5,3 s. YouTube sans fin de chargement à 150 s, exception JavaScript au démarrage de WebContent. | Aucun ratio valide contre un chargement antérieur inachevé. La cause de l’objet indéfini reste à isoler. |
| PHYSICAL `8b67d10b`, #400 | Compilateur Cranelift exécuté, sortie 0, résultat 60824992. WebAssembly 6/6/6 ms contre 191 ms pour le calcul JS (−185 ms, −97 %). | Microbenchmark du calcul. Le comparatif JIT/interpréteur QEMU est distinct. |
| KVM SMP4 périodique forcé, branche #407, politique de `3ad7ae6e` | 10 passes off/on par bras sur la même image. Moyenne des P95 interactifs 1594 → 607 µs (−987 µs, −62 %), P99 1757 → 827 µs. Chaque bras a 9 OK et 1 ÉCHEC. | Off atteint 6,4 ms au pire. On échoue à améliorer la queue sur une passe (2367 contre 2325 µs). Diagnostic `e92f66a8` écarte deux hypothèses. PHYSICAL non joué. |
| Binaire Linux natif (Navigateur `cdfe5f8`) / Bouchaud KVM SMP16 (`86454f201507`), même PC Ryzen 7 7800X3D | Navigateur, Paris, 27,2 / 27,6 s (+0,4 s, +1,5 %). Une paire du 3 décembre, fichiers `linux-essai-rip2.json` et `kvm-wiki/propre.log` du scratchpad Claude. | Linux mesure jusqu’à la sortie du processus, Bouchaud entre les marqueurs start et finish. Les répétitions ne sont pas appariées et les métriques diffèrent. Aucune parité établie. |
| Linux natif, essai CSS local, épingle Navigateur `cdfe5f8` | `ab-workspace/avant-{1,2,3}.txt` 40,0 / 31,4 / 69,1 s. Après 66,9 / 64,2 / 33,4 s. Médianes 40,0 → 64,2 s (+24,2 s, +61 %). | Durée jusqu’à la sortie du processus, variation élevée. Aucun gain du patch de workspace CSS démontré. |

[Navigation du lot 3](https://github.com/bcharthur/bouchaud-os/pull/397#issuecomment-7380175784) · [Navigation et mimalloc du 4 décembre](https://github.com/bcharthur/bouchaud-os/pull/397#issuecomment-7397214332) · [Cranelift](https://github.com/bcharthur/bouchaud-os/pull/400) · [Réveils et résidu](https://github.com/bcharthur/bouchaud-os/pull/407#issuecomment-7395793904)

## Archives des campagnes antérieures

### Navigateur : campagne de performance (`BOUCHAUD_PERF_V1`)

Ce document ne contient que des **mesures** (QEMU TCG, CI).

- Rien n'a été mesuré sous WHPX, sous Windows ni sur le Trigkey.
- On n'y annonce aucun gain qui ne soit pas chiffré.

## Environnement des mesures

- **Plateforme** : QEMU **TCG**, runner GitHub `ubuntu-24.04`, `-smp 4 -m 8192`, image BIOS (`cargo bootimage`).
- **Scénario** : le smoke BrowserHost réel (`tools/ci/run_ladybird_browser_host.sh`), même artefact Navigateur pour tous les bras.
- **Bras du banc** (job `perf-surface`, bilan `tools/ci/bench_ladybird_ab.py`) :
  - `avant-simple` : noyau de `main`, un tampon ;
  - `apres-simple` : noyau de la PR, un tampon ;
  - `apres-double` : noyau de la PR, deux tampons.
- **Démarrages** : 3 démarrages à froid par bras et par passage. Deux passages : 6 démarrages par bras.
- **Statistiques** : médiane et P95 sur les démarrages, jamais sur un seul run.
- **Non mesurés** : WHPX, KVM, Trigkey.

## Résultats

Passage 2 (SHA 0879c46, `LADYBIRD_AB_OK`, 3 smokes fonctionnels sur 3 par bras), p50 / p95 :

| Mesure | avant-simple | après-simple | après-double |
|---|---|---|---|
| Démarrage → bureau (ms) | 8 548 / 9 384 | 8 998 / 9 324 | 9 266 / 11 946 |
| Lancement → 1re image (ms) | 5 994 / 7 755 | 6 390 / 6 728 | 6 657 / 9 179 |
| Présentation moyenne (µs) | 8 748 / 10 014 | 8 673 / 9 750 | 10 546 / 10 752 |
| Présentation, pire cas (µs) | 38 462 / 50 423 | 43 018 / 61 155 | 44 378 / 134 153 |
| RSS total (Kio) | 236 288 | 237 280 | 235 352 |
| CR3 évités / rechargés | n/m | 55 551 / 276 781 | 51 633 / 236 084 |

Passage 1 (SHA deb5028), même protocole :

- présentation moyenne : 7 185 (avant-simple), 6 079 (après-simple) et 9 249 µs (après-double) ;
- démarrage → bureau : le **même noyau** a donné 10,86 s (après-simple) et 9,52 s (après-double).

Passage 3 (SHA b0a354d, même protocole), p50 :

- démarrage → bureau : 9 056 / 10 176 / 9 297 ms (avant-simple / après-simple / après-double) ;
- lancement → 1re image : 6 483 / 8 302 / 6 714 ms ;
- présentation moyenne : 7 188 / 6 535 / 8 543 µs ; pire cas : 47 620 / 30 114 / 36 092 µs.

Dans les trois passages, après-simple est plus lent au démarrage et au lancement, alors qu'après-double, avec le même noyau, ne l'est pas. Ce n'est donc pas imputable au noyau ; l'écart reste inexpliqué.

## Conclusions

- **Bruit.** Sous TCG, les écarts de démarrage d'environ 1 s sont du bruit de runner : le même noyau varie de 1,3 s.
- **CR3 (`BOUCHAUD_CR3_MEME_ESPACE_V1`).** Environ 17 % des rechargements de CR3 sont évités dans Navigateur réel. Aucun gain visible n'est démontré au-delà du bruit en 6 démarrages par bras :
  - présentation moyenne meilleure au passage 1, égale au passage 2 ;
  - pire cas meilleur au passage 1, moins bon au passage 2.
  - Le correctif est sûr : `mm-ng6` vert, P13 vert. Il réduit les vidages de TLB. Il ne suffit pas, seul, à rendre Navigateur fluide.
- **Double tampon : pas de gain net.** Il supprime la déchirure (banc de déchirure : 51–75 compositions mixtes en simple, 0 en double). Mais il coûte :
  - présentation moyenne : +21 % à +52 % ;
  - pire cas : jusqu'à 134 ms au P95.
  - La cause est le rejeu de la zone endommagée dans l'autre tampon (`rejeu_px`).
  - Conséquence : **option** (`run.ps1 -Surface double`), pas défaut.
- **Où est le temps.** Profil `[PERF-RIP]` symbolisé (smoke de `main@39b08e1`) :
  - WebContent : 9 473 échantillons noyau contre 3 477 utilisateur ;
  - BrowserHost : 6 264 contre 594.
  - Le gros des échantillons noyau tombe à la sortie de la fenêtre IF=0 de la commutation de contexte. Prochaine piste mesurable : réduire le nombre de commutations (réveils IPC, `poll`), et non leur seul coût.

## Ce qui n'est pas mesuré

| Sujet | État |
|---|---|
| WHPX SMP1, SMP2, SMP4 | Voir « WHPX sous Windows » ci-dessous : SMP **observé** sur 3 démarrages par configuration, **non qualifié** par le banc (faux rouge corrigé, à relancer) ; Navigateur sous le banc : **NOT_RUN**. |
| Latence entrée → présentation, défilement, onglets, redimensionnement | non instrumentés dans le smoke |
| KVM, Trigkey | non mesurés par ce banc |

## WHPX sous Windows (`BOUCHAUD_WHPX_CPU_V1`)

Machine de l'utilisateur : Windows, QEMU 11.0.50, Ryzen 7 7800X3D. Rien de cette section n'a été exécuté en CI ; la CI exécute le banc avec un faux QEMU.

### Observé, banc `Mesure-Acceleration.ps1 -Repetitions 3 -AvecLadybird` (13/11, `main@8f246db`)

| Configuration | CPU en ligne | Cœurs qui battent | Démarrages | Bureau, temps mural hôte |
|---|---:|---:|---:|---|
| TCG SMP1 | 1 | 1 | 3/3 | 12 à 15 s |
| TCG SMP4 | 4 | 4 | 3/3 | 12 à 15 s |
| WHPX SMP1 | 1 | 1 | 3/3 | 17 à 19 s |
| WHPX SMP2 | 2 | 2 | 3/3 | 17 à 19 s |
| WHPX SMP4 | 4 | 4 | 3/3 | 17 à 19 s |

- Sous WHPX : signature `MicrosoftHv`, aucune `Unexpected VP exit`.
- Verdict du banc : **15 sur 15 `ok=False`, `WHPX_NON_QUALIFIE`**. C'est un **faux rouge du protocole**, pas du système.
  - Avec `-AvecLadybird`, le banc exigeait `BOUCHAUD_UI_FIRST_FRAME`.
  - Mais il montait `ladybird-browser.img`, dont l'autorun normal n'exporte pas `BO_AUTOSTART_BROWSER` : le navigateur s'ouvre au double-clic. Sous `-display none`, personne ne clique.
  - `ladybird_ms` est donc resté vide dans les 15 essais, TCG compris.
- Avant cela, le banc s'arrêtait sur une `IOException` et laissait QEMU orphelin (corrigé par #316).

Observé hors banc, avec `run.ps1 -Doom -Accel whpx -CpuCount 2` (deux démarrages, navigateur ouvert à la main) :

- 2 CPU en ligne, bureau 4,3 et 4,5 s après `kernel-main` (horloge du noyau) ;
- Navigateur : première trame, `document_charge url=https://example.com/` ;
- aucune panique, aucun SIGILL.

### Corrigé dans le banc

Le banc rend deux qualifications indépendantes :

- **A, WHPX/SMP** : accélérateur réel, CPU découverts, CPU en ligne, chaque cœur bat, ordonnanceur, aucune panique, aucune sortie de VP.
  - En SMP1, le noyau mesure désormais aussi le battement : `BOUCHAUD_SMP_BATTEMENT cpu=0`. Avant, la preuve monocœur n'existait pas.
- **B, Navigateur** : lancé sur une **copie de banc** du disque dont l'autorun exporte `BO_AUTOSTART_BROWSER=1`. Le disque d'origine et `scenario-m9` ne sont pas touchés.
  - Le banc relève la première trame, puis, séparément, le document HTTPS chargé.
  - Statuts : `OK`, `ECHEC` (avec cause), `NOT_RUN`, `NON_MESURABLE` (avec cause).
- `run.ps1 -Accel auto` ne choisit WHPX pour Navigateur en SMP que si B est qualifié (`ladybird_smp_max_qualifie`).

### Démarrage : 17 à 19 s (WHPX) contre 12 à 15 s (TCG), ce que cela dit et ne dit pas

- Ces durées sont du **temps mural hôte** depuis le lancement de QEMU. Elles comprennent QEMU, le BIOS et le chargeur, que le noyau ne voit pas.
- Hors banc, sous WHPX, le noyau compte 4,3 à 4,5 s de `kernel-main` au bureau. L'essentiel de l'écart se situe donc hors de l'horloge du noyau, ou dans une configuration différente : 8 Gio et 2 CPU hors banc, contre 4 Gio dans le banc.
- **Non établi.** Pistes à mesurer, toutes des sorties de VM vers QEMU, coûteuses sous WHPX et gratuites sous TCG :
  - lectures disque du chargeur en mode réel via le BIOS : **mesuré sous TCG, voir ci-dessous** ;
  - chaque octet écrit sur le port série : le journal fait environ 1 Mo ;
  - l'APIC émulé dans QEMU (`kernel-irqchip=off`).
- Le banc sépare désormais :
  - **démarrage** : hôte → noyau, noyau → bureau (horloge de l'invité), hôte → bureau ;
  - **navigation** : lancement → première trame, lancement → document HTTPS ;
  - **composition** : `[LB:PERF]` ;
  - **charge CPU** : `[PROC-STAT]` ;
  - **latence d'entrée** : `NON_MESURABLE`, aucune entrée injectée.
- **Rien ne permet de dire que WHPX est plus rapide ou plus lent en usage interactif** : rien n'a été mesuré.
- Les deux environnements ne sont pas directement comparables : CPU différents (TCG `max`, WHPX `qemu64` + SSE4), et un temps hôte incluant des phases que TCG et WHPX traitent très différemment.

### Avant le noyau : 16,4 Mo de Python retirés de l'image de boot (13/11)

La première piste, les lectures disque du chargeur via le BIOS, est **mesurée sous TCG**. L'image de boot pesait 29,3 Mo, dont 16,4 Mo pour l'interpréteur Python (`rustpython.wasm`, `include_bytes!`), que le BIOS charge secteur par secteur avant toute ligne du noyau.

Mesure : temps mural hôte entre le lancement de QEMU et le premier octet du noyau sur COM1. QEMU TCG, SMP2, 2 Gio, même machine, essais **entrelacés**, sans disque de données.

| Image | Taille | Essais | Premier octet du noyau |
|---|---|---|---|
| `main` (Python embarqué) | 29,3 Mo | 8 | 10,0 à 11,6 s |
| témoin : même arbre, interpréteur remplacé par un fichier vide | 12,9 Mo | 4 | 4,8 à 5,2 s |
| `claude/python-hors-noyau` (Python lu sur le disque) | 12,9 Mo | 4 | 5,1 à 5,6 s |

- Gain sous TCG : **environ 5,5 s par démarrage**, soit environ 0,33 s par Mo chargé par le BIOS.
- Le coût n'est pas déplacé vers le démarrage : l'interpréteur n'est lu qu'au premier `python`, en **29 à 38 ms** par le pilote de disque du noyau (`BOUCHAUD_PYTHON_INTERPRETE_CHARGE`), puis gardé en mémoire.
- **WHPX : non mesuré.** On s'attend à un gain au moins aussi grand, puisque chaque lecture BIOS en mode réel y est une sortie de VM, mais rien ne le prouve. La commande `Mesure-Acceleration.ps1` le mesurera : la colonne hôte → noyau doit baisser.
- KVM et matériel : non mesurés.
- Banc de non-régression : `tools/ci/run_python_disque.sh` (job `qemu / python depuis le disque`). Il vérifie :
  - le calcul réel de Python depuis le disque ;
  - un interpréteur lu une seule fois ;
  - le refus nommé sur un disque qui ne le porte pas ;
  - l'image de boot sous 20 Mo.

### Du noyau au bureau : où partent les 5,2 à 5,8 s sous TCG (13/11)

Construction de diagnostic locale (QEMU TCG SMP2, sans navigateur). Points silencieux publiés avec leur temps, analyse de la police chronométrée.

| Étape (horloge de l'invité) | t |
|---|---|
| `kernel-main` | 0 ms |
| ordonnanceur en ligne, premiers fils noyau | 2 770 ms |
| `bureau-entree` (tâche `desktop`) | 2 981 ms |
| analyse de la police DejaVuSans (`fontdue::Font::from_bytes`) | 2 996 → 5 396 ms : **2 401 ms** |
| fond d'écran 1280×720 | 322 ms |
| `bureau-premiere-trame` | 5 784 ms |

Ce que ce relevé établit et n'établit pas :

- **42 % du trajet du noyau au bureau** est l'analyse de la police : 6 253 glyphes, dont toutes les géométries sont calculées d'avance.
- `load_substitutions: false` **n'y change rien** (2 327 et 2 459 ms), et n'est donc pas retenu.
- C'est du calcul flottant, lent sous TCG. **Sous WHPX ou sur le matériel, ce poste n'est pas mesuré.** Pour cette raison, aucune optimisation n'est faite à l'aveugle.
- La ligne permanente `BOUCHAUD_POLICE_ANALYSEE glyphes= duree_ms=` le mesurera dans les journaux WHPX et matériel. On n'optimisera que si elle y pèse.
- Le DHCP ne retarde pas le bureau. La première découverte reste sans réponse (700 ms, aucune trame), la seconde part 1,74 s plus tard et réussit en 1 ms. Le bail (3,6 à 3,8 s) arrive avant la première trame.

## HTTPS du Navigateur (`BOUCHAUD_CA_COMPLET_V2`)

Banc `tools/ci/run_ladybird_https_confiance.sh`, dans le job « Sites réels » :

- **chaîne valide** : page chargée, requêtes servies ;
- **CA inconnue** : refus curl `code=60`, **0 requête** reçue par le serveur ;
- **nom non couvert** : refus curl `code=60`, **0 requête** reçue par le serveur.

Dans les deux refus, Navigateur affiche sa page d'erreur. Le critère n'est donc pas « aucun document chargé » mais « aucune requête servie ».

Sous Windows, `code=60 verify=20` venait d'un bundle tiré du magasin racine **local**, que Windows ne remplit qu'à la demande. `fabrique-bundle.ps1` ajoute la liste Windows Update et le magasin Mozilla de WSL. `diagnostic-https.ps1` distingue une racine absente d'une interception TLS.

## Wikipédia sur le Trigkey : contributions isolées (`BOUCHAUD_PERF_TRIGKEY_V1`, 2026-12-03)

Niveau **PHYSICAL** (Trigkey, Ryzen 7 5800H). Protocole : chaque variante est
déployée par OTA (`bplab deployer`, candidat qualifié, slot sain préservé),
puis trois ouvertures de `https://fr.wikipedia.org/wiki/Paris?t=<epoch>`
(`browser-open remplace=1`, 130 s de série chacune). Chargement = NAV-TRACE
`start` → `finish` (événement `load`, le même que `ladybird --headless`
sous Linux). Rep. 1 = à froid (cache disque `/tmp/ladybird-cache` vidé par le
redémarrage), rep. 2-3 = à chaud (médiane). Chiffres du WebContent principal.
Outils et journaux bruts : `~/.local/share/bouchaud-lab/preuves-locales/ladybird-campagne-20261203/`
(`campagne.py`, `analyse.py`, `resultats.json`).

| Variante (commit) | froid s | chaud s | sys chaud s | fautes chaud | `madvise` chaud | `clock_gettime` noyau |
|---|---|---|---|---|---|---|
| avant métriques (8b67d10b) | 104,8 | 56,2 | 13,9 | 1,50 M | 153 k | 286 k |
| référence (9789ea03) | 88,3 | 57,5 | 25,1 | 2,61 M | 221 k | 168 k |
| + VMA 1 (49379a33) | 97,1 | 53,1 | 21,3 | 2,61 M | 227 k | 200 k |
| + VMA 1+2 (e8d5ba60) | 43,6 | 48,2 | 15,0 | 2,50 M | 243 k | 161 k |
| référence + vDSO (44e56d88) | 106,0 | 65,8 | 31,4 | 3,03 M | 409 k | **0** |
| référence + purge 10 ms (f1be478b) | 55,3 | **34,1** | **2,8** | **0,15 M** | **0** | 1,97 M |
| VMA 1+2 + vDSO (cdb228a4) | 84,8 | 44,4 | 13,0 | 2,46 M | 339 k | 0 |
| idem, remesuré en fin de campagne | 61,5 | 51,9 | 18,6 | 2,98 M | 417 k | 0 |
| VMA 1+2 + vDSO + purge 10 ms (097c4d73) | **41,1** | 42,4 | 2,1 | 0,21 M | 0 | 0 |

Ce que la campagne établit :

- **Variabilité.** La même image (cdb228a4) mesurée deux fois donne 84,8 puis
  61,5 s à froid et 44,4 puis 51,9 s à chaud. Le temps CPU utilisateur varie
  de ±30 % d'une ouverture à l'autre (25 à 35 s) : le coût dominant, le
  planificateur d'invalidation de style du Navigateur, se paie par transaction
  de style, et le découpage des mutations DOM en transactions dépend du
  rythme d'arrivée des ressources. Une contribution inférieure à ~20 % n'est
  donc pas démontrée par trois ouvertures.
- **Purge mimalloc 10 ms** : seule contribution nettement hors du bruit.
  Sur la référence, à chaud : temps noyau 25,1 → 2,8 s (−89 %), fautes
  2,61 → 0,15 M (−94 %), `madvise` 221 k → 0, chargement 57,5 → 34,1 s.
  Coût : +30 à +60 Mo de RSS. Non adoptée tant que C22 (seuils inchangés)
  ne l'a pas validée.
- **vDSO** : `clock_gettime` passe de 168 k–2,9 M appels noyau à 0 dans
  toutes les variantes qui le portent (usage effectif par la libc prouvé).
  Son effet sur le temps de chargement reste dans le bruit.
- **VMA 1 / VMA 2** : baisse du temps noyau (25 → 15 s à chaud avec les
  deux), mais le temps de chargement reste dans le bruit. Depuis #406, la
  carte triée des VMA (`carte_vma.rs`, O(log n + k), rang d'insertion
  explicite) remplace ces deux parcours linéaires ; ils ne sont plus dans
  l'arbre (réconciliation de #402 sur #397, 2026-12-08).
- **Métriques** (8b67d10b, avant le fil de métriques) : pas plus rapide
  (104,8 s à froid). Les « 39 s » historiques mesuraient
  ouverture → `document_charge`, sans contournement du cache : une autre
  définition, pas une régression.
- **Préchauffage** : NOT_RUN (absent de `stage2`, divergence documentée par
  `tools/verifie-chemins-amorcage.py`).

### Part de Bouchaud, part du Navigateur

Même révision Navigateur (cdfe5f858eb5), même page, même PC (Ryzen 7 7800X3D) :
Linux amont 27,2 s, Bouchaud sous KVM 27,6 s ; CPU utilisateur 25,2 contre
25,5 s, noyau 1,1 contre 3,6 s. Niveau KVM pour Bouchaud, une page : pas une
égalité générale. Des piles complètes (gdb, 80 échantillons pendant le
chargement) montrent que **sous Linux aussi** le temps part dans
`ImpactPlanningWorkspace::extend_remaining_posting`,
`drop_in_place<ImpactPlanningWorkspace>` et `Option::default` (un ancien
échantillonneur RIP attribuait mal les adresses de la bibliothèque partagée
et désignait `candidate_changes`). Le coût utilisateur appartient à
Navigateur ; la part propre à Bouchaud est le temps noyau, que la purge 10 ms
ramène au niveau de Linux.

Piste algorithmique (HYPOTHÈSE, non démontrée) : `StyleEngine::add_narrowed_region`
(routing.rs) crée un `ImpactPlanningWorkspace` neuf par ancre candidate d'un
sélecteur relationnel, dans les boucles de `route_from_anchors` et
`route_from_possible_witnesses` ; chaque création redimensionne trois colonnes
jusqu'à l'identité dense de la posting, recopie la posting, puis libère le
tout. Un correctif qui partage le workspace sur ces deux boucles
(`workspace-partage.patch`, hors dépôt) a été mesuré sous Linux, même
révision, même page, 3 répétitions : avant 40,0 / 31,4 / 69,1 s, après
66,9 / 64,2 / 33,4 s. **Gain NON démontré** : la variabilité dépasse l'effet.
Après correctif, les piles désignent encore `extend_remaining_posting`, via
`route_relational_sequence_changes` et `route_relational_anchor`, qui créent
toujours leurs propres workspaces. Prochaine étape : compter les
reconstructions de workspace (instrumentation), puis un A/B déterministe
(cache et contenu figés, ≥ 5 répétitions). Aucune contribution amont tant que
le gain n'est pas mesuré.
