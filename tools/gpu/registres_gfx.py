#!/usr/bin/env python3
"""Compare le bloc graphique (GFX 9.3, Ryzen 7 5800H) sous Linux et sous Bouchaud OS.

  liste     EN_TETE.h          ecrit la table commune (registres_gfx.txt et le Rust)
  linux     SORTIE.json        sous un Linux demarre par cle USB, en root : releve
  compare   SORTIE.json JOURNAL   ce qui differe du releve de Bouchaud OS

Le releve Linux ne fait que LIRE : `amdgpu_regs` est ouvert en lecture seule et
aucun disque n'est touche. Seule action sur le pilote : suspendre la mise en
sommeil du bloc (`amdgpu_gfxoff`) pendant la lecture, comme l'outil `umr` d'AMD ;
endormi, il rend des valeurs fausses. Elle est retablie a la fin.

`amdgpu_regs` attend un decalage en OCTETS dans la BAR (Linux v6.12,
`amdgpu_debugfs_process_reg_op`).
"""
import json
from pathlib import Path
import re
import struct
import sys

ICI = Path(__file__).resolve().parent
TABLE = ICI / "registres_gfx.txt"
RUST = ICI.parents[1] / "src/drivers/gpu/amd/releve.rs"
BASES = (0x2000, 0xA000)  # renoir_ip_offset.h, GC_BASE ; les deux dans la BAR
BLOCS = r"(GRBM|CP|CPG|CPF|CPC|RLC|SH_MEM|SPI|GB|PA_SC|VGT|IA|WD|CGTT|VM|MC_VM|GCEA|TA_CNTL|SQ_CONFIG|DB_DEBUG)"
# Lire ces registres avance un pointeur, prend un verrou ou vide une file.
EFFETS = r"DATA|HEADER_DUMP|SEMAPHORE|FIFO|UCODE|_RAM_|STREAM|SAFE_MODE|GPU_CLOCK|INVALIDATE|_SEM|_ACK|_REQ|PERFCOUNTER|SPM|DEBUG_INDEX|SRM_ARAM|SCRATCH"


def liste(en_tete: str) -> None:
    texte = Path(en_tete).read_text()
    segment = dict(re.findall(r"#define mm(\w+)_BASE_IDX\s+(\d)", texte))
    table = []
    for nom, valeur in re.findall(r"#define mm(\w+)\s+0x([0-9a-f]+)", texte):
        s = int(segment.get(nom, 9))
        if s < 2 and re.match(BLOCS + "_", nom + "_") and not re.search(EFFETS, nom):
            table.append((BASES[s] + int(valeur, 16), nom))
    table = sorted(dict(table).items())
    TABLE.write_text("".join(f"{r:05x} {nom}\n" for r, nom in table))
    # Suites de registres voisins : (premier, combien).
    suites = []
    for r, _ in table:
        if suites and r == sum(suites[-1]) and suites[-1][1] < 255:
            suites[-1][1] += 1
        else:
            suites.append([r, 1])
    corps = "".join("    " + " ".join(f"({a:#x}, {n})," for a, n in suites[i:i + 8]) + "\n" for i in range(0, len(suites), 8))
    RUST.write_text(f"""// Ecrit par tools/gpu/registres_gfx.py : registres lus sans effet, les memes
// que sous Linux.
use super::acces::Gpu;

/// Le bloc doit etre eveille : endormi, il rend des valeurs fausses.
pub(super) fn annonce(g: Gpu) {{
    for (premier, combien) in SUITES {{
        for debut in (0..combien as usize).step_by(16) {{
            let r = premier as usize + debut;
            let n = (combien as usize - debut).min(16);
            let v: [u32; 16] = core::array::from_fn(|i| if i < n {{ g.lit(r + i) }} else {{ 0 }});
            crate::serial_println!("BOUCHAUD_AMD_RELEVE r={{:x}} v={{:x?}}", r, &v[..n]);
        }}
    }}
}}

/// (premier registre, combien de voisins).
const SUITES: [(u16, u8); {len(suites)}] = [
{corps}];
""")
    print(f"registres={len(table)} suites={len(suites)}")


def noms() -> dict[int, str]:
    return {int(r, 16): nom for r, nom in (l.split() for l in TABLE.read_text().splitlines())}


def carte() -> Path:
    try:
        cartes = sorted(Path("/sys/kernel/debug/dri").iterdir())
    except OSError:
        cartes = []
    for d in cartes:
        try:
            if (d / "amdgpu_regs").exists() and "0000:" in (d / "name").read_text():
                return d
        except OSError:
            continue
    raise SystemExit("amdgpu_regs absent : lancer en root, sans Secure Boot, avec le pilote amdgpu charge")


def linux(sortie: str) -> None:
    d = carte()
    pci = Path("/sys/bus/pci/devices") / re.search(r"[0-9a-f]{4}:[0-9a-f:.]+", (d / "name").read_text())[0]
    puce = [(pci / n).read_text().strip() for n in ("vendor", "device")]
    if puce != ["0x1002", "0x1638"]:
        raise SystemExit(f"autre puce : {puce}")
    def lit_texte(nom):
        try:
            return (d / nom).read_text(errors="replace")
        except OSError as e:
            return f"illisible : {e}"
    releves = []
    sommeil = d / "amdgpu_gfxoff"
    endormi = sommeil.exists()
    if endormi:
        with sommeil.open("wb", buffering=0) as f:
            f.write(struct.pack("<I", 0))
    try:
        with (d / "amdgpu_regs").open("rb", buffering=0) as f:
            for _ in range(3):  # ce qui bouge de lui-meme n'est pas un reglage
                releve = {}
                for r in noms():
                    f.seek(r * 4)
                    releve[r] = struct.unpack("<I", f.read(4))[0]
                releves.append(releve)
    finally:
        if endormi:
            with sommeil.open("wb", buffering=0) as f:
                f.write(struct.pack("<I", 1))
    Path(sortie).write_text(json.dumps({
        "noyau": Path("/proc/version").read_text().strip(), "ligne": Path("/proc/cmdline").read_text().strip(),
        "microcodes": lit_texte("amdgpu_firmware_info"), "bornes": lit_texte("amdgpu_fence_info"),
        "releves": [{f"{r:05x}": v for r, v in x.items()} for x in releves]}, indent=1))
    print(f"RELEVE_LINUX_OK registres={len(releves[0])} fichier={sortie}")


def lit_bouchaud(journal: str) -> dict[int, int]:
    """Dernier releve du journal : `BOUCHAUD_AMD_RELEVE r=2000 v=[..]`."""
    vu: dict[int, int] = {}
    for depart, mots in re.findall(r"BOUCHAUD_AMD_RELEVE r=([0-9a-f]+) v=\[([0-9a-f, ]+)\]", Path(journal).read_text(errors="replace")):
        for i, mot in enumerate(mots.split(",")):
            vu[int(depart, 16) + i] = int(mot, 16)
    return vu


def compare(sortie: str, journal: str) -> int:
    lin = [{int(r, 16): v for r, v in x.items()} for x in json.loads(Path(sortie).read_text())["releves"]]
    bou, nom = lit_bouchaud(journal), noms()
    if not bou:
        raise SystemExit("aucun BOUCHAUD_AMD_RELEVE dans ce journal")
    ecarts = 0
    for r in sorted(nom):
        if r not in bou:
            print(f"{r:05x} {nom[r]} : absent du journal")
            continue
        valeurs = {x[r] for x in lin}
        if bou[r] not in valeurs:
            ecarts += 1
            print(f"{r:05x} {nom[r]:40} linux={'/'.join(f'{v:08x}' for v in sorted(valeurs))} bouchaud={bou[r]:08x}"
                  + (" (mobile sous Linux)" if len(valeurs) > 1 else ""))
    print(f"ECARTS {ecarts} sur {len(nom)}")
    return 0


if __name__ == "__main__":
    ordres = {"liste": (liste, 1), "linux": (linux, 1), "compare": (compare, 2)}
    f, n = ordres.get(sys.argv[1] if len(sys.argv) > 1 else "", (None, 0))
    if f is None or len(sys.argv) != 2 + n:
        raise SystemExit(__doc__)
    sys.exit(f(*sys.argv[2:]))
