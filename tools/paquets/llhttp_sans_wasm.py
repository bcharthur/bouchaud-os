#!/usr/bin/env python3
"""BOUCHAUD_NODE_SANS_WASM_V1 : `fetch` de Node sous `--jitless`.

Bouchaud OS refuse a Node toute page inscriptible ET executable (W^X) ; V8
tourne donc en `--jitless`, qui supprime `WebAssembly`. Or `undici` (le `fetch`
de Node et celui que Claude Code embarque) analyse HTTP/1 avec llhttp compile
en WebAssembly. On traduit CES modules en JavaScript (`wasm2js`, Binaryen), et
un prechargement les fournit, reconnus par leur SHA-256. Tout autre module est
refuse comme avant.

  llhttp_sans_wasm.py NODE CLI_JS SORTIE.js   (NODE : commande executable ici)
"""
import base64
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ENTETE = """'use strict';
// Genere par tools/paquets/llhttp_sans_wasm.py. llhttp : licence MIT.
if (typeof WebAssembly === 'undefined') {
  const { createHash } = require('node:crypto');
  const modules = { __proto__: null };
"""
PIED = """
  class CompileError extends Error { name = 'CompileError'; }
  class Module {
    constructor(octets) {
      const vue = ArrayBuffer.isView(octets) ? new Uint8Array(octets.buffer, octets.byteOffset, octets.byteLength) : new Uint8Array(octets);
      this.fabrique = modules[createHash('sha256').update(vue).digest('hex')];
      if (!this.fabrique) throw new CompileError('WebAssembly indisponible sans JIT');
    }
  }
  class Instance {
    constructor(module, imports) { this.exports = module.fabrique(imports.env); }
  }
  Object.defineProperty(globalThis, 'WebAssembly', {
    configurable: true, writable: true, enumerable: false,
    value: {
      __proto__: null, Module, Instance, CompileError,
      compile: async (octets) => new Module(octets),
      instantiate: async (source, imports) => {
        if (source instanceof Module) return new Instance(source, imports);
        const module = new Module(source);
        return { module, instance: new Instance(module, imports) };
      },
    },
  });
}
"""


def modules(texte):
    for b64 in set(re.findall(r"[\"'`](AGFzbQ[A-Za-z0-9+/=]{20000,})[\"'`]", texte)):
        octets = base64.b64decode(b64)
        if b"llhttp_execute" in octets and b"wasm_on_headers_complete" in octets:
            yield octets


def traduit(octets):
    with tempfile.TemporaryDirectory() as d:
        (Path(d) / "m.wasm").write_bytes(octets)
        r = subprocess.run(["wasm2js", "m.wasm", "-O2", "-o", "m.js"], cwd=d, capture_output=True, text=True)
        if r.returncode:
            return None  # la variante SIMD : undici retombe sur l'autre
        js = (Path(d) / "m.js").read_text()
    js, n = re.subn(r"^import \* as env from 'env';\n", "", js)
    corps, sep, _ = js.partition("\nexport var ")
    if n != 1 or not sep or "retasmFunc = asmFunc(" not in corps or "import " in corps:
        raise SystemExit("forme de wasm2js inattendue")
    return corps + "\nreturn retasmFunc;"


def main():
    node, cli, sortie = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
    interne = subprocess.run(
        [node, "--expose-internals", "-e", "process.stdout.write(require('internal/test/binding')"
         ".internalBinding('builtins').natives['internal/deps/undici/undici'])"],
        check=True, capture_output=True, text=True).stdout
    js, total = ENTETE, 0
    for origine, texte in (("node", interne), ("claude-code", cli.read_text(encoding="utf-8"))):
        traduits = 0
        for octets in sorted(modules(texte)):
            empreinte = hashlib.sha256(octets).hexdigest()
            corps = traduit(octets)
            print(origine, empreinte[:12], len(octets), "traduit" if corps else "SIMD_ignore")
            if corps:
                traduits += 1
                js += f"  modules['{empreinte}'] ??= function (env) {{\n{corps}\n}};\n"
        if not traduits:
            raise SystemExit(f"aucun llhttp dans {origine}")
        total += traduits
    sortie.write_text(js + PIED)
    print("NODE_SANS_WASM modules", total, "octets", sortie.stat().st_size)


if __name__ == "__main__":
    main()
