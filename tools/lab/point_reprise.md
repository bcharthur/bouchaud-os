# Reprendre après une coupure

Le collecteur de développement fonctionne sur l'hôte avec Python 3.11 ou plus récent et Git. Aucune composante n'entre dans l'image native. Le minuteur local peut fonctionner toutes les dix minutes pendant les périodes de développement. Il n'effectue ni restauration, ni publication, ni déploiement.

Créer un répertoire privé hors des worktrees et y déposer un plan JSON. Les répertoires de travail sont les racines des dépôts. Les artefacts sont des fichiers terminés dont il faut suivre l'empreinte.

```json
{
  "worktrees": ["~/place", "~/usbd"],
  "campagnes": [],
  "artefacts": [],
  "resultats": [],
  "prochaine_action": "Vérifier le dernier bilan avant de lancer une campagne"
}
```

```sh
python3 tools/lab/point_reprise.py "$HOME/bouchaud-points" "$HOME/bouchaud-points/plan.json"
python3 tools/lab/test_point_reprise.py
```

À chaque jalon, mettre à jour le plan avec les campagnes, leurs dossiers et leurs verdicts. Conserver les erreurs. Lancer le collecteur, vérifier le manifeste, committer les changements cohérents puis publier les branches autorisées. Les informations de campagne viennent du plan. Elles ne prouvent pas qu'un processus est toujours vivant.

La sauvegarde enregistre séparément les changements indexés, les autres changements suivis et les fichiers non suivis non ignorés. Les objets privés sont nommés par leur SHA-256. Un verrou exclut deux rédacteurs. Le dernier manifeste n'est remplacé qu'après synchronisation des objets et du manifeste. L'index et le HEAD ne sont pas modifiés. Une capture concurrente à une écriture peut échouer. Lire le journal du service puis reprendre après stabilisation. Les conflits non résolus et dépôts imbriqués nécessitent une sauvegarde séparée. Les fichiers ignorés, métadonnées Git, commits et contenus des artefacts référencés ne sont pas sauvegardés par cet outil. Garder également les bundles Git et les preuves expérimentales sur un support indépendant. Les fichiers non suivis peuvent contenir des secrets. Ne jamais publier le répertoire du collecteur.

## Restauration contrôlée

1. Vérifier les bundles, puis la disponibilité de chaque SHA avec git cat-file. Comparer les journaux et la file de déploiement avant de relancer des services. Conserver les points anciens.
2. Lire dernier.json ou un manifeste daté. Contrôler chaque objet référencé avec sha256sum. En cas de divergence, interrompre la restauration et préserver les deux versions.
3. Partir d'une copie isolée du SHA exact. Appliquer le patch index avec git apply --index, puis le patch travail avec git apply. Inventorier l'archive non_suivis et extraire dans un espace séparé en refusant les chemins absolus, traversées, liens sortants et collisions. Vérifier les octets avant tout rapprochement avec le worktree original.
4. Comparer les états Git, contrôler l'identité des binaires et reprendre seulement les campagnes manquantes. La répétition du collecteur sans changement conserve le même manifeste.

## Minuteur de l'hôte

Les exemples de fichiers systemd dans ce dossier utilisent le worktree persistant de reprise. Adapter le chemin ExecStart à une copie de confiance. Installer sous ~/.config/systemd/user puis exécuter systemctl --user daemon-reload et systemctl --user enable --now bouchaud-point.timer. Vérifier le résultat du service et la date du manifeste. Le minuteur ne fonctionne que lorsque le gestionnaire utilisateur WSL est démarré. Une coupure peut perdre les changements postérieurs au dernier point. Surveiller la capacité et archiver les points sans nettoyage automatique.
