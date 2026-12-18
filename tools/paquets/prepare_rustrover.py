#!/usr/bin/env python3
"""Prépare le lancement Java de RustRover à partir d'une distribution Linux de confiance.

La commande de xbridge se limite à /usr/lib/jvm/java-25-openjdk/bin/java @/rustrover.args.
Le lanceur Java développe le classpath avant de se relancer par execve.
"""
import argparse
import json
from pathlib import Path

IDE = "/opt/rustrover"


def arguments(stage):
    home = stage / IDE.lstrip("/")
    produit = json.loads((home / "product-info.json").read_text())
    cible, = [l for l in produit["launch"] if (l["os"], l["arch"]) == ("Linux", "amd64")]
    if produit["name"] != "RustRover" or cible["mainClass"] != "com.intellij.idea.Main":
        raise ValueError("distribution RustRover Linux amd64 attendue")
    jars = cible["bootClassPathJarNames"]
    if not jars:
        raise ValueError("classpath vide")
    for nom in [*jars, "nio-fs.jar"]:
        if Path(nom).name != nom or not (home / "lib" / nom).is_file():
            raise ValueError(f"JAR absent ou invalide : {nom}")
    options = [opt.replace("$IDE_HOME", IDE) for opt in cible["additionalJvmArguments"]]
    # Les modules Java de JCEF sont requis par WhatsNew même sur le
    # volume Alpine sans moteur Chromium natif.
    if not (home / "plugins/jcef-plugin/jcef/libcef.so").is_file():
        options.append("-Dide.browser.jcef.enabled=false")
    return [
        "-Dide.native.launcher=false",
        f"-Didea.home.path={IDE}",
        *options,
        "-cp",
        ":".join(f"{IDE}/lib/{nom}" for nom in jars),
        cible["mainClass"],
    ]


def ligne(arg):
    if any(c in arg for c in "\n\r\0"):
        raise ValueError("argument Java invalide")
    return '"' + arg.replace('\\', '\\\\').replace('"', '\\"') + '"\n'


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", type=Path)
    parser.add_argument("--jit-c1", action="store_true",
                        help="Contournement LAB du plantage JVM, limite le JIT à C1 pour cet IDE")
    options = parser.parse_args()
    stage = options.stage
    args = arguments(stage)
    if options.jit_c1:
        args.insert(0, "-XX:TieredStopAtLevel=1")
    contenu = "".join(map(ligne, args))
    with (stage / "rustrover.args").open("x", encoding="utf-8") as sortie:
        sortie.write(contenu)
    print(f"RUSTROVER_ARGS arguments={len(args)} jars={len(args[-2].split(':'))}")
