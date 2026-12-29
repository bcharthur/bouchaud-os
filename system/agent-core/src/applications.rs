//! Les noms courants des applications du bureau : « ouvre le navigateur ».
use crate::arguments::sans_accent;

/// (mot dit, nom exact dans le lanceur). Le premier mot de chaque application
/// est celui que porte la commande `ouvre`.
const NOMS: &[(&str, &str)] = &[
    ("nautile", "Nautile"), ("navigateur", "Nautile"), ("web", "Nautile"), ("browser", "Nautile"),
    ("fichiers", "Fichiers"), ("explorateur", "Fichiers"), ("documents", "Fichiers"),
    ("terminal", "Bouchaud Commande"), ("commande", "Bouchaud Commande"),
    ("moniteur", "Moniteur"), ("taches", "Tâches"), ("gestionnaire", "Tâches"),
    ("reglages", "Réglages"), ("parametres", "Réglages"), ("settings", "Réglages"), ("reglage", "Réglages"),
    ("calculatrice", "Calculatrice"), ("calculette", "Calculatrice"), ("calculator", "Calculatrice"),
    ("rustpad", "Rustpad"), ("journal", "Journal"), ("notes", "Notes"), ("bloc-notes", "Notes"),
    ("insights", "Insights"), ("logiciels", "Logiciels"), ("magasin", "Logiciels"),
    ("osi", "Tableau OSI"), ("usb", "Périphériques USB"), ("peripheriques", "Périphériques USB"),
    ("fonds", "Fonds d'écran"), ("fond", "Fonds d'écran"), ("wallpaper", "Fonds d'écran"),
    ("permissions", "Permissions"), ("permission", "Permissions"), ("autorisations", "Permissions"),
    ("personnalisation", "Personnalisation"), ("personnaliser", "Personnalisation"), ("theme", "Personnalisation"),
    ("assistant", "Assistant"), ("doom", "DOOM"),
];

/// (mot de la commande, nom du lanceur) pour un mot dit.
pub fn application(mot: &str) -> Option<(&'static str, &'static str)> {
    let m = sans_accent(mot);
    let nom = NOMS.iter().find(|(dit, nom)| *dit == m || sans_accent(nom) == m)?.1;
    NOMS.iter().find(|(_, n)| *n == nom).copied()
}

/// Le mot de commande de chaque application, une fois.
pub fn toutes() -> impl Iterator<Item = &'static str> {
    NOMS.iter().enumerate().filter(|(i, (_, n))| !NOMS[..*i].iter().any(|(_, a)| a == n)).map(|(_, (m, _))| *m)
}
