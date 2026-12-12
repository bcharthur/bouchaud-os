# Console et Télémétrie expérimentales

Base `95ab0678d7a60d419a2bc26f573b5fe1329e2742`. Les deux changements série de #375 sont repris à l’identique. `04fcf79d` devient le bras capacité `64b5b3fb6ba1aaff969c52a4b58f0cba5b96474e`. `7889ca03` ajoute l’attente bornée sans progrès dans le bras vidange `79556bc01d97263a6c2e9bf1bba83bd6222170fc`. Le seul fichier fonctionnel modifié est `src/drivers/serial/uart16550.rs`. [Diff exact des deux bras](https://github.com/bcharthur/bouchaud-os/compare/95ab0678d7a60d419a2bc26f573b5fe1329e2742...79556bc01d97263a6c2e9bf1bba83bd6222170fc) · [PR historique](https://github.com/bcharthur/bouchaud-os/pull/375)

## Première campagne

La charge injecte 20 µs par octet dans le pilote. Le banc historique d’entrelacement joue sur un seul runner par combinaison et enchaîne base, capacité, vidange, vidange, capacité, base. Les 24 bras et les huit témoins panique passent. Chaque témoin retrouve 600 lignes entières, ordonnées, avant la panique. La branche ne change ni le verdict historique, ni la règle de pertes.

| Configuration | Attentes producteur avant → capacité → vidange | Pire retard d’émission par bras, médiane des deux pics | CPU hôte QEMU par bras, médiane |
|---|---|---|---|
| TCG SMP1 | 1 006–1 015 → 0 → 0 | 1,472 → 5,148 → 7,112 s | 12,265 → 11,395 → 11,235 s |
| TCG SMP4 | 1 007–1 011 → 0 → 0 | 1,741 → 5,220 → 7,614 s | 25,030 → 20,460 → 19,080 s |
| KVM SMP1 | 1 064–1 066 → 0 → 0 | 2,838 → 12,665 → 14,739 s | 21,525 → 21,215 → 22,915 s |
| KVM SMP4 | 1 009–1 010 → 0 → 0 | 2,631 → 6,857 → 14,219 s | 30,020 → 31,140 → 23,260 s |

Le bras capacité supprime l’attente producteur sous cette rafale et mobilise 448 Kio statiques supplémentaires. Le pire délai d’émission augmente. Le bras vidange maintient un plafond de six fois la borne d’origine, ce qui peut prolonger l’attente à la fin d’un lot. Le compteur de progrès de ce bras suit l’anneau principal. Le cas où seules les lignes différées avancent demande un témoin distinct. Les secondes de CPU du tableau couvrent l’ensemble de QEMU sur l’hôte. Le coût CPU du fil console et les entrées/sorties de virtualisation restent à mesurer. Les valeurs sous latence injectée ne prédisent pas le coût sous WHPX. [Campagne initiale et archives](https://github.com/bcharthur/bouchaud-os/actions/runs/46177019536)

La campagne nominale emploie la même alternance sans latence injectée. Elle ajoute un arrêt volontaire avec les 600 lignes de la rafale, le code QEMU attendu et le marqueur d’arrêt du noyau. La latence entre observation série du marqueur et sortie QEMU est mesurée à 20 ms près lorsque le marqueur est observé avant la sortie. Elle inclut le chemin d’arrêt complet à partir de cette observation. Le collecteur de temps relaie SIGTERM à QEMU et attend sa sortie. Les bras restent expérimentaux tant que les mesures nominales et interactives ne suffisent pas.

## Séparer les coûts

Mesurer d’abord les étapes déjà instrumentées. L’occupation et les attentes des producteurs isolent l’effet de capacité. Les octets hôte, les compteurs de saturation et le nombre de réveils décrivent la charge. Les émissions du port et les lectures de statut du 16550 nécessitent un échantillonnage distinct par événements QEMU. Mesurer leur surcoût avant de les employer pour chronométrer. Les temps internes dédiés au formatage, copie, verrou et IRQ-off doivent être relevés sur les mêmes phases. Comparer séparément les compteurs noyau/userland existants et les statistiques hôte. Mesurer l’arrêt et la panique avec des bancs distincts du benchmark d’interactivité.

Réserver le chemin panique/arrêt et les marqueurs critiques. Garder les événements fonctionnels utiles et leurs consommateurs CI. Utiliser l’instantané de métriques déjà consommé par le moniteur pour tester une télémétrie structurée avec volumes et pertes comptés. Garder les diagnostics détaillés activables et extraits hors phase mesurée. Tester séparément formatage différé, agrégation sur changement, drainage par lots, réduction des notifications et tampons par CPU. Aucune baisse de coût de ces mécanismes n’est acquise. Les marqueurs série P13, IPC, persistance et Navigateur demeurent des critères de non-régression.

## WHPX SMP1 et SMP4

Utiliser PowerShell 5.1, QEMU identique, 8 Gio, surface simple et `WhpxIrqchip off`. Le dépôt principal reste propre. À partir de `C:\Users\Arthur\RustroverProjects\bouchaud-os` :

```powershell
if (git status --porcelain=v1 --untracked-files=all) { throw 'Depot sale' }
git fetch origin main codex/console-telemetrie-experimentale
$Refs = [ordered]@{
  base = '95ab0678d7a60d419a2bc26f573b5fe1329e2742'
  capacite = '64b5b3fb6ba1aaff969c52a4b58f0cba5b96474e'
  vidange = '79556bc01d97263a6c2e9bf1bba83bd6222170fc'
}
$Sortie = Join-Path $env:USERPROFILE ('bouchaud-console-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $Sortie | Out-Null
$Zip = Join-Path $Sortie 'ladybird.zip'
& cmd.exe /d /s /c ('gh api repos/bcharthur/bouchaud-os/actions/artifacts/14966799459/zip > "{0}"' -f $Zip)
if ($LASTEXITCODE -ne 0 -or (Get-FileHash $Zip).Hash.ToLowerInvariant() -ne '899cd04c542a58657a74cd44a48e3b59eb75fff9c64d9cffc1ea976d04fb60fc') { throw 'ZIP Ladybird invalide' }
foreach ($Bras in $Refs.Keys) {
  $D = Join-Path $Sortie $Bras
  git worktree add --detach $D $Refs[$Bras]
  if ($LASTEXITCODE -ne 0) { throw "Worktree $Bras" }
  Push-Location $D
  try {
    if ((git rev-parse HEAD) -ne $Refs[$Bras]) { throw "SHA $Bras" }
    if ((python tools/ci/ladybird_empreinte.py calcule) -notmatch 'LADYBIRD_EMPREINTE=dcdbf67d16b56a83921054ed7d5ac079d313f23666d3a64f2f669ba6c47091f6 ') { throw 'Recette Ladybird incompatible' }
    Expand-Archive -LiteralPath $Zip -DestinationPath .\native-browser-m9
    python tools/ci/ladybird_empreinte.py lie --manifest .\native-browser-m9\BOUCHAUD_ARTIFACT_MANIFEST.json
    if ($LASTEXITCODE -ne 0) { throw 'Manifeste Ladybird invalide' }
    Copy-Item .\native-browser-m9\BOUCHAUD_ARTIFACT_MANIFEST.json (Join-Path $Sortie "manifest-$Bras.json")
  } finally { Pop-Location }
}
foreach ($Smp in 1,4) {
  $Ordre = if ($Smp -eq 1) { 'base','capacite','vidange' } else { 'vidange','capacite','base' }
  foreach ($Bras in $Ordre) {
    Push-Location (Join-Path $Sortie $Bras)
    try {
      if ((git rev-parse HEAD) -ne $Refs[$Bras]) { throw "SHA $Bras" }
      powershell.exe -NoProfile -File .\run.ps1 -Accel whpx -WhpxIrqchip off -CpuCount $Smp -RamMiB 8192 -Surface simple -Audio none
      if ($LASTEXITCODE -ne 0) { throw "Sortie QEMU $Bras SMP$Smp" }
      $Serie = Get-ChildItem .\target\journaux-qemu\*-serie.log | Sort-Object Name -Descending | Select-Object -First 1
      $Log = Get-Content $Serie.FullName -Raw
      if ($Log -notmatch 'BOUCHAUD_CPU_ISA hyperviseur=MicrosoftHv\b' -or $Log -match 'hyperviseur=TCGTCGTCGTCG' -or
          $Log -notmatch "BOUCHAUD_SMP_BATTEMENT_BILAN battants=$Smp en_ligne=$Smp\b" -or
          $Log -notmatch 'BOUCHAUD_SYSTEM_EXIT raison=(centre_eteindre|menu_quitter|commande_shell) code=16\b') { throw 'Preuve WHPX/SMP/arret invalide' }
      Copy-Item $Serie.FullName (Join-Path $Sortie "$Bras-smp$Smp-serie.log")
      $Modifies = @(git diff --name-only)
      if (@($Modifies | Where-Object { $_ -notlike 'scenario-m9/*' }).Count) { throw 'Modification hors scenario' }
      git diff --binary -- scenario-m9 | Set-Content (Join-Path $Sortie "$Bras-smp$Smp-scenario.diff")
      if ($Modifies.Count) { git restore --worktree -- scenario-m9 }
      if (git status --porcelain=v1 --untracked-files=all) { throw 'Worktree a inspecter' }
    } finally { Pop-Location }
  }
}
```

Jouer le même ordre de gestes pour chaque bras. Attendre le bureau, ouvrir Navigateur, visiter la même page légère puis Google et YouTube, ouvrir et changer des onglets, défiler, fermer puis rouvrir Navigateur, utiliser le Terminal et arrêter l’OS. Conserver les journaux QEMU et les captures. Refaire le bloc en ordre inverse pour mesurer la dispersion. Extraire `BOUCHAUD_CONSOLE_BILAN`, `BOUCHAUD_CONSOLE_CONTRE_PRESSION`, les marqueurs de chargement et de trame, la latence d’entrée et la sortie QEMU. Exécuter l’essai uniquement si le ZIP GitHub est toujours disponible et conforme. Les commandes WHPX n’ont pas été exécutées sur Windows lors de cette reprise.

Le premier essai nominal TCG SMP4 a produit six bancs d’entrelacement valides. La médiane des pics série vaut 254 ms sur la base, 640 ms avec capacité seule et 652 ms avec l’attente de vidange. La médiane des attentes producteur est de 417,5 sur la base et zéro avec le nouveau tampon. Les trois essais d’arrêt se sont terminés avant l’amorçage parce que QEMU refuse le nœud IDE en lecture seule. Le banc corrigé présente une copie inscriptible du BIOS et maintient l’original attesté intact. Un essai local TCG SMP1 a confirmé le code QEMU 33 et la présence des 600 lignes. La reprise GitHub emploie les BIOS historiques vérifiés, avec une reconstruction aux mêmes SHA si l’archive devient indisponible. [Archive de la première mesure nominale TCG SMP4](https://github.com/bcharthur/bouchaud-os/actions/runs/46245947981/artifacts/15304870165)

## Parcours graphique apparié

Le parcours KVM SMP4 a exécuté six démarrages sur le même runner. Les trois BIOS proviennent de la première campagne et conservent leur manifeste de SHA. Le même disque, le même artefact Navigateur et le même collecteur ont été vérifiés et utilisés pour les six bras. Les cinq scénarios exigés sont verts à chaque démarrage. [Archive KVM SMP4 vérifiée](https://github.com/bcharthur/bouchaud-os/actions/runs/46246313007/artifacts/15304722090)

| Mesure | Base | Capacité | Vidange |
|---|---:|---:|---:|
| Clic d’ouverture → première trame | 2 297 ms | 2 297 ms | 2 297 ms |
| Hôte → bureau | 4 558–4 808 ms | 4 807–4 808 ms | 4 558–4 808 ms |
| Page lourde → pixels utiles | 11 164–11 409 ms | 11 420–11 665 ms | 11 664 ms |
| Première molette → trame | 125 ms | 125–378 ms | 379–631 ms |
| Échantillons CPU du fil console | 14–16 % | 12–15 % | 10–15 % |
| Octets série bruts | 525 338–525 784 | 522 776–531 757 | 526 785–533 766 |

Il y a deux ouvertures par bras et deux observations CPU par ouverture. Le collecteur observe certains marqueurs par sondage. Ces mesures n’établissent pas de réduction nette du CPU ou du volume série. La queue de la première molette demande davantage de répétitions avec la même page et le même rythme.

Dans les deux journaux WHPX précédemment fournis pour le SHA `b7cd529b`, les lignes portant `[ladybird-bouchaud]` ou `[LB:…]` représentent 927 193 octets (52,8 %) en SMP1 et 1 138 293 (55,7 %) en SMP4. Ce classement inclut les préfixes de journaux. Les trois plus gros groupes identifiés sont `M9_RS_START_RECU`, `M9_RS_STATE` et `LB:FRAME`. Les deux derniers ont des consommateurs CI existants. Prioriser la mesure du coût de ces événements et le décompte de leur répétition avant d’expérimenter une émission agrégée. Les mesures n’autorisent pas à retirer leurs marqueurs de preuve.

## Qualification nominale et arrêt

Sur `e7f0b7191ac0c2b5086a8178b808df88ba59de17`, les quatre matrices TCG/KVM SMP1/4 sont vertes. Les 24 essais d’entrelacement, les huit témoins de panique et les 12 arrêts propres passent. Les 12 arrêts renvoient le code QEMU 33 et conservent les 600 lignes numérotées. Les quatre archives de matrice ont été vérifiées par SHA-256.

| Configuration | Attentes de la base, sur deux essais | Médiane des pics série, base / capacité / vidange | Observation du marqueur → sortie, base / capacité / vidange |
|---|---:|---:|---:|
| TCG SMP1 | 524–533 | 102 / 237 / 239 ms | 60 / 60 / 60 ms |
| TCG SMP4 | 307–442 | 116 / 216 / 207 ms | 60 / 60 / 40 ms |
| KVM SMP1 | 1 035–1 039 | 1 585 / 5 904 / 5 850 ms | 763 / 723 / 763 ms |
| KVM SMP4 | 835–925 | 1 111 / 4 480 / 4 599 ms | 181 / 181 / 181 ms |

Les deux variantes ont zéro attente producteur dans les 16 bras correspondants. Les pics d’attente d’émission augmentent dans les quatre configurations. Dans ce témoin d’arrêt, un seul passage par bras et configuration permet d’établir l’intégrité et le code de sortie. Il n’établit pas de gain sur la durée de drainage. La fenêtre mesurée commence à l’observation hôte du marqueur et inclut le reste de l’arrêt. Les opérations de polling UART, les sorties de virtualisation et leur coût individuel restent sans mesure directe. [Campagne nominale corrigée](https://github.com/bcharthur/bouchaud-os/actions/runs/46246898685)

## Producteurs série observés sous WHPX

Le script `tools/perf/audit_producteurs_serie.py JOURNAL` compte les octets bruts, y compris préfixes et codes couleur, et les événements par intervalle entre la première et la dernière occurrence horodatée. La précision temporelle des préfixes est d’une seconde. Les deux journaux utilisateur proviennent de `b7cd529b`, avec des sessions et hôtes différents des campagnes KVM.

| Producteur | SMP1, événements / octets / événements par seconde | SMP4, événements / octets / événements par seconde |
|---|---:|---:|
| M9_RS_START_RECU | 359 / 134 923 / 2,244 | 415 / 170 929 / 2,413 |
| M9_RS_STATE | 1 409 / 130 791 / 8,698 | 1 630 / 151 709 / 9,477 |
| LB:FRAME | 465 / 70 234 / 2,888 | 979 / 154 445 / 5,659 |

`M9_RS_START_RECU` est émis par RequestServer lors de la réception d’une requête avec méthode et URL. `M9_RS_STATE` trace les transitions par identifiant de requête. Les deux sont conditionnés par `BOUCHAUD_M9`, activé dans le scénario E2E. Les états `DNSLookup → Error` servent au classement des erreurs externes E2E. `LB:FRAME` décrit les premières trames puis une trame sur 64, et possède une émission distincte après molette. Les scénarios E2E, `surface_declencheur.py` et le banc BrowserHost consomment ces preuves. Un changement de cadence doit donc conserver les événements requis ou adapter les consommateurs avec des témoins.

Les octets et fréquences sont mesurés sur les journaux. Les coûts propres de formatage, copie, verrou, réveil, polling UART et sorties de VM par groupe ne sont pas isolés par ces journaux. Les comptes ci-dessus ne sont pas une mesure de ces coûts. La prochaine comparaison doit garder la recette Navigateur et les scénarios constants et attribuer ces coûts avant de modifier les émissions.

## Producteur et fil de vidange en TCG SMP4

Le producteur compte les débuts de ligne avant de masquer les interruptions et de prendre le verrou. Il réserve puis copie les morceaux contigus de la ligne. Le consommateur émet les lots de 16 octets seulement quand le 16550 annonce une FIFO active et de la place. Une expiration conserve le lot dans le tambour et compte les octets refusés par COM1. Le port sans FIFO conserve une capacité d’un octet. Le bilan publie le temps CPU des tranches terminées du fil, tous cœurs confondus.

| Ordre ABBA | CPU du fil (ms) | Pire attente du verrou (µs) | Pire ajout (µs) |
| --- | ---: | ---: | ---: |
| Référence | 704,94 | 280 | 1 202 |
| Candidat | 545,29 | 95 | 2 454 |
| Candidat | 468,86 | 64 | 1 952 |
| Référence | 790,48 | 157 | 3 293 |

QEMU 10.2.1 TCG SMP4 sous WSL, affinité hôte 0–7, trois écrivains, 200 lignes chacun, 120 processus, charge 160, aucun délai UART injecté. Le témoin provient de `7acfbc5f` avec pour seule modification la lecture du même compteur d’ordonnanceur. Les quatre boots ont livré 600 lignes intactes, dans l’ordre, sans attente de place. La médiane du temps CPU du fil est de 747,71 ms pour le témoin et 507,07 ms pour le candidat. Le pic d’ajout varie selon le boot. La mesure ne couvre ni le temps CPU global du système ni le coût sur le port physique du Trigkey.

Le candidat a livré les 600 lignes avant la panique forcée et 600 lignes lors de l’arrêt normal (sortie QEMU 33). Le collecteur à 20 ms a observé la fin du processus avant de dater le marqueur d’arrêt. Le délai marqueur-vers-sortie reste donc indisponible sur cet essai.
