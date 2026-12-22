"""BOUCHAUD_AB_DERNIERE_LECTURE_V1 : une VM qui ecrit sa derniere ligne puis
s'eteint juste apres une lecture du journal est jugee sur le journal COMPLET.

La boucle de jugement est extraite du banc et jouee telle quelle ; `sed`, par
lequel elle lit le journal, provoque la course a chaque fois.
"""
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

BANC = Path(__file__).resolve().parents[1] / "run_ab_rollback.sh"
DEBUT = "  while (( SECONDS < fin )); do\n"
FIN = "  # POWER CUT: SIGKILL, no shutdown path.\n"
VIE = 'vivante=1; kill -0 "$pid" 2>/dev/null || vivante=0'


def boucle() -> str:
    texte = BANC.read_text(encoding="utf-8")
    return texte[texte.index(DEBUT):texte.index(FIN)]


def joue(corps: str, dernieres: str, scenario: str = "ota-complet", i: int = 1) -> str:
    with tempfile.TemporaryDirectory() as d:
        script = f"""
set -euo pipefail
cd {d}; log=$PWD/journal; sock=x; verdict=""; fin=$((SECONDS + 20))
SCENARIO={scenario}; OTA_COMPLET=1; BOOT_INSTALLE=1; i={i}; lien=actif; t_coupe=0
echo "BOUCHAUD_AB_BOOT slot=A raison=actif" > "$log"
sleep 60 & pid=$!
sed() {{
  command sed "$@"
  if [ "${{@: -1}}" = "$log" ] && [ ! -e fait ]; then
    touch fait; printf '%s\\n' {dernieres} >> "$log"; kill -KILL $pid; command sleep 0.2
  fi
}}
{corps}
echo "VERDICT=${{verdict:-AUCUN}}"
"""
        r = subprocess.run(["bash", "-c", script], capture_output=True, text=True, timeout=40)
        trouve = re.search(r"VERDICT=(.*)", r.stdout)
        assert trouve, r.stdout + r.stderr
        return trouve.group(1)


REDEMARRE = "'BOUCHAUD_OTA_REDEMARRAGE consentement=configuration sequence=1001'"


class DerniereLecture(unittest.TestCase):
    def test_extinction_juste_apres_la_lecture(self):
        self.assertEqual(joue(boucle(), "'UPDATED_INSTALL_OK target=1' " + REDEMARRE), "A*")

    def test_un_redemarrage_sans_installation_reste_un_echec(self):
        self.assertEqual(joue(boucle(), REDEMARRE), "A!")

    def test_une_vm_morte_sans_rien_dire_n_a_pas_de_verdict(self):
        self.assertEqual(joue(boucle(), "'rien'"), "AUCUN")

    def test_negatif_l_ancien_ordre_perdait_la_ligne(self):
        corps = boucle()
        self.assertIn(VIE, corps)
        ancien = corps.replace(VIE, ":").replace(
            '[ "$vivante" = 1 ] || break', 'if ! kill -0 "$pid" 2>/dev/null; then break; fi')
        self.assertEqual(joue(ancien, "'UPDATED_INSTALL_OK target=1' " + REDEMARRE), "AUCUN")


if __name__ == "__main__":
    unittest.main()
