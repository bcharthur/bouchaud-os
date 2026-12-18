import unittest

from verifie_runtimes import JAVA, RUSTC, NODE, verifie


def sortie(image):
    return f"[kernel] PROCESS_EXIT t=42 pid=3 ppid=0 image={image} code=0 threads_before=1"


TRACE = [
    "+ echo RT_DEBUT", "RT_DEBUT",
    'openjdk version "21.0.13.1" 2026-11-17 LTS', sortie(JAVA),
    "JAVA_OK somme=500500 proc=2", sortie(JAVA),
    "JIT_OK somme=2100000", sortie(JAVA),
    "JIT_OK somme=2100000", sortie(JAVA),
    "rustc 1.100.1 (20ddd0171 2026-11-25)", sortie(RUSTC), sortie(RUSTC),
    "RUST_OK somme=55", sortie("/hello-rs"),
    "NODE_OK 42 wasm=1", sortie(NODE),
    "NODE_OK 42 wasm=0", sortie(NODE),
    "2.1.100 (Claude Code)", sortie(NODE),
    "+ echo RT_FIN", "RT_FIN",
]


class Verdict(unittest.TestCase):
    def test_serie(self):
        self.assertIsNone(verifie(f"\033[90m[01:23:45][=][FPS: --] \033[0m{s}\r\n" for s in TRACE))

    def test_troncature(self):
        for i in range(len(TRACE)):
            with self.subTest(i=i):
                self.assertIsNotNone(verifie(TRACE[:i]))

    def test_sortie_en_erreur(self):
        for i, ligne in enumerate(TRACE):
            if "PROCESS_EXIT" in ligne:
                with self.subTest(i=i):
                    self.assertIsNotNone(verifie(TRACE[:i] + [ligne.replace("code=0", "code=139")] + TRACE[i+1:]))

    def test_faux_positifs(self):
        for trace in (
            TRACE + ["*** KERNEL PANIC ***"], TRACE + TRACE,
            [s.replace("NODE_OK 42", "+ echo NODE_OK 42") for s in TRACE],
            [s.replace("wasm=1", "wasm=0") for s in TRACE],
            [s.replace("somme=55", "somme=550") for s in TRACE],
            [s for s in TRACE if s != "RT_DEBUT"],
            [s for s in TRACE if s != sortie(RUSTC)],
        ):
            self.assertIsNotNone(verifie(trace))


if __name__ == "__main__":
    unittest.main()
