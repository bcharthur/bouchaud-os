#!/usr/bin/env bash
# Les chaines de developpement tournent-elles SUR Bouchaud OS ?
#
# Boot QEMU, disque de donnees avec le STAGE (tools/paquets/prepare_tout.sh),
# puis dans l'OS : java -version ; un source Java compile ET execute par la JVM ;
# rustc --version ; un programme Rust compile par le rustc de l'OS (ld GNU PIE,
# aucun gcc) puis execute ; node ; Claude Code (--version).
#
#   tools/ci/run_runtimes.sh BOOTIMAGE STAGE [SORTIE]
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?BOOTIMAGE} STAGE=${2:?STAGE}
SORTIE=${3:-target/runtimes}
rm -rf "$SORTIE"; mkdir -p "$SORTIE/scen"; SORTIE=$(cd "$SORTIE" && pwd); S="$SORTIE/scen"
cp -a "$STAGE"/. "$S/"
cat > "$S/Hello.java" <<'JAVA'
public class Hello {
    public static void main(String[] a) {
        long s = 0; for (int i = 1; i <= 1000; i++) s += i;
        System.out.println("JAVA_OK somme=" + s + " proc=" + Runtime.getRuntime().availableProcessors());
    }
}
JAVA
printf 'console.log("NODE_OK " + (6 * 7));\n' > "$S/node-ok.js"
cat > "$S/hello.rs" <<'RUST'
fn main() { let v: Vec<u64> = (1..=10).collect(); println!("RUST_OK somme={}", v.iter().sum::<u64>()); }
RUST
GC="-Xshare:off -XX:+UseSerialGC"
{
  echo 'echo RT_DEBUT'
  echo "/usr/lib/jvm/java21/bin/java $GC -version"
  echo "/usr/lib/jvm/java21/bin/java $GC /Hello.java"
  echo '/usr/lib/rust/bin/rustc --version'
  echo '/usr/lib/rust/bin/rustc /hello.rs -o /hello-rs -C linker-flavor=ld -C linker=/usr/bin/ld -C link-self-contained=yes'
  echo '/hello-rs'
  echo '/usr/lib/node/bin/node --jitless /node-ok.js'
  echo '/usr/lib/node/bin/node --jitless /usr/lib/claude-code/cli.js --version'
  echo 'echo RT_FIN'
} > "$S/autorun"
(cd tools/userland && IMAGE="$SORTIE/disque.img" ./mkdisk.sh "$S" >/dev/null)
LOG="$SORTIE/serie.log"; : > "$LOG"
qemu-system-x86_64 -drive format=raw,file="$BOOT" -drive format=raw,file="$SORTIE/disque.img" \
  -m ${BO_RT_MEM:-3072} -smp ${BO_RT_SMP:-2} -display none -no-reboot -serial file:"$LOG" &
QEMU=$!
LIMITE=$((SECONDS + ${BO_RT_S:-1500}))
while kill -0 "$QEMU" 2>/dev/null; do
  grep -aq 'RT_FIN\|KERNEL PANIC' "$LOG" && { sleep 1; break; }
  (( SECONDS >= LIMITE )) && break
  sleep 3
done
kill "$QEMU" 2>/dev/null || true; wait "$QEMU" 2>/dev/null || true
P="$SORTIE/serie.propre"; sed 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' > "$P"
grep -aE 'RT_|openjdk version|JAVA_OK|^.*rustc [0-9]|RUST_OK|NODE_OK|Claude Code|error|KERNEL PANIC' "$P" | grep -av 'PERF-RIP\|SMP-TASK' | sed 's/^\[[^]]*\]\[[^]]*\]\[[^]]*\] //' | awk 'NR<=30' || true
echecs=()
grep -aq 'KERNEL PANIC' "$P" && echecs+=(panique)
grep -aq 'openjdk version' "$P" || echecs+=(java_version)
grep -aq 'JAVA_OK somme=500500' "$P" || echecs+=(java_programme)
grep -aqE 'rustc 1\.[0-9]+' "$P" || echecs+=(rustc_version)
grep -aq 'RUST_OK somme=55' "$P" || echecs+=(rust_programme)
grep -aq 'NODE_OK 42' "$P" || echecs+=(node)
grep -aqE '[0-9]+\.[0-9]+\.[0-9]+ \(Claude Code\)' "$P" || echecs+=(claude_version)
if [ ${#echecs[@]} -ne 0 ]; then echo "RUNTIMES_ECHEC ${echecs[*]}"; exit 1; fi
echo RUNTIMES_OK
