# Hôtes natifs de qualification KVM4 et KVM8

Les campagnes dédiées P13 attendent `self-hosted`, `Linux`, `X64` et le label `bouchaud-kvm4` ou `bouchaud-kvm8`. L’endurance SMP8 tourne désormais sur runner GitHub standard (classe `SMP8_TCG_HEBERGE`, voir CI_CD_FABRIC.md) ; l’hôte de classe 8 reste réservé aux campagnes P13 dédiées. Les preuves TCG, KVM, WHPX et démarrage physique sont publiées séparément.

| Ressource | Classe 4 | Classe 8 |
|---|---:|---:|
| Cœurs physiques distincts et utilisables | 4 | 8 |
| Quota CPU minimal s’il existe | 4 | 8 |
| RAM à prévoir sur l’hôte | 16 Gio | 32 Gio |
| Espace de travail conseillé | 100 Gio libres | 100 Gio libres |
| Système conseillé | Ubuntu 24.04 LTS natif | Ubuntu 24.04 LTS natif |

Réserver la machine et la maintenir alimentée. Les frères SMT ne comptent qu’une fois. Le préflight vérifie les CPU affines, les quotas cgroup v2 du groupe courant et de tous ses parents, la topologie exposée et les dépendances. Sous KVM il ouvre `/dev/kvm` et crée une VM avec `KVM_CREATE_VM`. L’installateur réutilise les sources Ubuntu signées. Le workflow produit le JSON du préflight dans l’archive du bras.

L’endurance SMP4 hébergée vérifie quatre CPU logiques disponibles et le quota correspondant. Elle publie aussi le nombre de cœurs et le type de virtualisation. Les courtes séries SMP4 ont réussi sur la topologie hébergée à quatre CPU. L’inversion historique demeure un échec qualifié. Le résultat ne suffit pas à admettre cette topologie en classe 8. Dans l’audit de 5 400 réveils SMP8, 2 279 montrent une attente hôte prouvée et 346 une attente d’au moins 1 ms. [Archive vérifiée des 6 300 réveils](https://github.com/bcharthur/bouchaud-os/actions/runs/46172634774/artifacts/15274870211)

## Choisir la machine

Les Ryzen 7 5800H (Trigkey) et 7800X3D disposent chacun de huit cœurs physiques par modèle. La classe 8 dépend du nombre effectivement exposé, du quota, du refroidissement, de la RAM et de la disponibilité réelle de l’hôte pendant la campagne. Lancer les contrôles sur le Trigkey, puis une courte série TCG avec les huit vCPU du banc, avant l’endurance intégrale. La charge soutenue du 5700U est à vérifier sous Linux. Le 7800X3D peut rester sous Windows 11 pour les essais WHPX. Son passage éventuel en classe KVM se fait en démarrant Linux natif.

Pour utiliser le Trigkey temporairement, installer Ubuntu sur un SSD externe USB 3.x, avec partition EFI sur le disque externe, et démarrer ce support via le menu UEFI. Identifier le disque par son modèle et sa capacité dans l’installateur. Débrancher ou désactiver dans l’UEFI le SSD interne pendant l’installation puis pendant l’usage du runner. Prévoir un support distinct pour démarrer Bouchaud OS sur le Trigkey et arrêter le runner avant tout essai physique. Une clé live sans stockage persistant n’offre pas le même espace de travail pour les builds. WSL et les machines virtuelles ne satisfont pas le préflight natif.

Un agent unique peut porter les deux labels si le préflight classe 8 passe. L’agent ne prend qu’un job à la fois. Les bras P13 et l’endurance restent séquentiels sur une machine. Chaque job a besoin d’une nouvelle inscription si l’agent est éphémère. KVM4 exécute trois campagnes indépendantes SMP1/2/4. KVM8 exécute SMP8 strict et un soak de 30 minutes. L’endurance hebdomadaire SMP8 TCG dure toujours 90 minutes par défaut.

## Le Trigkey sans installer Linux

`tools/lab/linux_p13/` construit un Linux entièrement en mémoire, sans aucun pilote de disque (la construction refuse sinon). `construit.sh DOSSIER SHA ADRESSE:PORT` prépare le slot et l'environnement, `recoit.py` les sert et range les preuves, `depose.py` l'installe en candidat A/B à un seul essai. Il joue les scripts officiels, critères inchangés : trois campagnes SMP1/2/4, SMP8 et 30 minutes d'endurance SMP8. Le chargeur revient ensuite seul au système sain. SVM doit être actif dans l'UEFI. Résultat du 29/12/2026 sur le Trigkey (Ryzen 7 5800H, Linux 6.12.123 natif, 8 cœurs) pour `a2c9d49a` : précontrôle, SMP8 et trois campagnes `QUALIFIED` ; endurance SMP8 `NOT_ESTABLISHED`, 0 cycle sur 6 (un gel du noyau au cycle 1 ; sonde d’ordonnanceur `NON_QUALIFIANT` aux cinq autres, charge trop faible). **P13 strict n’est donc pas acquis.** Retour au système sain démontré.

### Résultats sur le Trigkey (29 décembre 2026)

Linux natif, Ryzen 7 5800H, 8 cœurs physiques, `/dev/kvm`. Critères officiels, inchangés.

| SHA | SMP1/2/4 (3 campagnes) | SMP8 | Endurance SMP8 | Verdict |
|---|---|---|---|---|
| `e6d936b3` | 1 et 3 `QUALIFIED`, 2 `NOT_ESTABLISHED` | `QUALIFIED` | 1 805 s réelles, `QUALIFIE` | incomplet |
| `f718876f` | 3 sur 3 `QUALIFIED` | `QUALIFIED` | 1 809 s réelles, 74 cycles, `QUALIFIE` | **complet** |
| `d131b073` | 3 sur 3 `QUALIFIED` | `QUALIFIED` | 1 820 s réelles, 75 cycles, `QUALIFIE` | **complet** |

`d131b073` est la même branche, avec les correctifs #572 à #604. Preuves : SHA‑256 `548276f29c99ace2997836c237647a3779e822a137c086dd959958a909f82825`. Linux y a déclaré le TSC instable et pris HPET.

`f718876f` est la branche `chore/candidat-stabilisation` : `main` à `a2c9d49a` plus les correctifs #572 à #589. La campagne 2 de `e6d936b3` échouait sur la latence au repos, cause traitée par #589. Les diagnostics joints aux campagnes affichent `baseline=NOT_ESTABLISHED` : c'est leur texte fixe, le verdict est la ligne `P13_DEDICATED_RESULT`.

## Préparer Linux

Activer SVM dans l’UEFI. Remplacer la variable `sha` par la tête exacte vérifiée sur GitHub avant de commencer. Depuis le compte administrateur Linux avec le dépôt au SHA à tester :

```bash
git rev-parse HEAD
lscpu -e=CPU,CORE,SOCKET,ONLINE
lsblk -o NAME,MODEL,SIZE,TRAN,MOUNTPOINTS
free -h
df -h /home
tools/ci/preflight-runner-bouchaud.sh installer
sudo -iu bouchaud-runner
```

Le compte `bouchaud-runner` reçoit uniquement le droit KVM supplémentaire avec le groupe `kvm`. Garder `/dev/kvm` accessible en lecture et écriture au groupe. Sous ce compte :

```bash
curl --proto '=https' --tlsv1.2 -fsSLo "$HOME/rustup-init.sh" https://sh.rustup.rs
sh "$HOME/rustup-init.sh" -y --profile minimal --default-toolchain none
. "$HOME/.cargo/env"
git clone https://github.com/bcharthur/bouchaud-os.git "$HOME/bouchaud-os"
cd "$HOME/bouchaud-os"
git checkout --detach '<SHA exact du candidat>'
channel=$(python3 -c 'import tomllib; print(tomllib.load(open("rust-toolchain.toml", "rb"))["toolchain"]["channel"])')
rustup toolchain install "$channel" --profile minimal --component rust-src --component llvm-tools-preview
cargo install bootimage --locked
BOUCHAUD_DEDICATED_HOST=YES python3 tools/ci/p13_kvm_host_preflight.py --min-cpus 8 --output "$HOME/p13-kvm8.json"
mkdir -p "$HOME/actions-runner"
cd "$HOME/actions-runner"
```

## Enrôler un agent jetable

Dans **Settings → Actions → Runners → New self-hosted runner**, choisir Linux x64 et utiliser la commande de téléchargement et l’empreinte SHA-256 affichées par GitHub. Exécuter `config.sh` sous le compte dédié, puis saisir le jeton d’enregistrement temporaire à son invite. Pour un agent dans les deux classes :

```bash
./config.sh --url https://github.com/bcharthur/bouchaud-os --name trigkey-admission \
    --labels bouchaud-kvm4,bouchaud-kvm8 --ephemeral
exit
```

Si l’agent a accès à un groupe GitHub d’organisation, limiter le groupe au dépôt et aux workflows de qualification explicitement autorisés sur des refs de confiance. Pour un dépôt public, contrôler l’approbation des exécutions des contributeurs externes. Si les mécanismes disponibles ne permettent pas de limiter l’exécution aux refs de confiance, conserver l’agent éteint hors des fenêtres de qualification contrôlées, vérifier les jobs en file et utiliser un environnement sacrifiable. L’absence de secrets et l’isolement sont nécessaires même pendant cette fenêtre. Un label seul ne protège pas un runner. Ne conserver sur le système externe ni clés SSH, ni accès GitHub personnel, ni données, ni identifiants de services. Éviter les montages des disques internes, le partage du réseau de confiance, l’accès au socket Docker et les droits sudo du compte de service. Effacer l’environnement de travail entre jobs selon la procédure locale d’exploitation.

Pour lancer le service après cette vérification, sous le compte administrateur :

```bash
cd /home/bouchaud-runner/actions-runner
sudo ./svc.sh install bouchaud-runner
sudo ./svc.sh start
sudo ./svc.sh status
systemctl list-units 'actions.runner.*.service' --type=service
```

L’agent éphémère se désinscrit après son job. En l’absence de job concurrent, relever l’unité systemd exacte et vérifier son PID, son affinité et tous ses cgroups depuis le dépôt de l’administrateur :

```bash
tools/ci/preflight-runner-bouchaud.sh verifier 8 /home/bouchaud-runner/bouchaud-os \
    '<SHA exact du candidat>' 'actions.runner.<dépôt>.<nom>.service' ./p13-kvm8-preflight.json
```

Adapter en classe 4. Le job relit ses propres ressources après son affectation pour éviter de confondre ressources du service et du processus effectif. Vérifier les labels en ligne dans GitHub. Une fois les hôtes disponibles, contrôler la provenance, les préflights, les verdicts et les archives du SHA exact. Déclencher une campagne longue seulement après le préflight et une courte mesure exploitable. [P13 dédié historique, jobs sans agent](https://github.com/bcharthur/bouchaud-os/actions/runs/45997647421)
