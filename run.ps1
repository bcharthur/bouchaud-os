param(
    [switch]$Fullscreen,

    # Bouchaud OS demarre desormais sur son bureau avec le runtime Ladybird
    # disponible : `.\run.ps1` suffit, et le navigateur s'ouvre par un
    # double-clic sur l'icone "Navigateur". Ce commutateur ne sert plus qu'a
    # ne pas casser les habitudes et les documents qui le mentionnent.
    [switch]$Ladybird,

    # Add /doom and /freedoom1.wad to Ladybird userland disk; start from desktop.
    [switch]$Doom,

    # Revient au userland historique (Qt + CPython + QuickJS). Le navigateur du
    # bureau est alors l'ancien moteur, pas Ladybird.
    [switch]$Legacy,

    [switch]$LadybirdM8,

    [switch]$LadybirdM9Test,

    # Page de depart du mode interactif.
    #
    # La raison de choisir une fixture locale a disparu : elle tenait a ce que
    # resoudre un nom bloquait cinq minutes, ce que la correction DNS a leve
    # (`tools/ladybird/prepare-dns-une-question.py`). Un navigateur dont la page
    # d'accueil vit sur la machine de developpement n'est pas un navigateur.
    #
    # `example.com` plutot qu'un site riche : c'est la seule page publique dont
    # la chaine complete - nom, DNS, TCP, TLS, HTTP, analyse, mise en page,
    # peinture, ecran - soit verte en integration continue. La barre d'adresse
    # est la pour le reste, et elle marche.
    [string]$LadybirdUrl = "https://example.com/",

    # Retire la barre d'outils M11 et revient au comportement de M9 : une seule
    # capture, aucune entree. Utile pour isoler une regression entre le moteur
    # et le chrome : est-ce la page, ou est-ce la barre ?
    [switch]$LadybirdSansChrome,

    # BOUCHAUD_GATE0_AUTOSTART_V1
    # Test reproductible uniquement : ouvre Ladybird M11 automatiquement.
    [switch]$Gate0Autostart,

    # BOUCHAUD_GATE0_TCP_SERIAL_V7
    # Canal serie dedie au runner Gate0. 0 conserve le comportement normal
    # `-serial stdio`. Une valeur >0 fait ecouter QEMU sur loopback et ATTEND
    # la connexion du runner avant de laisser demarrer la VM : aucun octet de
    # boot ne peut donc etre perdu.
    [ValidateRange(0, 65535)]
    [int]$Gate0SerialPort = 0,

    # Memoire donnee a la machine.
    #
    # 12288 Mio est la plus grande valeur **verifiee** : le noyau demarre, la
    # sonde reseau passe, et le temps de demarrage ne prend que trois secondes
    # de plus qu'a 2048 Mio. 16384 reste accepte mais n'a pas pu etre eprouve
    # ici, faute d'un hote assez grand - voir docs/ladybird/M13_DNS.md.
    [ValidateRange(2048, 16384)]
    [Alias('LadybirdRamMiB')]
    [int]$RamMiB = 12288,

    # Nombre de vCPU exposes.
    #
    # Le noyau sait maintenant decouvrir les CPU et demarrer les AP par
    # LAPIC INIT/SIPI. En revanche l'ordonnanceur utilisateur reste UP :
    # les AP secondaires sont parques et les processus Ladybird tournent
    # encore sur le BSP. Le parametre sert donc a valider le bring-up SMP,
    # pas encore a accelerer le navigateur.
    [ValidateRange(1, 16)]
    [Alias('LadybirdCpuCount')]
    [int]$CpuCount = 4,

    # Force le retelechargement de l'artefact Ladybird depuis GitHub Actions.
    [switch]$RefreshLadybird,

    # Run GitHub Actions contenant l'artefact Ladybird.
    # 0 = dernier run reussi de ladybird-native-browser sur la branche courante.
    [long]$LadybirdRunId = 0,

    # Sortie audio hote.
    # Windows : "dsound"
    # Muet    : "none"
    [string]$Audio = "dsound",

    # Acceleration QEMU (BOUCHAUD_WHPX_CPU_V1).
    #
    # auto :
    #   WHPX ; si QEMU ne peut pas initialiser WHPX, relance ANNONCEE en TCG.
    #   Ladybird en SMP : TCG tant que WHPX SMPn n'est pas qualifie.
    # whpx : WHPX seul, sans repli. tcg : TCG seul.
    # none :
    #   pas d'acceleration explicite.
    [string]$Accel = "auto",

    # BOUCHAUD_PERF_V1 -- WHPX : APIC emule par QEMU (off, le chemin connu)
    # ou par Hyper-V (on, moins de sorties de VM ; a qualifier).
    [ValidateSet('off', 'on')]
    [string]$WhpxIrqchip = 'off',

    # BOUCHAUD_PERF_V1 -- surface du navigateur : un tampon (defaut) ou deux.
    # Mesure (CI perf-surface, QEMU TCG, 3 demarrages, p50) : deux tampons
    # suppriment la dechirure et donnent la premiere image ~22 % plus tot,
    # MAIS la presentation moyenne est ~52 % plus lente et le pire cas double
    # (rejeu de la zone endommagee). Pas un gain net : option, pas defaut.
    [ValidateSet('double', 'simple')]
    [string]$Surface = 'simple',

    # Banc A/B WHPX CPU. Les deux bras utilisent le meme bootimage main.
    [string]$BenchmarkBootImage,
    [ValidatePattern('^[0-9a-fA-F]{64}$')]
    [string]$BenchmarkBootSha256,

    # BOUCHAUD_PERF_V1 -- journalisation de DIAGNOSTIC (profil RIP par tic,
    # releves periodiques complets). Sans ce commutateur, la session
    # interactive tourne en journalisation de PRODUCTION ; les evenements
    # critiques, la boite noire et les refus de securite restent emis.
    [switch]$Diagnostic,

    # P10 GPU : construit les fonctions VIRGL et choisit QEMU OpenGL.
    # Strictement opt-in : le lancement normal reste identique.
    [switch]$P10GPU,

    # Met a jour la branche courante avant construction.
    [switch]$Sync,

    # Mode userland classique uniquement.
    [switch]$NoUserlandDownload,

    # Mode userland classique uniquement.
    [switch]$RefreshUserland,

    # Mode userland classique uniquement.
    [switch]$AllowOlderUserland,

    [switch]$Performance,

    # BOUCHAUD_SERVICES_UNIQUES_V2 -- Ladybird : les six services et
    # /bo-navigateur deviennent des liens physiques vers UN executable
    # multi-appels (BouchaudServices, artefact >= 126419b). Le noyau projette
    # leurs pages sur un seul noeud. TCG, 6 paires (PR #373) : lectures disque
    # -49 %, RAM page chargee -50 Mio, premiere trame -2,4 s. Desactive par
    # defaut tant qu'une qualification WHPX n'est pas faite.
    [switch]$ServicesUniques,

    # BOUCHAUD_BANC_AVANT_APRES_V1 -- construit le noyau et le disque, puis
    # s'arrete AVANT QEMU (aucune fenetre). Sert a preparer les bootimages et
    # les disques d'un banc (tools\windows\Banc-AvantApres.ps1).
    [switch]$PreparerSeulement,

    [switch]$VerifierDepotPropre
)

$ErrorActionPreference = "Stop"

if ($Performance -and ($PSBoundParameters.ContainsKey('BenchmarkBootImage') -or $PSBoundParameters.ContainsKey('BenchmarkBootSha256'))) {
    throw 'Performance incompatible avec -BenchmarkBootImage et -BenchmarkBootSha256. Le banc A/B exige -Accel whpx sans repli TCG.'
}

$RepoRoot = $PSScriptRoot
# BOUCHAUD_WHPX_CPU_V1 : modele CPU par accelerateur, lancement journalise,
# verdict lu dans les journaux (tools\windows\BouchaudQemu.psm1).
Import-Module (Join-Path $RepoRoot 'tools\windows\BouchaudQemu.psm1') -Force
# The default Windows DirectSound capture driver is unavailable on some hosts.
# Unless explicitly overridden, -Doom opts into QEMU's safe silent backend.
if ($Doom -and -not $PSBoundParameters.ContainsKey('Audio')) { $Audio = 'none' }

Set-Location $RepoRoot


# =============================================================================
# Helpers
# =============================================================================

function Write-Section {
    param(
        [string]$Text
    )

    Write-Host ""
    Write-Host "=== $Text ===" -ForegroundColor Cyan
}


function Fail {
    param(
        [string]$Message
    )

    Write-Host ""
    Write-Host "ERREUR: $Message" -ForegroundColor Red

    exit 1
}


function Assert-DepotPropre {
    $etat = @(git -C $RepoRoot status --porcelain=v1 --untracked-files=all)
    if ($LASTEXITCODE -ne 0) { Fail "git status a echoue." }
    if ($etat.Count) { Fail ("Depot modifie :" + [Environment]::NewLine + ($etat -join [Environment]::NewLine)) }
}

if ($VerifierDepotPropre) { Assert-DepotPropre }

function ConvertTo-ShellSingleQuoted {
    param(
        [string]$Value
    )

    # L'autorun est interprete par /bin/sh dans l'OS. Une apostrophe ne peut pas
    # apparaitre telle quelle dans une chaine entre apostrophes : on ferme la
    # chaine, on emet une apostrophe echappee, puis on la rouvre, soit la
    # sequence POSIX \'\''. Ne jamais injecter directement une valeur venant du
    # terminal.
    #
    # L'apostrophe est nommee au lieu d'etre ecrite : PowerShell n'echappe pas
    # le guillemet avec une barre oblique inverse, et la version qui essayait
    # rendait TOUT le script inanalysable - `.\run.ps1` refusait de demarrer,
    # quel que soit le mode demande.
    $apostrophe = [string][char]39
    $echappee = $apostrophe + '\' + $apostrophe + $apostrophe

    return $apostrophe + $Value.Replace($apostrophe, $echappee) + $apostrophe
}


function Ensure-Cargo {

    $cargoBin = Join-Path `
        $env:USERPROFILE `
        ".cargo\bin"

    if (Test-Path $cargoBin) {

        $pathEntries = $env:Path -split ";"

        if ($pathEntries -notcontains $cargoBin) {

            $env:Path = "$cargoBin;$env:Path"
        }
    }

    $cargoCommand = Get-Command `
        cargo `
        -ErrorAction SilentlyContinue

    if (-not $cargoCommand) {

        Fail "cargo introuvable. Chemin attendu : $cargoBin"
    }

    $cargoVersion = & cargo --version

    Write-Host `
        "cargo : $cargoVersion" `
        -ForegroundColor DarkGray
}


function Ensure-Python {

    $pythonCommand = Get-Command `
        python `
        -ErrorAction SilentlyContinue

    if (-not $pythonCommand) {

        Fail "Python Windows est introuvable."
    }

    $pythonVersion = & python --version

    if ($LASTEXITCODE -ne 0) {

        Fail "Python est present mais ne peut pas etre execute."
    }

    Write-Host `
        $pythonVersion `
        -ForegroundColor DarkGray
}


function Ensure-GitHubCli {

    $ghCommand = Get-Command `
        gh `
        -ErrorAction SilentlyContinue

    if (-not $ghCommand) {

        Fail "GitHub CLI 'gh' est introuvable."
    }
}


# =============================================================================
# Selection du mode Ladybird
# =============================================================================

$QemuExe = "C:\Program Files\qemu\qemu-system-x86_64.exe"
if ($Performance) {
    if (-not (Test-Path -LiteralPath $QemuExe -PathType Leaf)) { Fail "QEMU introuvable : $QemuExe" }
    Import-Module (Join-Path $RepoRoot 'tools\windows\BouchaudPerformance.psm1') -Force
    $PerformanceHost = Get-BouchaudPerformanceHost -QemuExe $QemuExe
    $PerformanceProfile = Resolve-BouchaudPerformance -Capabilities $PerformanceHost -Explicit $PSBoundParameters
    $Accel = $PerformanceProfile.Accel
    $CpuCount = $PerformanceProfile.CpuCount
    $RamMiB = $PerformanceProfile.RamMiB
    $WhpxIrqchip = $PerformanceProfile.WhpxIrqchip
    $Surface = $PerformanceProfile.Surface
    $P10GPU = $PerformanceProfile.P10GPU
    $Diagnostic = $PerformanceProfile.Diagnostic
}

$ModeCount = @(
    [bool]$Legacy,
    [bool]$LadybirdM8,
    [bool]$LadybirdM9Test
).Where({ $_ }).Count

if ($ModeCount -gt 1) {
    Fail "utiliser un seul mode parmi -Legacy, -LadybirdM8, -LadybirdM9Test"
}

# Ladybird est le mode **normal**. `-Legacy` rend la main au userland
# historique ; les deux autres sont les regressions de la CI.
$LadybirdMode = -not $Legacy

if ($LadybirdM9Test -and -not $PSBoundParameters.ContainsKey("LadybirdUrl")) {
    $LadybirdUrl = "http://10.0.2.2:18080/m9.html"
}

# Le chrome M11 n'a de sens que dans le mode interactif. Le test M9 mesure le
# moteur : lui ajouter une barre d'outils changerait ce qu'il mesure.
$LadybirdInteractif = $LadybirdMode -and -not ($LadybirdM8 -or $LadybirdM9Test)
$LadybirdChrome = $LadybirdInteractif -and -not $LadybirdSansChrome

if ($LadybirdInteractif -or $LadybirdM9Test) {
    $parsedLadybirdUrl = $null
    if (-not [System.Uri]::TryCreate(
        $LadybirdUrl,
        [System.UriKind]::Absolute,
        [ref]$parsedLadybirdUrl
    )) {
        Fail "LadybirdUrl doit etre une URL absolue http:// ou https://"
    }

    if ($parsedLadybirdUrl.Scheme -notin @("http", "https")) {
        Fail (
            "Ladybird accepte http:// et https:// uniquement, pas '{0}'" -f `
                $parsedLadybirdUrl.Scheme
        )
    }
}


# =============================================================================
# Etat de la source
# =============================================================================

& "$RepoRoot\tools\etat-source.ps1" `
    -RepoRoot $RepoRoot `
    -Sync:$Sync

if ($LASTEXITCODE -ne 0) {

    Fail "etat-source.ps1 a echoue."
}


# =============================================================================
# Construction du noyau
# =============================================================================

if ($BenchmarkBootImage -or $BenchmarkBootSha256) {
    if (-not $BenchmarkBootImage -or -not $BenchmarkBootSha256 -or $Accel -ne 'whpx' -or $P10GPU) {
        Fail 'Le bootimage de comparaison exige un fichier, son SHA-256, -Accel whpx et le backend CPU.'
    }
    if (-not (Test-Path -LiteralPath $BenchmarkBootImage -PathType Leaf)) {
        Fail 'Bootimage de comparaison absent.'
    }
    $BootImage = (Resolve-Path -LiteralPath $BenchmarkBootImage).ProviderPath
    $bootHash = (Get-FileHash -LiteralPath $BootImage -Algorithm SHA256).Hash
    if ($bootHash -ne $BenchmarkBootSha256) {
        Fail "SHA-256 du bootimage de comparaison incorrect ($bootHash)."
    }
    Write-Host "Bootimage WHPX commun SHA256=$bootHash"
}
else {
    Write-Section "Construction du noyau"

    Ensure-Cargo

    if ($P10GPU) {
        Write-Host "P10 GPU : compilation noyau avec composition VIRGL" -ForegroundColor Cyan
        & "$RepoRoot\tools\run\cargo-bootimage-safe.cmd" "--features" "p10-universal-present,p10-virgl-experimental"
    }
    else {
        & "$RepoRoot\tools\run\cargo-bootimage-safe.cmd"
    }

    if ($LASTEXITCODE -ne 0) {

        Fail "cargo bootimage a echoue (code $LASTEXITCODE). QEMU ne sera pas lance."
    }


    $BootImage = Join-Path `
        $RepoRoot `
        "target\x86_64-bouchaud_os\debug\bootimage-bouchaud-os.bin"
}

if (-not (Test-Path $BootImage)) {

    Fail "bootimage introuvable : $BootImage"
}


$BootInfo = Get-Item $BootImage

Write-Host (
    "bootimage : {0} ({1:N1} Mio)" -f `
        $BootInfo.FullName, `
        ($BootInfo.Length / 1MB)
) -ForegroundColor Green


# =============================================================================
# Arguments QEMU de base
# =============================================================================

$qemuArgs = @(
    "-drive",
    "format=raw,file=$BootImage"
)


# =============================================================================
# Mode Ladybird
# =============================================================================

if ($LadybirdMode) {

    Write-Section "Ladybird natif"

    Ensure-Python

    $IsLadybirdM8 = [bool]$LadybirdM8
    $IsLadybirdM9Test = [bool]$LadybirdM9Test
    $IsLadybirdM9 = -not $IsLadybirdM8

    $NativeBrowserName = if ($IsLadybirdM8) { "native-browser-m8" } else { "native-browser-m9" }
    $ScenarioName = if ($IsLadybirdM8) { "scenario-m8" } else { "scenario-m9" }


    $NativeBrowserDir = Join-Path `
        $RepoRoot `
        $NativeBrowserName


    $LadybirdImage = Join-Path `
        $RepoRoot `
        "ladybird-browser.img"


    # Le scenario genere ne doit jamais remplacer scenario-m8/m9 dans les sources.
    $ScenarioDir = Join-Path (Join-Path $RepoRoot "target\windows-scenarios") $ScenarioName


    # -------------------------------------------------------------------------
    # Services embarques.
    #
    # ImageDecoder n'est pas facultatif, meme pour une page locale : c'est lui
    # qui installe `Web::Platform::ImageCodecPlugin` dans WebContent. Sans le
    # greffon, la premiere balise <img> rencontree fait tomber
    # `VERIFY(s_the)` - c'est ce qui tuait WebContent sur Wikipedia.
    #
    # RequestServer :
    #   DNS, TCP, TLS, HTTP. Inutile pour la page locale.
    #
    # WebWorker :
    #   pas encore lance : il exige un processus hote capable de repondre au
    #   message synchrone `StartWorkerAgent`. Voir
    #   docs/ladybird/AUDIT_INTEGRATION.md.
    # -------------------------------------------------------------------------

    # BOUCHAUD_ARTEFACT_PERIME_V1
    #
    # `V16_UI_CAPABLE` est ecrit dans l'artefact par le job producteur, a
    # l'etape "Marquer la capacite UI V16", precisement pour dire : cet
    # artefact porte le chrome moderne -- fleches SVG antialiasees, barre
    # d'adresse en texte Skia, polices Web par FontConfig.
    #
    # Personne ne le lisait. La completude d'un artefact se jugeait sur
    # `M9_CAPABLE` et quelques binaires, tous presents dans un artefact
    # d'AVANT ces chantiers. Un artefact telecharge il y a des mois passait
    # donc le controle indefiniment, `run.ps1` annoncait "artefact local
    # deja present", et aucune correction de l'interface n'atteignait
    # jamais la machine.
    #
    # Le symptome ne ressemblait pas du tout a sa cause : on voyait des
    # fleches en pixels et une URL en police bitmap, et on cherchait le
    # defaut dans le code du chrome -- qui etait corrige depuis longtemps.
    #
    # Un marqueur de capacite qui n'est jamais lu ne protege de rien.
    #
    # M8 en est exempt : il affiche une page locale fixe, sans barre
    # d'adresse ni boutons, et sa liste est deliberement minimale.
    #
    # BOUCHAUD_ARTEFACT_PERIME_V2 : un marqueur PAR generation.
    #
    # `V16_UI_CAPABLE` dit "icones SVG, texte Skia, polices FontConfig". Il ne
    # peut rien dire des onglets, de la recherche dans la page, du
    # presse-papiers, du menu contextuel, des telechargements ni des favoris --
    # et un artefact d'avant ce lot le porte quand meme. Exiger les DEUX est ce
    # qui fait qu'une correction d'interface atteint la machine ; c'est
    # precisement la lecon que V16 avait deja coutee une fois.
    $CapaciteUi = "V16_UI_CAPABLE"
    $CapaciteOnglets = "V19_UI_CAPABLE"

    if ($IsLadybirdM8) {
        $RequiredLadybirdFiles = @(
            "WebContent",
            "ImageDecoder",
            "webcontent-bootstrap"
        )
    }
    elseif ($LadybirdInteractif) {
        $RequiredLadybirdFiles = @(
            "BouchaudBrowserHost",
            "WebContent",
            "RequestServer",
            "ImageDecoder",
            "Compositor",
            "WebWorker",
            "WebDriver",
            "webcontent-bootstrap",
            "M9_CAPABLE",
            $CapaciteUi,
            $CapaciteOnglets
        )
    }
    else {
        $RequiredLadybirdFiles = @(
            "WebContent",
            "RequestServer",
            "ImageDecoder",
            "webcontent-bootstrap",
            "M9_CAPABLE",
            $CapaciteUi,
            $CapaciteOnglets
        )
    }


    # =========================================================================
    # Validation / recuperation artefact Ladybird
    # =========================================================================

    # BOUCHAUD_LADYBIRD_ARTIFACT_V7
    # This may be an unpushed local integration branch. Select by the exact
    # Ladybird BUILD RECIPE, not by Git branch or arbitrary latest artifact.
    $ArtefactNavigateur = "bouchaud-ladybird-native-browser"
    $EffectiveLadybirdRunId = [long]$LadybirdRunId
    if ($EffectiveLadybirdRunId -eq 0) {
        Write-Host "Ladybird : selection par empreinte du build (toutes branches)" -ForegroundColor DarkGray
    }
    . (Join-Path $RepoRoot "tools/run/ladybird-artifact.ps1")
    Use-BoLadybirdArtifact -RepoRoot $RepoRoot `
        -TargetDir $NativeBrowserDir `
        -RequiredFiles $RequiredLadybirdFiles `
        -ArtifactName $ArtefactNavigateur `
        -RunId $EffectiveLadybirdRunId `
        -Refresh:$RefreshLadybird

    # =========================================================================
    # Validation minimale M8
    # =========================================================================

    foreach ($file in $RequiredLadybirdFiles) {

        $path = Join-Path `
            $NativeBrowserDir `
            $file


        if (-not (Test-Path $path)) {

            Fail "artefact Ladybird incomplet : $file absent"
        }
    }


    $ResourcesDir = Join-Path `
        $NativeBrowserDir `
        "resources"


    if (-not (Test-Path $ResourcesDir)) {

        Fail "artefact Ladybird incomplet : resources absent"
    }


    $WebContentPath = Join-Path `
        $NativeBrowserDir `
        "WebContent"


    $WebContentInfo = Get-Item $WebContentPath


    # Garde synchronisee avec le plafond actuel du noyau.
    $MaxBootFile = 512MB


    if ($WebContentInfo.Length -gt $MaxBootFile) {

        Fail (
            "WebContent fait {0:N1} Mio, limite Bouchaud actuelle : 512 Mio" -f `
                ($WebContentInfo.Length / 1MB)
        )
    }


    Write-Host (
        "WebContent : {0:N1} Mio" -f `
            ($WebContentInfo.Length / 1MB)
    ) -ForegroundColor DarkGray


    # =========================================================================
    # Fabrication du scenario M8
    # =========================================================================

    Write-Section "Fabrication du disque Ladybird"


    if (Test-Path $ScenarioDir) {

        Remove-Item `
            -Recurse `
            -Force `
            $ScenarioDir
    }


    $LadybirdLibexec = Join-Path `
        $ScenarioDir `
        "usr\libexec\ladybird"


    $LadybirdShare = Join-Path `
        $ScenarioDir `
        "usr\share\ladybird"


    New-Item `
        -ItemType Directory `
        -Path $LadybirdLibexec `
        -Force | Out-Null


    New-Item `
        -ItemType Directory `
        -Path $LadybirdShare `
        -Force | Out-Null


    # =========================================================================
    # WebContent
    # =========================================================================

    Copy-Item `
        (Join-Path $NativeBrowserDir "WebContent") `
        (Join-Path $LadybirdLibexec "WebContent")

    if ($IsLadybirdM9) {
        Copy-Item `
            (Join-Path $NativeBrowserDir "RequestServer") `
            (Join-Path $LadybirdLibexec "RequestServer")
    }


    # =========================================================================
    # ImageDecoder
    #
    # Toujours copie : les images ne dependent pas du jalon reseau.
    # =========================================================================

    Copy-Item `
        (Join-Path $NativeBrowserDir "ImageDecoder") `
        (Join-Path $LadybirdLibexec "ImageDecoder")

    if ($LadybirdInteractif) {
        foreach ($service in @("Compositor", "WebWorker", "WebDriver", "BouchaudBrowserHost")) {
            Copy-Item `
                (Join-Path $NativeBrowserDir $service) `
                (Join-Path $LadybirdLibexec $service)
        }
    }


    # =========================================================================
    # Bootstrap
    # =========================================================================

    Copy-Item `
        (Join-Path $NativeBrowserDir "webcontent-bootstrap") `
        (Join-Path $LadybirdLibexec "webcontent-bootstrap")


    # =========================================================================
    # /bo-navigateur
    #
    # IMPORTANT :
    #
    # En mode -Ladybird, /bo-navigateur n'est PAS le vieux navigateur
    # Qt/Python.
    #
    # Il s'agit du bootstrap qui engendre le vrai WebContent Ladybird.
    # =========================================================================

    $BrowserEntry = if ($LadybirdInteractif) {
        "BouchaudBrowserHost"
    }
    else {
        "webcontent-bootstrap"
    }

    Copy-Item `
        (Join-Path $NativeBrowserDir $BrowserEntry) `
        (Join-Path $ScenarioDir "bo-navigateur")

    if ($ServicesUniques) {
        if (-not $LadybirdInteractif) {
            Fail "-ServicesUniques exige le navigateur interactif (BouchaudBrowserHost)."
        }
        $Unique = Join-Path $NativeBrowserDir "BouchaudServices"
        if (-not (Test-Path $Unique)) {
            Fail "-ServicesUniques : BouchaudServices absent de l'artefact (artefact anterieur a #373 ? relancer avec -RefreshLadybird)."
        }
        Copy-Item $Unique (Join-Path $LadybirdLibexec "BouchaudServices")
        Write-Host "services   : uniques (BouchaudServices + 7 liens physiques)" -ForegroundColor Green
    }


    # =========================================================================
    # Ressources Ladybird
    #
    # Fontes SerenitySans, resource://, etc.
    # =========================================================================

    Copy-Item `
        (Join-Path $ResourcesDir "*") `
        $LadybirdShare `
        -Recurse `
        -Force


    # =========================================================================
    # Configuration fontconfig
    #
    # Elle voyage normalement avec les ressources de l'artefact. On la repose
    # depuis le depot quand l'artefact est anterieur a son introduction : sans
    # elle, le gestionnaire de polices de Skia ne voit aucune police et tout le
    # repli de familles CSS disparait. Voir tools/ladybird/fontconfig/fonts.conf.
    # =========================================================================

    # BOUCHAUD_FONTCONFIG_DEPOT_FAIT_FOI_V1
    #
    # Cette copie etait conditionnee a l'ABSENCE d'un fonts.conf dans
    # l'artefact. La consequence n'etait pas celle qu'on croyait : un artefact
    # construit apres l'introduction du fichier en porte SA version, et la
    # copie du depot n'avait donc plus jamais lieu.
    #
    # Toute correction apportee a tools\ladybird\fontconfig\fonts.conf --
    # dont les alias qui font pointer Arial, Helvetica, Roboto et les
    # generiques CSS vers DejaVu -- restait ainsi sans effet, et le Web
    # continuait de s'afficher dans SerenitySans : une police d'interface
    # geometrique, sans la plupart des lettres accentuees. C'est l'aspect
    # "cartoon" et les carres vides des captures d'ecran.
    #
    # Le depot fait foi. Il est le seul endroit ou ce fichier est relu et
    # corrige ; un artefact ne doit pas pouvoir en imposer une version plus
    # ancienne.
    $FontconfigTarget = Join-Path $LadybirdShare "fontconfig"

    $FontconfigSource = Join-Path `
        $RepoRoot `
        "tools\ladybird\fontconfig\fonts.conf"

    if (Test-Path $FontconfigSource) {

        New-Item `
            -ItemType Directory `
            -Path $FontconfigTarget `
            -Force | Out-Null

        Copy-Item `
            $FontconfigSource `
            (Join-Path $FontconfigTarget "fonts.conf") `
            -Force

        Write-Host `
            "Polices    : fontconfig du depot installe (alias CSS -> DejaVu)" `
            -ForegroundColor DarkGray
    }
    else {
        Write-Host `
            "Polices    : fonts.conf absent du depot, le Web s'affichera en SerenitySans" `
            -ForegroundColor Yellow
    }


    # =========================================================================
    # Page d'accueil
    #
    # BOUCHAUD_PAGE_ACCUEIL_DEPOT_FAIT_FOI_V1
    #
    # Meme lecon que le fonts.conf juste au-dessus, apprise une seconde fois le
    # 16 septembre 2026, et cette fois-ci sur un ecran : le navigateur s'est
    # ouvert sur "No such file or directory (errno=2)" apres 9,4 s de
    # recherche.
    #
    # tools/ladybird/start.html n'etait installee que par
    # tools/ladybird/browser-upstream.sh, donc par la seule reconstruction
    # integrale. L'artefact publie par la CI est construit sur `main`, ou la
    # page n'avait jamais ete poussee : son resources/ ne pouvait pas la
    # contenir, et Stage 2 en exportait quand meme l'URL.
    #
    # Le depot fait foi, et la copie a lieu APRES resources/.
    # =========================================================================

    $StartPageSource = Join-Path `
        $RepoRoot `
        "tools\ladybird\start.html"

    if (Test-Path -LiteralPath $StartPageSource -PathType Leaf) {

        Copy-Item `
            $StartPageSource `
            (Join-Path $LadybirdShare "bouchaud-start.html") `
            -Force

        Write-Host `
            "Accueil    : page du depot installee (bouchaud-start.html)" `
            -ForegroundColor DarkGray
    }
    else {
        Write-Host `
            "Accueil    : start.html absent du depot, le navigateur ouvrira une page d'erreur" `
            -ForegroundColor Yellow
    }


    # =========================================================================
    # Certificats publics pour HTTPS Internet
    # =========================================================================

    if ($IsLadybirdM9) {
        $PublicCABundle = Join-Path `
            $RepoRoot `
            "tools\ladybird\certs\cacert.pem"

        # Sans magasin d'autorites, RequestServer laisse curl retomber sur un
        # chemin decide a la compilation, qui n'existe pas ici : chaque poignee
        # de main TLS echoue, et le symptome ressemble a une panne reseau. On le
        # fabrique donc au lieu d'attendre que l'utilisateur devine.
        # BOUCHAUD_CA_COMPLET_V2 : appele a CHAQUE lancement -- le script rend
        # la main aussitot si le bundle est a jour, et reconstruit un bundle de
        # l'ancien schema (magasin local seul, incomplet : `verify=20`).
        if ($true) {
            $Fabrique = Join-Path `
                $RepoRoot `
                "tools\ladybird\certs\fabrique-bundle.ps1"

            if (Test-Path -LiteralPath $Fabrique -PathType Leaf) {
                Write-Host `
                    "CA HTTPS   : fabrication du magasin d'autorites..." `
                    -ForegroundColor DarkGray

                & $Fabrique -Sortie $PublicCABundle | Out-Null
            }
        }

        if (Test-Path -LiteralPath $PublicCABundle -PathType Leaf) {
            $ScenarioCertDir = Join-Path `
                $ScenarioDir `
                "etc\ssl\certs"

            New-Item `
                -ItemType Directory `
                -Path $ScenarioCertDir `
                -Force | Out-Null

            Copy-Item `
                -LiteralPath $PublicCABundle `
                -Destination (Join-Path $ScenarioCertDir "ca-certificates.crt") `
                -Force

            Write-Host `
                "CA HTTPS   : Mozilla/curl -> /etc/ssl/certs/ca-certificates.crt" `
                -ForegroundColor DarkGray
        }
        elseif ($LadybirdUrl -match '^https://') {
            Fail (
                ("URL HTTPS demandee mais aucun magasin d'autorites : {0}. " +
                 "Lancer tools\ladybird\certs\fabrique-bundle.ps1, ou " +
                 "demander une URL http://.") -f $PublicCABundle
            )
        }
    }


    # =========================================================================
    # Autorun
    # =========================================================================

    $AutorunPath = Join-Path `
        $ScenarioDir `
        "autorun"


    # LF uniquement.
    #
    # Pas de CRLF Windows dans le fichier execute dans Bouchaud OS.
    if ($IsLadybirdM8) {
        $autorun = @(
            'uname',
            'df',
            'echo "=== Ladybird M8 : HTML local dans fenetre Bouchaud ==="',
            'export BO_AUTOSTART_BROWSER=1',
            'export BOUCHAUD_M8=1',
            'desktop',
            ''
        ) -join "`n"
    }
    else {
        # `BO_AUTOSTART_BROWSER` n'est pose que par les regressions de CI, qui
        # n'ont pas de main pour cliquer. Une session normale arrive sur le
        # bureau et attend : le navigateur s'ouvre au double-clic sur l'icone
        # "Navigateur". Un systeme qui ouvre un navigateur tout seul au
        # demarrage n'est pas un systeme, c'est une demonstration.
        #
        # Les variables restent exportees dans les deux cas : le gestionnaire de
        # fenetres transmet l'environnement du shell au client qu'il lance
        # (`kernel::exec::shell_environment`), donc le navigateur lance a la
        # souris recoit exactement la meme configuration.
        $lignesScenario = if ($IsLadybirdM9Test) {
            @(
                'echo "=== Ladybird M9 : HTTP distant via RequestServer ==="',
                'export BO_AUTOSTART_BROWSER=1',
                'export BOUCHAUD_M9_TEST=1'
            )
        }
        elseif ($Gate0Autostart) {
            @(
                'echo "=== GATE0 : autostart Ladybird M11 complet ==="',
                'export BO_AUTOSTART_BROWSER=1',
                'export BOUCHAUD_GATE0=1'
            )
        }
        else {
            @(
                'echo "=== Bouchaud OS : bureau, navigateur au double-clic ==="',
                'echo "Navigateur : double-clic sur l icone, ou menu Demarrer"'
            )
        }

        $chromeLine = if ($LadybirdChrome) { 'export BOUCHAUD_M11=1' } else { 'echo "M11 desactive : capture unique, sans entrees"' }
        $hostLine = if ($LadybirdInteractif) { 'export BOUCHAUD_BROWSER_HOST=1' } else { 'echo "Browser Host desactive : regression M9"' }
        $timezoneLine = if ($LadybirdInteractif) { 'export BOUCHAUD_TIME_ZONE=Europe/Paris' } else { 'echo "Timezone Browser Host inactive"' }
        $popupLine = if ($LadybirdInteractif) { 'export BOUCHAUD_ALLOW_POPUPS=1' } else { 'echo "Popups Browser Host inactifs"' }

        $autorun = @(
            @('uname', 'df') +
            $lignesScenario +
            @(
                'export BOUCHAUD_M9=1',
                "export BOUCHAUD_M9_URL=$(ConvertTo-ShellSingleQuoted $LadybirdUrl)",
                $chromeLine,
                $hostLine,
                $timezoneLine,
                $popupLine,
                # BOUCHAUD_PERF_V1 : surface a deux tampons, journal de production.
                "gui-surface $Surface",
                $(if ($Diagnostic) { 'echo "journal : diagnostic"' } else { 'profil-rip off' }),
                'desktop',
                ''
            )
        ) -join "`n"
    }


    [System.IO.File]::WriteAllText(
        $AutorunPath,
        $autorun,
        [System.Text.UTF8Encoding]::new($false)
    )

    # BOUCHAUD_DOOM_ATELIER_V2 : opt-in only. The existing boot/userland
    # image and launch mode remain unchanged without -Doom.
    if ($Doom) {
        $DoomElf = Join-Path $RepoRoot "target\doom-bouchaud\doom-bouchaud"
        $DoomWad = Join-Path $RepoRoot "tools\doom\wads\freedoom1.wad"
        # New clone or obsolete ET_EXEC: rebuild with portable Zig on Windows.
        $DoomNeedsBuild = -not (Test-Path -LiteralPath $DoomElf -PathType Leaf) -or
            -not (Test-Path -LiteralPath $DoomWad -PathType Leaf)
        if (-not $DoomNeedsBuild) {
            $elfStream = [IO.File]::OpenRead($DoomElf)
            try {
                if ($elfStream.Length -lt 64) {
                    $DoomNeedsBuild = $true
                } else {
                    $elfStream.Position = 16
                    $elfType = @($elfStream.ReadByte(), $elfStream.ReadByte())
                    $DoomNeedsBuild = ($elfType[0] -ne 3 -or $elfType[1] -ne 0)
                }
            } finally { $elfStream.Close() }
        }
        if ($DoomNeedsBuild) {
            $DoomBuilder = Join-Path $RepoRoot 'tools\doom\build-windows.ps1'
            if ($env:OS -ne 'Windows_NT' -or -not (Test-Path -LiteralPath $DoomBuilder -PathType Leaf)) {
                Fail 'DOOM: sources absentes. Build Windows: tools\doom\build-windows.ps1 -NoLaunch; aucun WSL requis.'
            }
            Write-Host 'DOOM: preparation automatique via Zig portable (sans WSL)' -ForegroundColor Cyan
            & $DoomBuilder -Repo $RepoRoot -NoLaunch
            if (-not $?) { Fail 'DOOM: compilation Windows echouee.' }
        }
        if (-not (Test-Path -LiteralPath $DoomElf -PathType Leaf) -or
            -not (Test-Path -LiteralPath $DoomWad -PathType Leaf)) {
            Fail 'DOOM: executable ou Freedoom manquant apres compilation.'
        }
        Copy-Item -LiteralPath $DoomElf -Destination (Join-Path $ScenarioDir "doom") -Force
        Copy-Item -LiteralPath $DoomWad -Destination (Join-Path $ScenarioDir "freedoom1.wad") -Force
        Write-Host "DOOM: added ring3 game and Freedoom IWAD to Atelier disk" -ForegroundColor Green
    }

    # Python (16,4 Mo) n'est plus embarque dans le noyau : il vit sur ce
    # disque et `python` le lit au premier usage (src/lang/python.rs).
    $PythonWasm = Join-Path $RepoRoot "src\assets\python\rustpython.wasm"
    if (Test-Path -LiteralPath $PythonWasm -PathType Leaf) {
        $PythonDir = Join-Path $ScenarioDir "usr\lib\python"
        New-Item -ItemType Directory -Path $PythonDir -Force | Out-Null
        Copy-Item -LiteralPath $PythonWasm -Destination (Join-Path $PythonDir "rustpython.wasm") -Force
    }


    # =========================================================================
    # Fabrication USTAR native Windows
    #
    # AUCUN WSL.
    # AUCUN Linux.
    #
    # Python sert uniquement d'outil de packaging hote.
    #
    # Execution finale :
    #
    # Windows
    #   ->
    # QEMU
    #   ->
    # Bouchaud OS bare-metal
    #   ->
    # WebContent Ladybird
    # =========================================================================

    $TempBuilder = Join-Path `
        $env:TEMP `
        "bouchaud-make-ladybird-image.py"


    $PythonBuilder = @'
import sys
import tarfile
from pathlib import Path


if len(sys.argv) not in (3, 4):
    raise SystemExit(
        "usage: bouchaud-make-ladybird-image.py <scenario> <image> [separes|uniques]"
    )
mode_services = sys.argv[3] if len(sys.argv) == 4 else "separes"
if mode_services not in ("separes", "uniques"):
    raise SystemExit(f"mode de services inconnu: {mode_services}")


root = Path(sys.argv[1]).resolve()
output = Path(sys.argv[2]).resolve()


if not root.is_dir():
    raise SystemExit(
        f"scenario absent: {root}"
    )


# Le bit d'execution ne survit pas a un checkout Windows : cette liste le
# repose au moment d'archiver. Tout binaire ajoute au scenario doit y figurer,
# sinon Bouchaud refuse de l'executer.
#
# WebDriver y manquait alors que run.ps1 le copie depuis l'artefact : il
# arrivait dans l'image sans son bit d'execution. Mesure sous QEMU, cela ne
# l'empeche PAS de demarrer aujourd'hui, parce que `ramfs::can` accorde tout a
# root et que l'autorun tourne en root. L'entree reste due : c'est l'invariant
# annonce juste au-dessus, elle vaut pour tout uid non privilegie, et une image
# ne doit pas dependre du fait que son unique utilisateur soit root.
executables = {
    "bo-navigateur",
    "doom",
    "usr/libexec/ladybird/BouchaudBrowserHost",
    "usr/libexec/ladybird/WebContent",
    "usr/libexec/ladybird/RequestServer",
    "usr/libexec/ladybird/ImageDecoder",
    "usr/libexec/ladybird/Compositor",
    "usr/libexec/ladybird/WebWorker",
    "usr/libexec/ladybird/WebDriver",
    "usr/libexec/ladybird/webcontent-bootstrap",
}


if output.exists():
    output.unlink()


print(
    "[ladybird-image] scenario :",
    root
)

print(
    "[ladybird-image] sortie   :",
    output
)

print(
    "[ladybird-image] format   : USTAR"
)


with tarfile.open(
    output,
    mode="w",
    format=tarfile.USTAR_FORMAT,
) as archive:

    # BOUCHAUD_SERVICES_UNIQUES_V2 : en mode `uniques`, BouchaudServices est
    # archive AVANT tout le reste (avec ses repertoires parents) et les sept
    # noms deviennent des entrees tar de type 1 (lien physique) vers lui :
    # l'indexeur du noyau exige que la cible d'un lien soit deja connue.
    unique_rel = "usr/libexec/ladybird/BouchaudServices"
    liens = {
        "bo-navigateur",
        "usr/libexec/ladybird/BouchaudBrowserHost",
        "usr/libexec/ladybird/WebContent",
        "usr/libexec/ladybird/RequestServer",
        "usr/libexec/ladybird/ImageDecoder",
        "usr/libexec/ladybird/Compositor",
        "usr/libexec/ladybird/WebWorker",
    }
    if mode_services == "uniques":
        if not (root / unique_rel).is_file():
            raise SystemExit(f"mode uniques sans {unique_rel}")
        executables.add(unique_rel)
        tete = {"usr", "usr/libexec", "usr/libexec/ladybird", unique_rel}
    else:
        tete = set()

    paths = sorted(
        root.rglob("*"),
        key=lambda path: (
            path.relative_to(root).as_posix() not in tete,
            path.as_posix(),
        ),
    )


    for path in paths:

        relative = path.relative_to(root).as_posix()

        archive_name = f"./{relative}"

        if mode_services == "uniques" and relative in liens:
            lien = tarfile.TarInfo(archive_name)
            lien.type = tarfile.LNKTYPE
            lien.linkname = f"./{unique_rel}"
            lien.mode = 0o755
            lien.uid = lien.gid = 0
            lien.uname = lien.gname = "root"
            archive.addfile(lien)
            continue


        info = archive.gettarinfo(
            str(path),
            arcname=archive_name,
        )


        # Metadata deterministe.
        info.uid = 0
        info.gid = 0
        info.uname = "root"
        info.gname = "root"


        if path.is_dir():

            info.mode = 0o755

            archive.addfile(info)

            continue


        if relative in executables:

            info.mode = 0o755

        else:

            info.mode = 0o644


        with path.open("rb") as stream:

            archive.addfile(
                info,
                stream,
            )


# ============================================================================
# Alignement disque
# ============================================================================

size = output.stat().st_size

padding = (-size) % 512


with output.open("ab") as stream:

    if padding:

        stream.write(
            b"\0" * padding
        )


    # ========================================================================
    # Zone persistante Bouchaud
    #
    # 262144 secteurs * 512 = 128 Mio, comme tools/userland/mkdisk.sh.
    # ========================================================================

    remaining = 128 * 1024 * 1024

    zero_block = b"\0" * (
        1024 * 1024
    )


    while remaining:

        chunk = min(
            remaining,
            len(zero_block),
        )

        stream.write(
            zero_block[:chunk]
        )

        remaining -= chunk


final_size = output.stat().st_size


if final_size % 512:

    raise SystemExit(
        "image finale non alignee sur 512 octets"
    )


print(
    "[ladybird-image] taille   : "
    f"{final_size:,} octets "
    f"({final_size / 1024 / 1024:.1f} Mio)"
)


print(
    "[ladybird-image] secteurs : "
    f"{final_size // 512:,}"
)


print(
    "[ladybird-image] OK"
)
'@


    [System.IO.File]::WriteAllText(
        $TempBuilder,
        $PythonBuilder,
        [System.Text.UTF8Encoding]::new($false)
    )


    try {

        $ModeServices = if ($ServicesUniques) { "uniques" } else { "separes" }
        python `
            $TempBuilder `
            $ScenarioDir `
            $LadybirdImage `
            $ModeServices


        if ($LASTEXITCODE -ne 0) {

            Fail "fabrication de ladybird-browser.img echouee."
        }
    }
    finally {

        Remove-Item `
            $TempBuilder `
            -Force `
            -ErrorAction SilentlyContinue
    }


    # =========================================================================
    # Validation image
    # =========================================================================

    if (-not (Test-Path $LadybirdImage)) {

        Fail "ladybird-browser.img n'a pas ete genere."
    }


    $LadybirdImageInfo = Get-Item $LadybirdImage


    # Garde haute du noyau.
    #
    # Le plafond porte sur l'ARCHIVE, pas sur l'image : la zone persistante de
    # 128 Mio occupe la fin du disque, apres l'archive, et n'est jamais indexee
    # par `src/fs/tar.rs`. Comparer l'image entiere rejetait des disques
    # parfaitement valides -- et rejetait notamment toute charge Ladybird
    # reelle, qui pese 1038 Mio d'archive plus la zone.
    #
    # `tools/userland/mkdisk.sh` connait les deux tailles et refuse deja une
    # archive hors plafond avec ses chiffres exacts ; il en est le seul juge.
    # Il reste utile de verifier ici que la valeur du noyau et celle de
    # l'outil n'ont pas diverge.
    $ZonePersistante = 128MB
    $MaxArchive = 2048MB
    $ArchiveApprox = $LadybirdImageInfo.Length - $ZonePersistante


    if ($ArchiveApprox -gt $MaxArchive) {

        Fail (
            ("ladybird-browser.img porte {0:N1} Mio d'archive ; " +
             "src/fs/tar.rs n'en indexe que {1:N0} Mio.") -f `
                ($ArchiveApprox / 1MB), ($MaxArchive / 1MB)
        )
    }


    Write-Host (
        "disque Ladybird : {0} ({1:N1} Mio)" -f `
            $LadybirdImageInfo.FullName, `
            ($LadybirdImageInfo.Length / 1MB)
    ) -ForegroundColor Green


    # =========================================================================
    # Second disque QEMU
    #
    # On n'attache PAS tools/userland/userland.img.
    #
    # Celui-ci contient encore le vieux navigateur Qt/Python.
    # =========================================================================

    $qemuArgs += @(
        "-drive",
        "format=raw,file=$LadybirdImage"
    )
}
else {

    # =========================================================================
    # Mode Bouchaud OS classique
    # =========================================================================

    Write-Section "Userland"


    & "$RepoRoot\tools\userland.ps1" `
        -RepoRoot $RepoRoot `
        -NoDownload:$NoUserlandDownload `
        -Refresh:$RefreshUserland `
        -AllowOlder:$AllowOlderUserland


    $userland = Join-Path `
        $RepoRoot `
        "tools\userland\userland.img"


    if (Test-Path $userland) {

        Write-Host (
            "disque userland : {0}" -f `
                $userland
        ) -ForegroundColor Cyan


        $qemuArgs += @(
            "-drive",
            "format=raw,file=$userland"
        )
    }
}


# =============================================================================
# RAM
# =============================================================================

if ($LadybirdMode) {

    $qemuArgs += @(
        "-m",
        "$RamMiB"
    )

    $qemuArgs += @(
        "-smp",
        "$CpuCount"
    )

    if ($CpuCount -gt 1) {
        Write-Host `
            "NOTE: $CpuCount vCPU exposes. Scheduler SMP actif: processus Ladybird repartis sur BSP/AP avec affinite par processus; threads d un meme processus fixes sur le meme CPU." `
            -ForegroundColor Yellow
    }
}
else {

    $qemuArgs += @(
        "-m",
        "2048"
    )
}


# =============================================================================
# Serie
# =============================================================================

if ($Gate0SerialPort -gt 0) {
    $qemuArgs += @(
        "-serial",
        ("tcp:127.0.0.1:{0},server=on,wait=on,nodelay=on" -f $Gate0SerialPort)
    )
    Write-Host (
        "serie Gate0 : tcp://127.0.0.1:{0} (QEMU attend le collecteur)" -f `
            $Gate0SerialPort
    ) -ForegroundColor Yellow
}
else {
    # BOUCHAUD_WHPX_CPU_V1 : la serie reste sur la console ET est copiee dans
    # un journal (diagnostic apres coup, verdict de l'accelerateur reel).
    $JournauxQemu = Join-Path $RepoRoot "target\journaux-qemu"
    New-Item -ItemType Directory -Force -Path $JournauxQemu | Out-Null
    $Horodatage = Get-Date -Format "yyyyMMdd-HHmmss"
    $JournalSerie = Join-Path $JournauxQemu "$Horodatage-serie.log"
    $qemuArgs += @(
        "-chardev",
        ("stdio,id=serie0,logfile={0}" -f ($JournalSerie -replace ',', ',,')),
        "-serial",
        "chardev:serie0"
    )
}


# =============================================================================
# Reseau
# =============================================================================

$qemuArgs += @(
    "-netdev",
    "user,id=net0",

    "-device",
    "e1000,netdev=net0"
)


# =============================================================================
# Audio
# =============================================================================

if ($Audio -eq "none") {

    $qemuArgs += @(
        "-audiodev",
        "none,id=snd0",

        "-device",
        "AC97,audiodev=snd0"
    )
}
else {

    $qemuArgs += @(
        "-audiodev",
        "$Audio,id=snd0",

        "-device",
        "AC97,audiodev=snd0"
    )
}


# =============================================================================
# Acceleration QEMU
# =============================================================================

# BOUCHAUD_WHPX_CPU_V1 : un modele CPU par accelerateur (TCG : max ; WHPX :
# qemu64 + SSSE3/SSE4.1/SSE4.2/POPCNT, sans MPX ni APX), aucun repli TCG
# silencieux. Le pourquoi est dans tools\windows\BouchaudQemu.psm1.
# BOUCHAUD_PERF_V1 : WHPX en SMP pour Ladybird seulement si CETTE machine l'a
# prouve pour CE noyau (tools\windows\Mesure-Acceleration.ps1 ecrit la
# preuve, liee a l'empreinte du bootimage et a l'irqchip).
$WhpxQualifie = $false
$Preuve = Join-Path $RepoRoot "target\whpx-qualification.json"
if ($Accel -eq "auto" -and $LadybirdMode -and $CpuCount -gt 1 -and (Test-Path -LiteralPath $Preuve)) {
    try {
        $q = Get-Content -LiteralPath $Preuve -Raw | ConvertFrom-Json
        $empreinte = (Get-FileHash -LiteralPath $BootImage -Algorithm SHA256).Hash.ToLower()
        # Ladybird en SMP : la qualification B (navigateur reellement lance,
        # premiere trame, HTTPS), pas seulement A (SMP).
        if ($q.bootimage_sha256 -eq $empreinte -and [int]$q.ladybird_smp_max_qualifie -ge $CpuCount -and $q.irqchip -eq $WhpxIrqchip) {
            $WhpxQualifie = $true
        }
    }
    catch { $WhpxQualifie = $false }
}
$Acceleration = Get-BouchaudAccelQemu -Accel $Accel -CpuCount $CpuCount -Ladybird ([bool]$LadybirdMode) `
    -WhpxIrqchip $WhpxIrqchip -WhpxQualifie $WhpxQualifie
Write-Host ("accel      : {0}" -f $Acceleration.libelle) `
    -ForegroundColor $(if ($Acceleration.accel -eq "whpx") { "Green" } else { "Yellow" })
$IndexAccel = $qemuArgs.Count
$NbAccel = @($Acceleration.arguments).Count
$qemuArgs += $Acceleration.arguments


# =============================================================================
# Plein ecran
# =============================================================================

if ($Fullscreen) {

    $qemuArgs += "-full-screen"
}


# =============================================================================
# Demarrage QEMU
# =============================================================================

if ($PreparerSeulement) {
    $disquePrepare = if ($LadybirdMode) { $LadybirdImage } else { "" }
    Write-Host ("PREPARATION_TERMINEE bootimage={0} disque={1}" -f $BootImage, $disquePrepare) -ForegroundColor Green
    if ($VerifierDepotPropre) { Assert-DepotPropre }
    exit 0
}

Write-Section "Demarrage QEMU"


if (-not (Test-Path $QemuExe)) {

    Fail "QEMU introuvable : $QemuExe"
}

if ($P10GPU) {
    if (-not $LadybirdMode) {
        Fail "P10 GPU exige le mode bureau avec Ladybird."
    }
    $gpuDevices = (& $QemuExe -device help 2>&1 | Out-String)
    if ($gpuDevices -notmatch 'virtio-gpu-gl-pci') {
        Fail "P10 GPU : ce QEMU ne fournit pas virtio-gpu-gl-pci / virglrenderer."
    }
    $gpuDisplays = (& $QemuExe -display help 2>&1 | Out-String)
    $displayGL = if ($gpuDisplays -match '(?m)^\s*sdl\b') { 'sdl,gl=on' }
                 elseif ($gpuDisplays -match '(?m)^\s*gtk\b') { 'gtk,gl=on' }
                 else { $null }
    if (-not $displayGL) {
        Fail "P10 GPU : aucune sortie SDL/GTK OpenGL disponible."
    }
    if (@($qemuArgs | Where-Object { $_ -eq '-display' -or $_ -eq '-vga' }).Count -gt 0) {
        Fail "P10 GPU : la configuration graphique QEMU est deja definie."
    }
    $qemuArgs += @('-vga','none','-device','virtio-gpu-gl-pci','-display',$displayGL)
    Write-Host "P10 GPU : $displayGL avec virtio-gpu-gl-pci" -ForegroundColor Cyan
}

if ($LadybirdMode) {

    if ($IsLadybirdM8) {
        $ModeLabel = "Ladybird natif M8"
        $ServiceLabel = "WebContent + ImageDecoder (regression locale)"
        $BrowserChain = "/bo-navigateur -> bootstrap -> ImageDecoder + WebContent"
    }
    elseif ($IsLadybirdM9Test) {
        $ModeLabel = "Ladybird natif M9 TEST HTTP"
        $ServiceLabel = "WebContent + RequestServer + ImageDecoder"
        $BrowserChain = "/bo-navigateur -> bootstrap -> ImageDecoder + RequestServer + WebContent"
    }
    elseif ($LadybirdChrome) {
        $ModeLabel = "Bouchaud Navigateur (Ladybird M11)"
        $ServiceLabel = "BouchaudBrowserHost + WebContent + RequestServer + ImageDecoder + Compositor + WebWorker"
        $BrowserChain = "/bo-navigateur -> BouchaudBrowserHost -> services Ladybird upstream + bridge GUI M11"
    }
    else {
        $ModeLabel = "Ladybird natif M9 interactif (sans chrome)"
        $ServiceLabel = "WebContent + RequestServer + ImageDecoder"
        $BrowserChain = "/bo-navigateur -> bootstrap -> ImageDecoder + RequestServer + WebContent"
    }

    Write-Host `
        "mode       : $ModeLabel" `
        -ForegroundColor Green

    Write-Host `
        "RAM        : $RamMiB Mio"

    Write-Host `
        "vCPU       : $CpuCount (scheduler SMP multi-CPU)"

    Write-Host `
        "navigateur : $BrowserChain"

    Write-Host `
        "services   : $ServiceLabel"

    if ($IsLadybirdM9) {
        Write-Host `
            "URL        : $LadybirdUrl"
    }

    if ($LadybirdChrome) {
        Write-Host `
            "chrome     : barre d'adresse, historique, liens, defilement"

        Write-Host `
            "clavier    : cliquer la barre pour la saisir, Entree pour aller, Echap pour rendre le foyer" `
            -ForegroundColor DarkGray
    }

    Write-Host `
        "Linux/WSL  : aucun"

    Write-Host ""
}
else {

    Write-Host `
        "mode       : Bouchaud OS classique"

    Write-Host `
        "RAM        : 2048 Mio"

    Write-Host ""
}


Write-Host `
    "QEMU :" `
    -ForegroundColor DarkGray


Write-Host `
    $QemuExe `
    -ForegroundColor DarkGray


foreach ($arg in $qemuArgs) {

    Write-Host `
        "  $arg" `
        -ForegroundColor DarkGray
}


Write-Host ""


$FixtureProcess = $null
$FixtureOut = Join-Path $env:TEMP "bouchaud-m9-fixture.out.log"
$FixtureErr = Join-Path $env:TEMP "bouchaud-m9-fixture.err.log"

# La fixture locale sert le test M9 deterministe, et rien d'autre. Le mode
# interactif sort par le NAT de QEMU : la demarrer alors ouvrirait un port sur
# l'hote sans qu'aucun code ne le consulte.
$UseLocalM9Fixture = $LadybirdMode -and $IsLadybirdM9 -and (
    $IsLadybirdM9Test -or
    $LadybirdUrl.StartsWith("http://10.0.2.2:18080/")
)

if ($UseLocalM9Fixture) {
    Remove-Item $FixtureOut, $FixtureErr -Force -ErrorAction SilentlyContinue

    $FixtureScript = Join-Path $RepoRoot "tools\health\fixture_server.py"
    $FixtureProcess = Start-Process `
        -FilePath "python" `
        -ArgumentList @($FixtureScript, "--port", "18080") `
        -RedirectStandardOutput $FixtureOut `
        -RedirectStandardError $FixtureErr `
        -WindowStyle Hidden `
        -PassThru

    Start-Sleep -Milliseconds 600

    if ($FixtureProcess.HasExited) {
        if (Test-Path $FixtureErr) { Get-Content $FixtureErr }
        Fail "fixture HTTP M9 n'a pas demarre"
    }

    Write-Host "fixture M9 : http://10.0.2.2:18080/m9.html" -ForegroundColor DarkGray
}

try {
    # BOUCHAUD_WHPX_CPU_V1 : stderr de QEMU recopie en direct ET journalise.
    if (-not $JournauxQemu) {
        $JournauxQemu = Join-Path $RepoRoot "target\journaux-qemu"
        New-Item -ItemType Directory -Force -Path $JournauxQemu | Out-Null
        $Horodatage = Get-Date -Format "yyyyMMdd-HHmmss"
    }
    $JournalErreurs = Join-Path $JournauxQemu "$Horodatage-qemu.log"
    if ($Performance) {
        Write-BouchaudPerformance -Profile $PerformanceProfile -Capabilities $PerformanceHost `
            -Accel $Acceleration.accel -Reason $PerformanceProfile.Reason
    }
    $QemuExitCode = Invoke-BouchaudQemu -Exe $QemuExe -Arguments $qemuArgs -JournalErreurs $JournalErreurs
    $Verdict = Get-BouchaudVerdictQemu -JournalSerie $JournalSerie -JournalErreurs $JournalErreurs

    # `auto` : WHPX ne s'est pas initialise (rien n'a demarre) -> relance en
    # TCG, ANNONCEE comme telle. Un echec en cours de route (VP exit) n'est
    # jamais masque par une relance.
    $repliTcg = $Acceleration.repli_tcg_explicite -and $Verdict.whpx_indisponible -and -not $Verdict.noyau
    if ($Performance) {
        $repliTcg = Test-BouchaudPerformanceFallback -Profile $PerformanceProfile -Verdict $Verdict
    }
    if ($repliTcg) {
        Write-Host ""
        Write-Host "accel      : WHPX indisponible sur cette machine -> relance en TCG (ce demarrage sera TCG, pas WHPX)" `
            -ForegroundColor Yellow
        $Acceleration = Get-BouchaudAccelQemu -Accel "tcg" -CpuCount $CpuCount -Ladybird ([bool]$LadybirdMode)
        $avant = if ($IndexAccel -gt 0) { @($qemuArgs[0..($IndexAccel - 1)]) } else { @() }
        $apres = @($qemuArgs | Select-Object -Skip ($IndexAccel + $NbAccel))
        $qemuArgs = $avant + $Acceleration.arguments + $apres
        if ($JournalSerie) {
            $JournalSerie = $JournalSerie -replace '-serie\.log$', '-serie-tcg.log'
            $qemuArgs = @($qemuArgs | ForEach-Object { if ($_ -like 'stdio,id=serie0,logfile=*') { "stdio,id=serie0,logfile={0}" -f ($JournalSerie -replace ',', ',,') } else { $_ } })
        }
        $JournalErreurs = $JournalErreurs -replace '-qemu\.log$', '-qemu-tcg.log'
        if ($Performance) {
            Write-BouchaudPerformance -Profile $PerformanceProfile -Capabilities $PerformanceHost `
                -Accel 'tcg' -Reason 'Echec initialisation WHPX. Relance en emulation logicielle.'
        }
        $QemuExitCode = Invoke-BouchaudQemu -Exe $QemuExe -Arguments $qemuArgs -JournalErreurs $JournalErreurs
        $Verdict = Get-BouchaudVerdictQemu -JournalSerie $JournalSerie -JournalErreurs $JournalErreurs
    }
    $CodeVerdict = Write-BouchaudVerdictQemu -Verdict $Verdict -AccelDemande $Acceleration.accel `
        -JournalSerie $JournalSerie -JournalErreurs $JournalErreurs
    if ($QemuExitCode -eq 0 -and $CodeVerdict -ne 0) { $QemuExitCode = $CodeVerdict }
}
finally {
    if ($FixtureProcess -and -not $FixtureProcess.HasExited) {
        Stop-Process -Id $FixtureProcess.Id -Force -ErrorAction SilentlyContinue
        $FixtureProcess.WaitForExit()
    }
}

if ($UseLocalM9Fixture) {
    Write-Host ""
    Write-Host "=== Journal fixture M9 ===" -ForegroundColor DarkGray
    if (Test-Path $FixtureOut) {
        Get-Content $FixtureOut
    }
    if (Test-Path $FixtureErr) {
        Get-Content $FixtureErr
    }

    if ($IsLadybirdM9Test) {
        $fixtureText = if (Test-Path $FixtureOut) { Get-Content $FixtureOut -Raw } else { "" }
        if ($fixtureText -notmatch "M9_FIXTURE_HTTP_OK") {
            Fail "M9 test: aucune requete /m9.html recue par la fixture hote"
        }
    }
}

Write-Host ""

Write-Host (
    "QEMU termine avec le code {0}" -f `
        $QemuExitCode
) -ForegroundColor DarkGray


if ($VerifierDepotPropre) { Assert-DepotPropre }
exit $QemuExitCode
