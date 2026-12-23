#!/usr/bin/env python3
"""Compare le bloc graphique (GFX 9.3, Ryzen 7 5800H) sous Linux et sous Bouchaud OS.

  liste     EN_TETE.h                 ecrit la table commune (registres_gfx.txt et le Rust)
  recoit    DOSSIER                   sur le PC : attend le releve de la cle Linux (TCP 8765)
  compare   RELEVE JOURNAL            valeurs finales qui different
  suite     RELEVE JOURNAL EN_TETE.h  ce que Linux ECRIT, dans l'ordre, et que nous n'ecrivons pas

RELEVE est le dossier recu de l'image `linux_releve/` : `registres.txt` (trois
lectures de chaque registre) et `trace.txt` (chaque acces du pilote amdgpu
depuis sa naissance). JOURNAL est le journal serie de `gpu gfx etape=13`.
EN_TETE.h est `gc_9_1_offset.h` de Linux.
"""
import base64
import binascii
from collections import OrderedDict
from http.server import BaseHTTPRequestHandler, HTTPServer
import hashlib
import io
from pathlib import Path
import re
import sys
import tarfile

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


MAX_OCTETS = 256 << 20


def range_archive(corps: bytes, dossier: Path) -> list[str]:
    """Fichiers ordinaires de `releve/`, sous leur seul nom : rien ne sort du dossier."""
    ecrits, total = [], 0
    with tarfile.open(fileobj=io.BytesIO(corps), mode="r:gz") as archive:
        for m in archive:
            nom = m.name.rsplit("/", 1)[-1]
            total += m.size
            if not m.isfile() or not re.fullmatch(r"[\w.]+", nom) or nom.startswith("."):
                continue
            if total > 4 * MAX_OCTETS:
                raise ValueError("releve trop gros")
            (dossier / nom).write_bytes(archive.extractfile(m).read())
            ecrits.append(nom)
    return ecrits


def recoit(dossier: str, port: int = 8765) -> int:
    d = Path(dossier)
    d.mkdir(parents=True)
    fini = []

    class Reception(BaseHTTPRequestHandler):
        def do_POST(self):
            n = int(self.headers.get("Content-Length") or 0)
            if self.path != "/releve-linux" or not 0 < n <= MAX_OCTETS:
                return self.send_error(400)
            try:
                corps = base64.b64decode(self.rfile.read(n))
            except binascii.Error:
                return self.send_error(400)
            somme = hashlib.sha256(corps).hexdigest()
            if somme != self.headers.get("X-Sha256"):
                return self.send_error(422)
            print("RECU", n, "octets :", " ".join(range_archive(corps, d)), flush=True)
            fini.append(somme)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(f"RECU {somme}\n".encode())

    with HTTPServer(("0.0.0.0", port), Reception) as serveur:
        print(f"ATTENTE port={port}", flush=True)
        while not fini:
            serveur.handle_request()
    return 0


def lit_linux(dossier: str) -> list[dict[int, int]]:
    tours: dict[int, dict[int, int]] = {}
    for l in (Path(dossier) / "registres.txt").read_text().splitlines():
        tour, r, v = l.split()
        tours.setdefault(int(tour), {})[int(r, 16)] = int(v, 16)
    if len(tours) != 3:
        raise SystemExit("releve Linux incomplet")
    return list(tours.values())


def lit_bouchaud(journal: str) -> dict[int, int]:
    """Dernier releve du journal : `BOUCHAUD_AMD_RELEVE r=2000 v=[..]`."""
    vu: dict[int, int] = {}
    for depart, mots in re.findall(r"BOUCHAUD_AMD_RELEVE r=([0-9a-f]+) v=\[([0-9a-f, ]+)\]", Path(journal).read_text(errors="replace")):
        for i, mot in enumerate(mots.split(",")):
            vu[int(depart, 16) + i] = int(mot, 16)
    return vu


def compare(dossier: str, journal: str) -> int:
    lin = lit_linux(dossier)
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


def graphique(r: int) -> bool:
    """GC_BASE, segments 0 et 1 (renoir_ip_offset.h)."""
    return 0x2000 <= r < 0x4000 or 0xA000 <= r < 0x10000


def ecritures(texte: str, motif: str) -> list[tuple[int, int]]:
    return [(int(r, 16), int(v, 16)) for r, v in re.findall(motif, texte) if graphique(int(r, 16))]


def suite(dossier: str, journal: str, en_tete: str) -> int:
    source = Path(en_tete).read_text()
    segment = dict(re.findall(r"#define mm(\w+)_BASE_IDX\s+(\d)", source))
    nom = {BASES[int(segment[n])] + int(v, 16): n for n, v in re.findall(r"#define mm(\w+)\s+0x([0-9a-f]+)", source)
           if int(segment.get(n, 9)) < 2}
    lin = ecritures((Path(dossier) / "trace.txt").read_text(errors="replace"),
                    r"amdgpu_device_wreg: 0x[0-9a-f]+, 0x([0-9a-f]+), 0x([0-9a-f]+)")
    bou = ecritures(Path(journal).read_text(errors="replace"), r"BOUCHAUD_AMD_ECRIT r=([0-9a-f]+) v=([0-9a-f]+)")
    if not lin or not bou:
        raise SystemExit(f"suite vide : linux={len(lin)} bouchaud={len(bou)}")
    nous: dict[int, list[int]] = {}
    for r, v in bou:
        nous.setdefault(r, []).append(v)
    vus: OrderedDict[int, list[tuple[int, int]]] = OrderedDict()
    for rang, (r, v) in enumerate(lin):
        vus.setdefault(r, []).append((rang, v))
    absents = autres = 0
    for r, l in vus.items():
        valeurs = " ".join(f"{v:08x}" for _, v in l[:4]) + (f" (+{len(l) - 4})" if len(l) > 4 else "")
        if r not in nous:
            absents += 1
            print(f"JAMAIS_ECRIT rang={l[0][0]:6} {r:05x} {nom.get(r, '?'):40} linux={valeurs}")
        elif l[-1][1] != nous[r][-1]:
            autres += 1
            print(f"AUTRE_VALEUR rang={l[-1][0]:6} {r:05x} {nom.get(r, '?'):40} linux={l[-1][1]:08x} bouchaud={nous[r][-1]:08x}")
    for r in sorted(set(nous) - set(vus)):
        print(f"NOUS_SEULS               {r:05x} {nom.get(r, '?'):40} bouchaud={nous[r][-1]:08x}")
    print(f"SUITE linux={len(lin)} bouchaud={len(bou)} jamais_ecrits={absents} autres_valeurs={autres}")
    return 0


if __name__ == "__main__":
    ordres = {"liste": (liste, 1), "recoit": (recoit, 1), "compare": (compare, 2), "suite": (suite, 3)}
    f, n = ordres.get(sys.argv[1] if len(sys.argv) > 1 else "", (None, 0))
    if f is None or len(sys.argv) != 2 + n:
        raise SystemExit(__doc__)
    sys.exit(f(*sys.argv[2:]))
