#!/usr/bin/env python3
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]

def read(rel: str) -> str:
    p = ROOT / rel
    if not p.is_file():
        print(f"ECHEC: fichier absent: {rel}", file=sys.stderr)
        raise SystemExit(1)
    return p.read_text(encoding="utf-8-sig").replace("\r\n", "\n")

def req(ok: bool, msg: str) -> None:
    if not ok:
        print(f"ECHEC: {msg}", file=sys.stderr)
        raise SystemExit(1)

def strip_rust_noncode(src: str) -> str:
    out = []
    i = 0
    n = len(src)
    state = "code"
    block_depth = 0
    raw_hashes = 0

    while i < n:
        if state == "code":
            if src.startswith("//", i):
                out.extend("  ")
                i += 2
                state = "line"
            elif src.startswith("/*", i):
                out.extend("  ")
                i += 2
                block_depth = 1
                state = "block"
            elif src[i] == '"':
                out.append(" ")
                i += 1
                state = "string"
            elif src[i] == "r":
                j = i + 1
                while j < n and src[j] == "#":
                    j += 1
                if j < n and src[j] == '"':
                    raw_hashes = j - (i + 1)
                    out.extend(" " * (j - i + 1))
                    i = j + 1
                    state = "raw"
                else:
                    out.append(src[i])
                    i += 1
            else:
                out.append(src[i])
                i += 1

        elif state == "line":
            if src[i] == "\n":
                out.append("\n")
                state = "code"
            else:
                out.append(" ")
            i += 1

        elif state == "block":
            if src.startswith("/*", i):
                out.extend("  ")
                i += 2
                block_depth += 1
            elif src.startswith("*/", i):
                out.extend("  ")
                i += 2
                block_depth -= 1
                if block_depth == 0:
                    state = "code"
            else:
                out.append("\n" if src[i] == "\n" else " ")
                i += 1

        elif state == "string":
            if src[i] == "\\" and i + 1 < n:
                out.extend("  ")
                i += 2
            elif src[i] == '"':
                out.append(" ")
                i += 1
                state = "code"
            else:
                out.append("\n" if src[i] == "\n" else " ")
                i += 1

        elif state == "raw":
            end = '"' + ("#" * raw_hashes)
            if src.startswith(end, i):
                out.extend(" " * len(end))
                i += len(end)
                state = "code"
            else:
                out.append("\n" if src[i] == "\n" else " ")
                i += 1

    return "".join(out)

def rust_call_present(code: str, path: str) -> bool:
    return re.search(r"(?<![A-Za-z0-9_])" + re.escape(path) + r"\s*\(", code) is not None

def function_body(src: str, signature: str) -> str:
    start = src.find(signature)
    if start < 0:
        return ""
    brace = src.find("{", start)
    if brace < 0:
        return ""
    depth = 0
    for i in range(brace, len(src)):
        if src[i] == "{":
            depth += 1
        elif src[i] == "}":
            depth -= 1
            if depth == 0:
                return src[brace + 1:i]
    return ""

# Autotest exact du bug V3.
fake_safe = """
// sans pci::init().
let texte = "pci::init()";
/* net::demarre(); */
"""
fake_bad = """
pci::init();
"""
safe_code = strip_rust_noncode(fake_safe)
bad_code = strip_rust_noncode(fake_bad)
req(not rust_call_present(safe_code, "pci::init"),
    "autotest scanner: commentaire/chaine pris pour un appel")
req(rust_call_present(bad_code, "pci::init"),
    "autotest scanner: vrai appel PCI non detecte")
print("BOUCHAUD_STAGE2_GUARD_SCANNER_SELFTEST_OK")

cargo = read("Cargo.toml")
main = read("src/main.rs")
bringup = read("src/platform/pc/bringup.rs")
pcmod = read("src/platform/pc/mod.rs")
gfx = read("src/drivers/display/bochs.rs")
stage2 = read("src/platform/pc/stage2.rs")
wm = read("src/gui/window_manager.rs")
# BOUCHAUD_BUREAU_RING3_V1 : le fil du bureau, a part de sa boucle.
fil = read("src/gui/fil_noyau.rs")
build = read("tools/reference/build-reference-stage2.ps1")
window = read("src/gui/window.rs")
widgets = read("src/gui/widgets.rs")
widgets_v15 = read("src/gui/widgets_v15.rs")
gui_font = read("src/gui/font.rs")
stage2_preview = read("src/gui/stage2_preview.rs")
mouse_facade = read("src/drivers/input/ps2_mouse.rs")
mouse_state = read("src/drivers/input/mouse/etat.rs")
mouse_ps2 = read("src/drivers/input/mouse/ps2.rs")
mouse_packet = read("src/drivers/input/mouse/paquet.rs")
commands = read("src/shell/commands.rs")
shell = read("src/shell/mod.rs")
ladybird_prepare = read("tools/reference/prepare-reference-ladybird.ps1")
ladybird_make = read("tools/reference/make-reference-ladybird-image.py")
ladybird_verify = read("tools/reference/verify-reference-ladybird-image.py")
ladybird_run = read("tools/reference/run-reference-stage2-ladybird.ps1")

stage2_code = strip_rust_noncode(stage2)
wm_code = strip_rust_noncode(wm)

req('reference-desktop = ["reference-bringup"]' in cargo,
    "feature reference-desktop absente")
req('feature = "reference-desktop"' in main,
    "route reference-desktop absente")
req("stage2::run(boot_info)" in main,
    "kernel_main ne route pas vers Stage 2")
req("pub fn validate_uefi_stage1" in bringup,
    "validation UEFI partagee absente")
req("pub mod stage2;" in pcmod,
    "module Stage 2 absent")

for token in (
    "BOUCHAUD_STAGE2_GOP_BACKEND",
    "install_firmware_framebuffer",
    "firmware_resolution",
    "firmware_scale_milli",
    "FIRMWARE_FB",
    "present_firmware_full",
):
    req(token in gfx, f"backend GOP incomplet: {token}")

req("FramebufferPixelFormat::Rgb" in gfx and "FramebufferPixelFormat::Bgr" in gfx,
    "backend GOP ne gere pas explicitement RGB/BGR")
req("core::ptr::write_volatile" in gfx,
    "ecriture volatile GOP absente")
req("core::ptr::read_volatile" in gfx,
    "readback GOP absent")

req(
    stage2.find("kernel::process::init()") < stage2.find("gui::desktop::run()"),
    "process::init doit preceder le lancement du desktop",
)

for token in (
    "BOUCHAUD_STAGE2_WM_RUNTIME_READY",
    "cpu_local::register_bsp()",
    "cpu_local::mark_online",
    "gdt::init()",
    "idt::init()",
    "interrupts::init()",
    "usermode::init()",
    "users::init()",
    "ramfs::fs().init()",
    "kernel::process::init()",
    "gui::desktop::run()",
):
    req(token in stage2, f"runtime Stage 2 incomplet: {token}")

required_ladybird_calls = (
    "arch::x86_64::pci::init",
    "drivers::ata::probe",
    "drivers::ata_bloc::installe",
    "fs::tar::mount_data_disk",
    "fs::persistance::monte",
    "kernel::sysroot::install",
    "net::demarre",
)
for call in required_ladybird_calls:
    req(rust_call_present(stage2_code, call),
        f"Stage 2 FINAL V2 n'initialise pas Ladybird: {call}()")

# `arch::x86_64::init()` reste interdit : Stage 2 en fait un SOUS-ENSEMBLE a la
# main -- GDT, IDT, interruptions, usermode -- et l'appeler en entier
# rappellerait `pci::init()` a un moment ou le contrat ne le veut pas.
forbidden_calls = (
    "arch::x86_64::init",
)
for call in forbidden_calls:
    req(not rust_call_present(stage2_code, call),
        f"Stage 2 FINAL V2 appelle un sous-systeme hors contrat: {call}()")

# LE SMP N'EST PLUS INTERDIT, IL EST ORDONNE
#
# Cette regle interdisait `smp::init_probe()` et `smp::enable_scheduler()`.
# Elle datait d'un Stage 2 strictement BSP-only, et le code l'a depassee : la
# sonde SMP et la liberation des AP y sont maintenant voulues.
#
# Une regle qui interdit ce que le code fait exprès ne protege plus rien -- et
# elle etait rouge, donc ignoree, donc elle ne protegeait plus rien du tout.
# Ce qui reste vrai, en revanche, et qui compte davantage : les AP attendent
# derriere `SCHEDULER_ENABLED` pendant tout l'amorcage, et ne sont liberes
# qu'une fois le runtime pret. Liberes plus tot, ils entreraient dans un
# ordonnanceur dont les processus n'existent pas encore.
#
# L'interdiction devient donc un ORDRE, qui est la propriete qu'on voulait.
_ancre_runtime = stage2_code.find("kernel::process::init()")
for call in ("smp::init_probe", "smp::enable_scheduler"):
    position = stage2_code.find(call)
    req(position >= 0,
        f"Stage 2 ne demarre plus le SMP: {call}() a disparu")
    req(_ancre_runtime >= 0 and position > _ancre_runtime,
        f"Stage 2 appelle {call}() AVANT que le runtime soit pret ; les AP "
        f"entreraient dans un ordonnanceur dont les processus n'existent pas")
print("BOUCHAUD_STAGE2_LADYBIRD_CALL_SCAN_OK")

req("stage2_preview::interactive_loop" not in stage2_code,
    "Stage 2 appelle encore la preview interactive")
req("stage2_preview::render_once" not in stage2_code,
    "Stage 2 appelle encore la preview statique")

run_body = function_body(fil, "pub fn run()")
req(run_body, "fil_noyau::run introuvable")
req('task::run_noyau(fil_bureau, "desktop");' in run_body,
    "fil_noyau::run doit lancer un vrai fil noyau")
req("boucle();" not in run_body,
    "fil_noyau::run ne doit jamais executer boucle() depuis le fil de boot")

fil_body = function_body(fil, "fn fil_bureau()")
req(fil_body, "fil_bureau introuvable")
req("BOUCHAUD_STAGE2_DESKTOP_TASK_ENTER" in fil_body,
    "preuve d'entree dans le fil desktop absente")
# BOUCHAUD_BUREAU_RELEVE_V1 : le demarrage et la releve finissent par le meme
# corps, `vit`, qui seul sert le bureau et seul termine le fil.
releve_body = function_body(fil, "pub fn fil_bureau_releve()")
req(releve_body, "fil_bureau_releve introuvable")
for nom, corps in (("fil_bureau", fil_body), ("fil_bureau_releve", releve_body)):
    req(corps.rstrip(" \n}").endswith("vit()"),
        f"{nom} ne finit pas par vit()")
    req("boucle();" not in corps,
        f"{nom} lance la boucle du WM sans passer par vit()")
vit_body = function_body(fil, "fn vit()")
req(vit_body, "vit introuvable")
# BOUCHAUD_BUREAU_RING3_V1 : la boucle du bureau tourne dans son programme, jamais
# dans le noyau ; ce fil le sert.
req("kernel::bureau::tient()" in vit_body and "boucle();" not in vit_body,
    "le fil du bureau ne sert plus /bin/bureau, ou tourne la boucle lui-meme")
programme = read("userland/services/bureau/src/main.rs")
req("window_manager::boucle();" in programme, "/bin/bureau ne lance pas la boucle du WM")
req("task::exit_current(0)" in vit_body,
    "le fil du bureau ne termine pas via task::exit_current")

for token in (
    "BOUCHAUD_STAGE2_WINDOW_MANAGER_READY",
    "BOUCHAUD_STAGE2_INPUT_READY",
    "BOUCHAUD_STAGE2_CLICK_DISPATCHED",
    "BOUCHAUD_STAGE2_LADYBIRD_LAUNCHED",
    "handle_click(mx, my",
    "stage2::demarre_la_souris_ps2();",
    "Client::lance(",
):
    req(token in wm, f"window manager interactif incomplet: {token}")

req("Ladybird differe" not in wm,
    "Ladybird est encore bloque dans reference-desktop")
req("handle_click(mx, my" in wm_code,
    "appel reel a handle_click absent")

req('"uefi-boot,reference-bringup,reference-desktop"' in build,
    "feature set du builder Stage 2 incorrect")
req("bouchaud-reference-stage2.img" in build,
    "image Stage 2 dediee absente")
req("verifie-reference-uefi-elf.py" in build,
    "verification ET_DYN absente")

# --- Contrat de cloture Stage 2 : viewport natif -----------------------------
for token in (
    "pub fn width() -> usize",
    "pub fn height() -> usize",
    "set_canvas_size(native_width, native_height)",
    "present_firmware_rect",
    "GOP firmware natif actif",
):
    req(token in gfx, f"viewport natif incomplet: {token}")

req("BOUCHAUD_STAGE2_NATIVE_VIEWPORT_OK" in stage2,
    "marqueur viewport natif absent")
req("BOUCHAUD_STAGE2_LADYBIRD_RUNTIME_OK" in stage2,
    "marqueur runtime Ladybird absent")
req("BOUCHAUD_STAGE2_PAGE_ACCUEIL" in stage2,
    "annonce de la page d'accueil absente")
req("BOUCHAUD_STAGE2_PAGE_ACCUEIL_ABSENTE" in stage2,
    "alerte page d'accueil manquante absente")
# BOUCHAUD_TRACE_RESEAU_A_LA_DEMANDE_V1 : la trace reseau de Ladybird coute
# un coeur sur deux au chargement (releve WHPX du 18/11) ; elle n'est plus
# exportee par defaut, et rien ne doit la remettre en douce.
req('set_exported_for_boot("BOUCHAUD_M9", "1")' not in stage2,
    "BOUCHAUD_M9 exporte par defaut : trace reseau sur la console a chaque requete")
req("BOUCHAUD_TRACE_RESEAU_A_LA_DEMANDE_V1" in stage2,
    "decision trace reseau a la demande non documentee dans stage2")
# BOUCHAUD_CONTOURNEMENTS_SANS_TRACE_V1 : sans BOUCHAUD_M9 exporte, tout ce
# qu'il garde disparait du produit. Il ne doit donc garder que des SONDES : le
# drainage du corps (reveil de notificateur manquant) et la reprise d'une
# entree DNS vide sont des contournements, et s'executent toujours.
m9_source = (ROOT / "tools/ladybird/prepare-m9-source.py").read_text()
m16_dns = (ROOT / "tools/ladybird/prepare-m16-dns.py").read_text()
drain = [l for l in m9_source.splitlines() if "read_notifier->on_activation)" in l and l.lstrip().startswith("if (")]
req(len(drain) == 1 and "BOUCHAUD_M9" not in drain[0] and "bouchaud_trace" not in drain[0],
    "drainage du corps M9 conditionne par la trace BOUCHAUD_M9 : absent du produit")
req('if (getenv("BOUCHAUD_M9") != nullptr) {\n                bool wants_address' not in m16_dns
    and "wants_address && result.is_done()" in m16_dns,
    "reprise DNS d'entree vide conditionnee par la trace BOUCHAUD_M9 : absente du produit")
for token in (
    # Le lancement doit rester possible sans reseau; la recherche est explicite.
    # L'URL litterale a quitte l'appel pour une constante : c'est elle qu'on
    # verifie maintenant, et elle sert AUSSI a constater la presence du fichier
    # au demarrage, ce que l'appel seul ne permettait pas.
    'set_exported_for_boot("BOUCHAUD_M9_URL", URL_ACCUEIL)',
    'const URL_ACCUEIL: &str = "file:///usr/share/ladybird/bouchaud-start.html";',
    'const CHEMIN_ACCUEIL: &str = "/usr/share/ladybird/bouchaud-start.html";',
    'set_exported_for_boot("BOUCHAUD_M11", "1")',
    'set_exported_for_boot("BOUCHAUD_BROWSER_HOST", "1")',
):
    req(token in stage2, f"environnement Ladybird incomplet: {token}")
req("pub fn set_exported_for_boot" in shell,
    "API boot -> environnement shell absente")
req("viewport GOP non natif" in stage2,
    "invariant physical==logical absent")

for rel, src in (
    ("src/gui/window_manager.rs", wm),
    ("src/gui/fil_noyau.rs", fil),
    ("src/gui/window.rs", window),
    ("src/gui/widgets.rs", widgets),
    ("src/gui/widgets_v15.rs", widgets_v15),
    ("src/gui/font.rs", gui_font),
    ("src/gui/stage2_preview.rs", stage2_preview),
):
    req("fb::WIDTH" not in src and "fb::HEIGHT" not in src,
        f"{rel}: depend encore des dimensions compile-time")

req("use crate::gui::framebuffer::{HEIGHT, WIDTH};" not in window,
    "window.rs depend encore de WIDTH/HEIGHT compile-time")
req("const fn rect_maximise" not in window and "const fn zone_maximale" not in window,
    "geometrie maximisee encore compile-time")

req("crate::drivers::gfx::{WIDTH, HEIGHT}" not in mouse_facade,
    "souris encore bornee par constantes compile-time")
req("crate::drivers::gfx::width()" in mouse_ps2
    and "crate::drivers::gfx::height()" in mouse_ps2,
    "centrage souris runtime absent")
req("crate::drivers::gfx::width()" in mouse_packet
    and "crate::drivers::gfx::height()" in mouse_packet,
    "bornes souris runtime absentes")

# Le chemin GOP ne doit plus projeter le canvas 800x600 vers le scanout.
gfx_code = strip_rust_noncode(gfx)
req("dy.saturating_mul(height()) / fb.height" not in gfx_code,
    "projection verticale legacy encore presente")
req("dx.saturating_mul(width()) / fb.width" not in gfx_code,
    "projection horizontale legacy encore presente")

# `present_rect` GOP doit alimenter les compteurs du dernier maillon.
req("PRESENTS_COPIES.fetch_add" in gfx
    and "PIXELS_COPIES_LFB.fetch_add" in gfx
    and "DERNIER_PRESENT_RECT.store" in gfx,
    "accounting GOP damage incomplet")

# --- Contrat de cloture Stage 2 : shell graphique robuste --------------------
# `tree` et `find` ne tiennent plus le verrou du VFS : ils sont hors du noyau, et
# leur parcours y reste iteratif et borne.
parcours_outils = read("userland/apps/outils/parcours.rs")
req("fn tree" not in commands and "fn find" not in commands and "c::outils(line, *cwd)" in read("src/shell/mod.rs")
    and "BOUCHAUD_TREE_ITERATIF_V1" in parcours_outils and "INDENTATION_MAX" in parcours_outils,
    "tree/find de retour dans le noyau, ou parcours non borne")
# BOUCHAUD_TREE_ITERATIF_V1 remplace la recursion par un parcours pur et iteratif,
# hors du noyau : aucun chemin du shell ne peut plus imprimer sous le verrou VFS.
req("fn tree_rec(" not in commands + parcours_outils, "tree redevenu recursif")


# --- Contrat Stage 2 FINAL V2 : image et runner Ladybird ---------------------
for token in (
    "BouchaudBrowserHost",
    "WebContent",
    "RequestServer",
    "ImageDecoder",
    "Compositor",
    "WebWorker",
    "WebDriver",
    "V16_UI_CAPABLE",
    "V19_UI_CAPABLE",
):
    req(token in ladybird_prepare, f"preparation Ladybird incomplete: {token}")

for token in (
    "tarfile.USTAR_FORMAT",
    "128 * 1024 * 1024",
    "usr/libexec/ladybird/BouchaudBrowserHost",
):
    req(token in ladybird_make, f"image builder Ladybird incomplet: {token}")

for token in (
    "BOUCHAUD_REFERENCE_LADYBIRD_IMAGE_OK",
    "ca-certificates.crt",
    "fontconfig/fonts.conf",
):
    req(token in ladybird_verify, f"validation image Ladybird incomplete: {token}")

# Le runner construit ses arguments PowerShell dans $ArgsQemu, et non
# dans l'ancienne syntaxe Python de liste de paires double-quotees.
# Verifier la sémantique de la ligne QEMU plutot que son style de guillemets.
def verifier_contrat_qemu_ladybird(source: str) -> list[str]:
    def paire(option: str, valeur: str) -> bool:
        motif = r"['\"]" + re.escape(option) + r"['\"]\s*,\s*['\"]" + re.escape(valeur) + r"['\"]"
        return re.search(motif, source) is not None

    erreurs = []
    def exige(vrai: bool, raison: str) -> None:
        if not vrai:
            erreurs.append(raison)

    exige(paire("-machine", "pc"), "QEMU n'utilise plus la machine pc")
    exige(bool(re.search(r"['\"]-drive['\"]\s*,\s*['\"]if=ide,index=0,media=disk,format=raw,file=\$Image,snapshot=on['\"]", source)),
          "disque système IDE 0 en snapshot manquant")
    exige(bool(re.search(r"['\"]-drive['\"]\s*,\s*['\"]if=ide,index=1,media=disk,format=raw,file=\$LadybirdImage,snapshot=on['\"]", source)),
          "disque Ladybird IDE 1 en snapshot manquant")
    exige(paire("-netdev", "user,id=net0") and paire("-device", "e1000,netdev=net0"),
          "reseau e1000/slirp manquant")
    exige(bool(re.search(r"\[int\]\$RamMiB\s*=\s*12288\b", source)) and
          bool(re.search(r"['\"]-m['\"]\s*,\s*['\"]?\$RamMiB['\"]?", source)),
          "RAM par defaut 12288 MiB non transmise à QEMU")
    exige("Get-BouchaudInputArguments -InputMode $InputMode -Pointer $Pointer" in source,
          "les arguments USB/PS2 ne sont plus appliques")
    exige("Invoke-BouchaudQemu -QemuExe $QemuExe -Arguments $ArgsQemu" in source,
          "assemblage QEMU non transmis au lanceur")
    return erreurs

for erreur in verifier_contrat_qemu_ladybird(ladybird_run):
    req(False, "runner Ladybird incomplet: " + erreur)

print("BOUCHAUD_STAGE2_GUARD_FINAL_V2_OK")
