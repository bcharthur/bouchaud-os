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

    # Un test peut demander le mode du noyau : `// rustc: OPTIONS`.
    # shellcheck disable=SC2046
    if ! rustc --edition 2021 --test $(sed -n 's,^// rustc: ,,p' "$source") -o "$SORTIE/$nom" "$source" \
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

    # Une suite qui compare a Skia le dit dans son en-tete. Sans Skia
    # (BOUCHAUD_SKIA_CFLAGS et BOUCHAUD_SKIA_LIBS), elle n'est pas jouee, et
    # cela s'affiche : NOT_RUN n'est pas PASS.
    options=() liens=() compilateur=$COMPILATEUR
    if grep -q '^// EXIGE: skia$' "$source"; then
        if [ -z "${BOUCHAUD_SKIA_LIBS:-}" ]; then
            echo "NOT_RUN (Skia absent)"
            continue
        fi
        # Leur page est tiree au sort dans des arguments de fonction, dont l'ordre
        # d'evaluation depend du compilateur : prendre celui de Ladybird, Clang.
        # Avec GCC, une autre page sort et le critere relatif de
        # test_dessin_parallele est rouge (1438 pixels visibles contre 1069).
        if ! command -v clang++ >/dev/null 2>&1; then
            echo "NOT_RUN (clang++ absent)"
            continue
        fi
        compilateur=clang++
        read -ra options <<<"${BOUCHAUD_SKIA_CFLAGS:-}"
        read -ra liens <<<"$BOUCHAUD_SKIA_LIBS"
        if [ "$nom" = test_dessin_parallele ]; then
            options+=(-fno-rtti tools/ladybird/chrome/InspectionDessin.cpp)
        fi
    fi

    if ! "$compilateur" -std=c++20 -Wall -Wextra -Werror \
            "${options[@]}" -o "$SORTIE/$nom" "$source" "${liens[@]}" >"$SORTIE/$nom.compile" 2>&1; then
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

# BOUCHAUD_WIFI_BT_V1 : couches Wi-Fi (WPA2, balises) et Bluetooth (HCI) pures,
# contre les vecteurs de la norme et un controleur simule.
echo
echo "Wi-Fi / Bluetooth (hote) :"
for banc in tools/wifi/test_wifi.rs tools/bt/test_hci.rs tools/bt/test_sbc.rs tools/bt/test_enceinte.rs tools/iwx/test_iwx.rs; do
    printf '%-30s ' "$banc"
    if resultat=$(rustc --edition 2021 --test -o "$SORTIE/$(basename "$banc" .rs)" "$banc" 2>&1 \
            && "$SORTIE/$(basename "$banc" .rs)" 2>&1); then
        echo "$resultat" | sed -n 's/^test result: ok\. \([0-9]*\) passed.*/ok (\1 tests)/p'
    else
        echo ECHEC; echo "$resultat" | tail -8; echecs=$((echecs + 1))
    fi
done

# CCMP / AES-KW du Wi-Fi : paquet cargo lance HORS du depot (sa configuration
# cible le noyau), comme les paquets vibe-fs ci-dessus.
printf '%-30s ' "tools/wifi/hote"
if resultat=$(cd "$SORTIE" && CARGO_TARGET_DIR="$SORTIE/cargo-wifi" \
        cargo "+$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$OLDPWD/rust-toolchain.toml")" test --manifest-path "$OLDPWD/tools/wifi/hote/Cargo.toml" 2>&1); then
    echo "$resultat" | sed -n 's/^test result: ok\. \([1-9][0-9]*\) passed.*/ok (\1 tests)/p'
else
    echo ECHEC; echo "$resultat" | tail -8; echecs=$((echecs + 1))
fi

# BOUCHAUD_WIFID_V1 : le vrai programme, devant une fausse carte et un point d'acces.
printf '%-30s ' "tools/wifi/banc_wifid.py"
if resultat=$( (cd "$SORTIE" && cargo "+$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$OLDPWD/rust-toolchain.toml")" build --release --locked \
        --target-dir "$SORTIE/cargo-wifi" --manifest-path "$OLDPWD/userland/services/wifid/Cargo.toml") 2>&1 \
        && python3 tools/wifi/banc_wifid.py "$SORTIE/cargo-wifi/release/wifid" 2>&1); then
    echo "$resultat" | sed -n 's/^BILAN \(.*\)/ok (\1)/p'
else
    echo ECHEC; echo "$resultat" | tail -8; echecs=$((echecs + 1))
fi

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

printf '%-38s ' "blocage YouTube"
if ! python3 tools/ladybird/blocage/test_youtube.py; then
    echecs=$((echecs + 1))
fi

[ "$echecs" -eq 0 ] || exit 1
