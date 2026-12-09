"""Contrat du scénario négatif. Le scénario nominal possède son propre verdict."""
import re
import sys
from pathlib import Path

serie = Path(sys.argv[1]).read_text(errors="replace")
nbd = Path(sys.argv[2]).read_text()
for marque in ("NVME_NBD_RETIENT", "NVME_NBD_LIBERE"):
    if nbd.splitlines().count(marque) != 1:
        sys.exit("injection NBD absente ou répétée: " + marque)
delais = re.findall(r"NVME_IO_DELAI cid=(\d+) limite_ms=2000 quarantaine=1 csts_fatal=0", serie)
rendus = re.findall(r"NVME_IO_TARDIF cid=(\d+) emplacement=[0-3] consequence=emplacement-rendu", serie)
if len(delais) != 1 or delais != rendus or serie.count("NVME_IO_DELAI cid=") != 1 or serie.count("NVME_IO_TARDIF cid=") != 1:
    sys.exit("échéance et restitution tardive du même identifiant attendues")
passages = re.findall(r"NVME_PARALLELE lecteurs=8 fini=1 reussies=(\d+) echecs=(\d+) emplacements=4 libres=(\d+) profondeur_max=(\d+) attentes=0", serie)
if (len(passages) != 3 or [p[:2] for p in passages] != [("1023", "1"), ("1024", "0"), ("1024", "0")]
        or passages[-1][2] != "4" or max(int(p[3]) for p in passages) < 2):
    sys.exit("lectures, intégrité ou restitution incorrectes: " + repr(passages))
if (serie.count("NVME_PARALLELE_OK") != 2 or serie.count("NVME_PARALLELE_ECHEC") != 1
        or "NVME_PARALLELE_ECHEC raison=lecture-refusee" not in serie
        or "BOUCHAUD_NVME_HORS_SERVICE" in serie or "NVME_PAR_FIN" not in serie):
    sys.exit("le contrôleur n'a pas repris le service attendu")
print("NVME_QUARANTAINE_SCENARIO_OK cid=" + delais[0] + " lectures_intactes=3071 echeances=1 restitutions=1")
