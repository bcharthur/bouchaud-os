#!/usr/bin/env bash
#
# Toutes les suites de tests hote, DECOUVERTES et non enumerees.
#
# Le noyau est bare-metal : les tests Rust hote sont compiles individuellement
# avec `rustc --test`. Les outils de fiabilite Python ont leur propre decouverte
# unittest. Ajouter une suite dans l'un ou l'autre arbre suffit pour qu'elle
# devienne bloquante dans CI Fast.
set -uo pipefail
cd "$(dirname "$0")/../.."

SORTIE="${TMPDIR:-/tmp}/bouchaud-host-tests.$$"
mkdir -p "$SORTIE"
trap 'rm -rf "$SORTIE"' EXIT

if python3 tools/exec/fabrique-hello-exe.py "$SORTIE/bo-hello.exe" >/dev/null 2>&1; then
    export BO_HELLO_EXE="$SORTIE/bo-hello.exe"
fi

# Une table GPT ecrite par un outil qui ne partage AUCUNE ligne avec le noyau.
# Un aller-retour ecriture/lecture dans le meme code reproduit ses propres
# fautes de format des deux cotes et passe ; seule une table produite par
# quelqu'un d'autre attrape l'ordre mixte d'un GUID ou une somme calculee sur
# un champ qu'on a oublie de mettre a zero.
if python3 tools/ci/fabrique-disque-gpt.py "$SORTIE/disque-gpt.img" --mio 64 >/dev/null 2>&1; then
    export BO_DISQUE_GPT="$SORTIE/disque-gpt.img"
fi

echecs=0
total=0
for source in $(find tools -name 'test_*.rs' | sort); do
    nom=$(basename "$source" .rs)
    total=$((total + 1))
    printf '%-38s ' "$nom"

    if ! rustc --edition 2021 --test -o "$SORTIE/$nom" "$source" \
            >"$SORTIE/$nom.compile" 2>&1; then
        echo "COMPILATION"
        sed 's/^/    /' "$SORTIE/$nom.compile" | awk 'NR<=12'
        echecs=$((echecs + 1))
        continue
    fi

    if resultat=$("$SORTIE/$nom" --test-threads=1 2>&1); then
        echo "$(echo "$resultat" | grep -m1 'test result' || echo ok)"
    else
        echo "ECHEC"
        echo "$resultat" | grep -A8 '^failures:' | awk 'NR<=24' | sed 's/^/    /'
        echecs=$((echecs + 1))
    fi
done

echo
echo "suites Rust hote : $((total - echecs))/$total"

echo
echo "suites C++ hote :"

# Certaines pieces du portage Ladybird sont de l'arithmetique pure : quels
# pixels une capture doit reecrire, quel rectangle annoncer. Elles ne dependent
# ni d'AK, ni de LibGfx, ni d'une surface projetee -- et elles ne s'executent
# pourtant que dans QEMU, apres vingt minutes de construction, dans un scenario
# ou une erreur d'un pixel laisse une trainee sans faire echouer quoi que ce
# soit. Les sortir dans un en-tete sans dependance permet de les exercer ici.
COMPILATEUR=""
for candidat in g++ c++ clang++; do
    if command -v "$candidat" >/dev/null 2>&1; then
        COMPILATEUR="$candidat"
        break
    fi
done

cpp_total=0
for source in $(find tools -name 'test_*.cpp' | sort); do
    nom=$(basename "$source" .cpp)
    cpp_total=$((cpp_total + 1))
    printf '%-38s ' "$nom"

    if [ -z "$COMPILATEUR" ]; then
        echo "PAS DE COMPILATEUR C++"
        echecs=$((echecs + 1))
        continue
    fi

    if ! "$COMPILATEUR" -std=c++20 -Wall -Wextra -Werror \
            -o "$SORTIE/$nom" "$source" >"$SORTIE/$nom.compile" 2>&1; then
        echo "COMPILATION"
        sed 's/^/    /' "$SORTIE/$nom.compile" | awk 'NR<=12'
        echecs=$((echecs + 1))
        continue
    fi

    if resultat=$("$SORTIE/$nom" 2>&1); then
        echo "$(echo "$resultat" | tail -1)"
    else
        echo "ECHEC"
        echo "$resultat" | grep -A2 'ECHEC' | awk 'NR<=24' | sed 's/^/    /'
        echecs=$((echecs + 1))
    fi
done

if [ "$cpp_total" -eq 0 ]; then
    echo "aucune suite C++ decouverte"
fi

echo
echo "suites Python fiabilite :"
if ! PYTHONPATH=tools/ci/reliability \
     python3 -m unittest discover -s tools/ci/reliability -p 'test_*.py' -v; then
    echecs=$((echecs + 1))
fi

# LE CLIENT DISTANT SE CONTREDIT SANS QEMU ET SANS RESEAU EXTERIEUR.
#
# Il parle a un faux serveur BRDP en boucle locale, qui sait faire ce que le
# vrai ne sait pas : fragmenter une annonce octet par octet, fermer au milieu
# d'une reponse, renvoyer du JSON invalide. Ce sont precisement les cas qu'un
# banc AVEC pile reseau reproduit le plus mal -- on ne choisit pas comment le
# noyau distant segmente.
#
# La decouverte porte sur le REPERTOIRE, comme pour `tools/ci/reliability` :
# une epreuve deposee dans `tools/remote` est bloquante le jour meme.
echo
echo "suites Python client distant :"
# PAS DE TUBE ICI. `producteur | consommateur` sous `pipefail` a deja coute un
# faux rouge a ce depot : voir l'en-tete de `run_dhcp_recuperation.sh`. Une
# variable ne peut pas prendre de SIGPIPE.
if sortie_remote=$(python3 -m unittest discover -s tools/remote -p 'test_*.py' -v 2>&1); then
    echo "$sortie_remote" | grep -E '^(Ran |OK)' || echo ok
else
    echo "$sortie_remote"
    echecs=$((echecs + 1))
fi

# BOUCHAUD_VIBEFS_V1 : vibe-fs (third_party/vibeos/fs) -- ses suites AMONT
# (fonctionnelles, corruption, coupure de courant avec ecritures perdues,
# reordonnees ou dechirees, modele aleatoire, absence d'allocation) -- et le
# banc de l'adaptation Bouchaud (tools/fs/vibefs-hote : volume borne a la
# partition, refus du montage en ecriture sans vidange reelle).
#
# Des paquets cargo : lances HORS du depot, dont la configuration cargo vise
# la cible du noyau (build-std sans std). La chaine reste celle qu'epingle
# rust-toolchain.toml.
echo
echo "vibe-fs (cargo test) :"
RACINE_DEPOT=$(pwd)
CHAINE=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)
python3 tools/ci/fabrique-disque-gpt.py "$SORTIE/disque-vibefs.img" --mio 16 \
    --type vibefs >/dev/null 2>&1 && export BO_DISQUE_VIBEFS="$SORTIE/disque-vibefs.img"
for paquet in third_party/vibeos/fs tools/fs/vibefs-hote; do
    printf '%-38s ' "$paquet"
    if resultat=$(cd "$SORTIE" && CARGO_TARGET_DIR="$SORTIE/cargo-vibefs" \
            cargo "+$CHAINE" test --release --manifest-path "$RACINE_DEPOT/$paquet/Cargo.toml" 2>&1); then
        reussis=$(echo "$resultat" | sed -n 's/^test result: ok\. \([0-9]*\) passed.*/\1/p' \
            | awk '{s += $1} END {print s + 0}')
        echo "ok ($reussis tests)"
    else
        echo "ECHEC"
        echo "$resultat" | grep -E '^(test .*FAILED|error|failures:|---- )' | awk 'NR<=24' | sed 's/^/    /'
        echecs=$((echecs + 1))
    fi
done

# BOUCHAUD_LAB_PHYSIQUE_V1 : les jugements de l'hote du laboratoire physique.
echo
echo "laboratoire physique :"
if sortie_labo=$(python3 -m unittest discover -s tools/lab -p 'test_*.py' -v 2>&1); then
    echo "$sortie_labo" | grep -E '^(Ran |OK)' || echo ok
else
    echo "$sortie_labo"
    echecs=$((echecs + 1))
fi

# LE BANC D'IMAGES DOIT ETRE JUSTE AVANT DE SERVIR A ACCUSER LE PORT.
#
# Il annonce, pour chaque image, les pixels qu'elle contient. Si cette annonce
# est fausse, le banc rapporte un echec de decodage la ou le defaut est dans
# ce depot -- et l'on cherche des heures dans Ladybird. Ce controle redecode
# les images GENEREES avec un decodeur independant de l'encodeur.
echo
echo "banc d'images :"
if ! python3 tools/health/test_images_fixtures.py; then
    echecs=$((echecs + 1))
fi

[ "$echecs" -eq 0 ] || exit 1
