#!/usr/bin/env bash
# Les chaines de developpement tournent-elles SUR Bouchaud OS ?
#
# Boot QEMU, disque de donnees avec le STAGE (tools/paquets/prepare_tout.sh),
# puis dans l'OS : java -version ; un source Java compile ET execute par la JVM ;
# rustc --version ; un programme Rust compile par le rustc de l'OS (ld GNU PIE,
# aucun gcc) puis execute ; node ; Claude Code (--version).
#
#   tools/ci/run_runtimes.sh BOOTIMAGE STAGE [SORTIE]
# BO_QEMU_KVM=1 pour KVM, sinon TCG. SORTIE doit etre vide.
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?BOOTIMAGE} STAGE=${2:?STAGE}
SORTIE=${3:-target/runtimes}
[[ -f "$BOOT" && -d "$STAGE" ]] || { echo "BOOTIMAGE ou STAGE absent" >&2; exit 2; }
[[ ${BO_RT_S:-1500} =~ ^[1-9][0-9]*$ ]] || { echo "BO_RT_S invalide" >&2; exit 2; }
ACCEL=(-accel tcg)
if [[ ${BO_QEMU_KVM:-0} == 1 ]]; then ACCEL=(-accel kvm -cpu host); fi
mkdir -p "$SORTIE"
SORTIE=$(cd "$SORTIE" && pwd -P)
if [[ -n $(ls -A "$SORTIE") || "$SORTIE/" == "$(cd "$STAGE" && pwd -P)/"* ]]; then
  echo "SORTIE doit etre vide et hors du stage : $SORTIE" >&2
  exit 2
fi
S="$SORTIE/scen"
mkdir "$S"
cp -a "$STAGE"/. "$S/"
cat > "$S/Hello.java" <<'JAVA'
public class Hello {
    public static void main(String[] a) {
        long s = 0; for (int i = 1; i <= 1000; i++) s += i;
        System.out.println("JAVA_OK somme=" + s + " proc=" + Runtime.getRuntime().availableProcessors());
    }
}
JAVA
# BOUCHAUD_JIT_NODE_V1 : WebAssembly n'existe qu'avec le JIT de V8 ; le
# module vide (8 octets) prouve le mode, `--jitless` doit rendre wasm=0.
printf 'process.title="claude"; if(process.title!=="claude") throw Error("process.title"); const w = typeof WebAssembly === "object" && WebAssembly.validate(new Uint8Array([0,97,115,109,1,0,0,0])); console.log("NODE_OK " + (6 * 7) + " wasm=" + (w ? 1 : 0));\n' > "$S/node-ok.js"
cat > "$S/hello.rs" <<'RUST'
fn main() { let v: Vec<u64> = (1..=10).collect(); println!("RUST_OK somme={}", v.iter().sum::<u64>()); }
RUST
# Les accès manquants de la table déclenchent des contrôles de nullité
# implicites. Rejouer le cas C1 niveau 2, puis le même code sans réglage JVM.
cp tools/ci/Jit.java "$S/"
{
  echo 'echo RT_DEBUT'
  echo '/usr/lib/jvm/java21/bin/java -version'
  echo '/usr/lib/jvm/java21/bin/java /Hello.java'
  echo '/usr/lib/jvm/java21/bin/java -XX:TieredStopAtLevel=2 /Jit.java'
  echo '/usr/lib/jvm/java21/bin/java /Jit.java'
  echo '/usr/lib/rust/bin/rustc --version'
  echo '/usr/lib/rust/bin/rustc /hello.rs -o /hello-rs -C linker-flavor=ld -C linker=/usr/bin/ld -C link-self-contained=yes'
  echo '/hello-rs'
  echo '/usr/lib/node/bin/node /node-ok.js'
  echo '/usr/lib/node/bin/node --jitless /node-ok.js'
  echo '/usr/lib/node/bin/node /usr/lib/claude-code/cli.js --version'
  echo 'echo RT_FIN'
} > "$S/autorun"
# L'assemblage du disque peut exceder le tmpfs de l'hote.
(cd tools/userland && TMPDIR="$SORTIE" IMAGE="$SORTIE/disque.img" ./mkdisk.sh "$S" >/dev/null)
LOG="$SORTIE/serie.log"; : > "$LOG"
echo "RUNTIMES accel=${ACCEL[1]} boot=$(sha256sum "$BOOT" | cut -d' ' -f1) sortie=$SORTIE"
qemu-system-x86_64 "${ACCEL[@]}" -drive format=raw,snapshot=on,file="$BOOT" -drive format=raw,file="$SORTIE/disque.img" \
  -m "${BO_RT_MEM:-3072}" -smp "${BO_RT_SMP:-2}" -display none -no-reboot -serial file:"$LOG" &
QEMU=$!
arrete_qemu() {
  kill "$QEMU" 2>/dev/null || true
  wait "$QEMU" 2>/dev/null || true
}
trap arrete_qemu EXIT
LIMITE=$((SECONDS + ${BO_RT_S:-1500}))
while kill -0 "$QEMU" 2>/dev/null; do
  grep -aEq $'(^|] )(\033\\[[0-9;]*m)*RT_FIN\r?$|KERNEL PANIC' "$LOG" && { sleep 1; break; }
  (( SECONDS >= LIMITE )) && break
  sleep 3
done
arrete_qemu
trap - EXIT
P="$SORTIE/serie.propre"; sed 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' > "$P"
grep -aE 'RT_DEBUT|RT_FIN|JIT_OK|openjdk version|JAVA_OK|^.*rustc [0-9]|RUST_OK|NODE_OK|Claude Code|error|KERNEL PANIC' "$P" | grep -av 'PERF-RIP\|SMP-TASK' | sed 's/^\[[^]]*\]\[[^]]*\]\[[^]]*\] //' | awk 'NR<=30' || true
python3 tools/ci/verifie_runtimes.py "$LOG"
