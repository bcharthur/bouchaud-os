#!/usr/bin/env bash
# Ajoute le banc aux seuls fichiers de développement du volume LAB.
set -euo pipefail
s=${1:?stage du volume}
sha=${2:?commit attendu de la branche par défaut}
[[ "$sha" =~ ^[0-9a-f]{40}$ ]]
rr=/opt/rustrover
d=/usr/share/bouchaud/pty
cp=$rr/plugins/pty4j-plugin/lib/modules/intellij.libraries.pty4j.jar:$rr/plugins/jna-plugin/lib/modules/intellij.libraries.jna.jar
mkdir -p "$s/usr/share/bouchaud"
mkdir "$s$d"
"${JAVAC:-javac}" -cp "$s${cp//:/:$s}" -d "$s$d" "$(dirname "$0")/PtyRR.java"
cat >"$s$d/test.sh" <<FIN
#!/bin/sh
set -eu
exec /usr/lib/jvm/java-25-openjdk/bin/java -Xshare:off -Xmx1g \
 -Djna.boot.library.path=$rr/plugins/jna-plugin/lib/jna/amd64 -Djna.nosys=true -Djna.noclasspath=true \
 -Dpty4j.preferred.native.folder=$rr/plugins/pty4j-plugin/lib/pty4j --enable-native-access=ALL-UNNAMED \
 -cp $d:$cp:$rr/lib/util-8.jar:$rr/lib/util.jar:$rr/lib/intellij.libraries.jetbrains.annotations.jar PtyRR $sha
FIN
