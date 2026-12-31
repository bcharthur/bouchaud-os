// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ce que `/bin/bureau` peut faire lancer au noyau.
//!
//! Le bureau est confine ; ce qu'il lance ne l'est pas toujours. Sans cette liste,
//! un bureau compromis ferait demarrer n'importe quel fichier, avec un
//! environnement de son choix (`LD_PRELOAD`), sous les droits de la session. Il
//! n'ouvre donc que ce que la personne peut ouvrir d'un clic, et ne dit a chaque
//! programme que ce que celui-ci attend.
//!
//! Module sans dependance noyau : teste sur l'hote (tools/securite/test_lancements.rs).

use alloc::string::String;

/// Le programme, et les variables qu'il recoit du bureau.
const PROGRAMMES: &[(&str, &[&str])] = &[
    ("/bin/assistant-gui", &[]),
    ("/bin/bibliotheque-gui", &[]),
    ("/bin/calculatrice-gui", &[]),
    ("/bin/commande-gui", &[]),
    ("/bin/connexions-gui", &[]),
    ("/bin/energie-gui", &[]),
    ("/bin/fichiers-gui", &["BO_DOSSIER_PERSONNEL", "BO_DOSSIER", "BO_RACINES_DURABLES", "BO_APPLICATIONS"]),
    ("/bin/fond-frame", &["BO_FOND_HAUTEUR", "BO_FOND_GRAINE"]),
    ("/bin/insights-gui", &[]),
    ("/bin/journal-gui", &[]),
    ("/bin/logiciels-gui", &["BO_LOGICIELS_OUVRE"]),
    ("/bin/moniteur-gui", &[]),
    ("/bin/notes-gui", &["BO_NOTES_FICHIER"]),
    ("/bin/osi-gui", &[]),
    ("/bin/permissions-gui", &[]),
    ("/bin/personnalisation-gui", &[]),
    ("/bin/smooth", &[]),
    ("/bin/stockage-gui", &[]),
    ("/bin/taches-gui", &[]),
    ("/bin/usb-gui", &[]),
    ("/bin/visuels-reglages", &["VISUELS_PAGE", "VISUELS_PANNEAU"]),
    ("/bin/visuels-widgets", &["VISUELS_SOMBRE"]),
    (PONT_X11, &["BO_XBRIDGE_CMD", "BO_XBRIDGE_NOM"]),
    ("/bo-navigateur", &["BOUCHAUD_M9_URL", "BO_CONNEXION", "BO_APPLICATION", "BOUCHAUD_LADYBIRD_EPHEMERAL",
        "BOUCHAUD_DISABLE_DISK_CACHE", "BOUCHAUD_DISABLE_SQL"]),
    ("/doom", &[]),
];
const PONT_X11: &str = "/bin/xbridge";
const VALEUR_MAX: usize = 8 << 10;

/// `ide` : l'environnement complet de l'environnement de developpement, tel que le
/// noyau le compose. `installee` : une application que la personne a installee, ou
/// que le systeme livre avec son manifeste.
pub fn permis(chemin: &str, env: &[String], ide: &[String], installee: impl Fn(&str) -> bool) -> Result<(), &'static str> {
    if chemin == PONT_X11 && !ide.is_empty() && env == ide { return Ok(()); }
    let Some((_, noms)) = PROGRAMMES.iter().find(|(p, _)| *p == chemin) else {
        return if !env.is_empty() || !installee(chemin) { Err("programme refusé au bureau") } else { Ok(()) };
    };
    for (i, variable) in env.iter().enumerate() {
        let Some((nom, valeur)) = variable.split_once('=') else { return Err("variable refusée au bureau") };
        let connue = noms.contains(&nom) && !env[..i].iter().any(|v| v.split_once('=').is_some_and(|(n, _)| n == nom));
        // Le pont lance cette commande telle quelle : un programme du systeme, sans argument.
        let commande = nom != "BO_XBRIDGE_CMD" || valeur.strip_prefix("/usr/bin/")
            .is_some_and(|p| !p.is_empty() && !p.starts_with('.') && p.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.+".contains(&c)));
        if !connue || !commande || valeur.len() > VALEUR_MAX || valeur.chars().any(char::is_control) {
            return Err("variable refusée au bureau");
        }
    }
    Ok(())
}
