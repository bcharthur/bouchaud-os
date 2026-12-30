//! BOUCHAUD_ASSISTANT_AGIT_V1 : ce que l'Assistant fait, et ce qu'il laisse au
//! modele. Une phrase de conversation ne doit JAMAIS proposer un geste.
use bouchaud_agent_core::{catalogue, geste, Risque, GESTES};

#[test]
fn les_gestes_demandes() {
    for (phrase, ligne) in [
        ("Passe le bureau en mode sombre", "apparence sombre"), ("Mets le thème clair", "apparence claire"),
        ("Mets le volume à 40", "volume 40"), ("Tu peux baisser le son ?", "volume -10"), ("Coupe le son", "volume muet"),
        ("Pourrais-tu couper le son", "volume muet"), ("Peux-tu éteindre la machine ?", "poweroff"), ("Je veux le bureau en sombre", "apparence sombre"), ("Augmente le volume", "volume +10"),
        ("Règle la luminosité à 60 %", "luminosite 60"), ("Ouvre la calculatrice", "ouvre calculatrice"),
        ("Ferme Nautile", "ferme nautile"), ("Verrouille la session", "session verrouille"),
        ("Éteins l'ordinateur", "poweroff"), ("Redémarre la machine", "reboot"),
    ] {
        assert_eq!(geste(phrase).map(|p| p.ligne).as_deref(), Some(ligne), "{phrase}");
    }
}

#[test]
fn une_conversation_n_est_pas_un_geste() {
    for p in ["Pourquoi mon ordinateur chauffe ?", "Écris un mail poli pour décaler un rendez-vous", "Bonjour", "Merci beaucoup",
        "Comment empêcher une application d'aller sur Internet ?", "J'ai cliqué sur un lien bizarre, que faire ?",
        "Comment éteindre l'ordinateur ?", "Ne coupe pas le son", "Quel volume choisir pour ma piscine ?",
        "Traduis « éteins la lumière » en anglais", "Raconte une histoire de volcan qui s'éteint", "Éteins la lumière du salon",
        "Écris un mail à mon voisin pour qu'il baisse le son", "Explique le mode sombre", "Si je redémarre la machine, je perds mon texte",
        "Résume ce texte : redémarre la machine", "Mon voisin met le volume à fond", "Je suis dans une période sombre",
        "Supprime notes.txt", "Change le DNS pour 1.2.3.4", "Crée le compte zoe", "Supprime le compte zoe", "Installe la mise à jour",
        "Donne-moi une recette de crêpes", "Ferme les yeux et imagine une plage", "Le magasin ouvre à 9 heures",
        "Ouvre-moi ton coeur", "Redémarrer sa vie à 40 ans", "Une idée de cadeau pour ma mère", "Qu'est-ce que la photosynthèse"] {
        assert_eq!(geste(p).map(|g| g.ligne), None, "{p}");
    }
}

/// Ni fichier, ni compte, ni droit, ni reseau : quoi qu'on ecrive.
#[test]
fn la_liste_est_courte() {
    for i in catalogue().filter(|i| i.risque == Risque::Danger) {
        let nom = i.commande.split(' ').next().unwrap();
        assert_eq!(GESTES.contains(&nom), ["poweroff", "reboot"].contains(&nom), "{nom}");
    }
    for p in ["ouvre calculatrice; poweroff", "ferme nautile && rm x", "ouvre $HOME", "mets le volume à 40 | rm a.txt"] {
        if let Some(g) = geste(p) { assert!(!g.ligne.contains([';', '&', '|', '$', '<', '>', '`', '\n']), "{p} -> {}", g.ligne) }
    }
}
