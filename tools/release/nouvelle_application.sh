#!/usr/bin/env bash
# BOUCHAUD_API_NATIVE_V1 -- commence une application native.
#
#   nouvelle_application.sh NOM DOSSIER      (ex. « Mes courses » ~/courses)
#
# Le resultat s'ouvre deja : une fenetre, un bouton, une donnee gardee dans le
# dossier prive, un test. Guide : docs/current/ECRIRE_UNE_APPLICATION.md
set -euo pipefail
NOM=${1:?usage: nouvelle_application.sh NOM DOSSIER}
DOSSIER=${2:?usage: nouvelle_application.sh NOM DOSSIER}
RACINE=$(cd "$(dirname "$0")/../.." && pwd)
refuse() { echo "APPLICATION_REFUS $1" >&2; exit 1; }
# Le nom entre dans du code et devient un nom de fichier.
[[ $NOM != *[\"\\/\{\}[:cntrl:]]* && $NOM != .* && ${#NOM} -le 40 ]] || refuse "nom « $NOM » : ni guillemet, ni barre, ni accolade, 40 lettres au plus"
[[ ! -e $DOSSIER || -z $(ls -A "$DOSSIER") ]] || refuse "$DOSSIER n'est pas vide"
ID=$(printf %s "$NOM" | iconv -t ASCII//TRANSLIT | tr '[:upper:]' '[:lower:]' | tr -cs 'a-z0-9' - | sed 's/^[-0-9]*//; s/-*$//')
[[ -n $ID ]] || refuse "nom « $NOM » : il faut au moins une lettre"
mkdir -p "$DOSSIER/src"

cat > "$DOSSIER/Cargo.toml" <<FIN
[package]
name = "$ID"
version = "1.0.0"
edition = "2021"
publish = false

[dependencies]
bo = { path = "$RACINE/userland/libs/bo" }

[profile.release]
panic = "abort"
opt-level = 2
strip = true
codegen-units = 1
lto = true
FIN
sed "s/name = \"carnet\"/name = \"$ID\"/" "$RACINE/userland/apps/carnet/Cargo.lock" > "$DOSSIER/Cargo.lock"

cat > "$DOSSIER/src/main.rs" <<'FIN'
//! @NOM@, une application native de Bouchaud OS.
use bo::{Boite, Corps, Event, Folder, Toile, Window};

// Ce que l'application pourra demander. Rien d'autre ne lui sera accorde :
//   documents: oui, reseau: ["exemple.org:443"], icone: "../icone.rgba"
bo::application! { nom: "@NOM@", version: "1.0" }

const BOUTON: Boite = Boite::neuve(24, 72, 160, 40);

/// Ce que le fichier contenait ; 0 la premiere fois, ou s'il est abime.
fn lit(contenu: &[u8]) -> u32 { std::str::from_utf8(contenu).ok().and_then(|t| t.parse().ok()).unwrap_or(0) }

fn dessine(t: &mut Toile, compte: u32, message: &str) {
    let p = t.palette;
    t.bande(Boite::neuve(0, 0, t.l, t.h), p.contenu);
    t.texte(24, 28, &format!("Compte : {compte}"), p.encre, Corps::C16, true);
    t.pave(BOUTON, 12, p.accent, 0xff);
    t.texte_centre(BOUTON.x, BOUTON.w, BOUTON.y + 12, "Ajouter un", p.sur_accent, Corps::C13, true);
    t.texte(24, 132, message, p.encre_douce, Corps::C13, false);
}

fn main() -> std::io::Result<()> {
    let mut fenetre = Window::open("@NOM@")?;
    // Son dossier a elle : aucune autre application ne le voit.
    let prive = Folder::prive().ok();
    let mut compte = prive.as_ref().and_then(|d| d.lis("compte").ok()).map_or(0, |o| lit(&o));
    let mut message = String::new();
    loop {
        fenetre.presente(|t| dessine(t, compte, &message))?;
        match fenetre.attend(&[], None) {
            Event::Fermeture => return Ok(()),
            Event::Appui { x, y } if BOUTON.contient(x, y) => {
                compte += 1;
                // Sur le disque au retour, entier ou pas du tout.
                message = match prive.as_ref().map(|d| d.remplace("compte", compte.to_string().as_bytes())) {
                    Some(Ok(())) => "Enregistré.".into(),
                    Some(Err(e)) => format!("Non enregistré : {e}."),
                    None => "Placez-la dans Applications pour qu'elle garde le compte.".into(),
                };
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn un_compte_abime_repart_de_zero() {
        assert_eq!((super::lit(b"12"), super::lit(b""), super::lit(b"\xff")), (12, 0, 0));
    }
}
FIN
NOM_SED=$(printf %s "$NOM" | sed 's/[&|]/\\&/g')
sed -i "s|@NOM@|$NOM_SED|g" "$DOSSIER/src/main.rs"
echo "APPLICATION_CREEE id=$ID dossier=$DOSSIER"
echo "Construire : $RACINE/tools/release/build_application.sh \"$DOSSIER\" \"$NOM.bo\""
