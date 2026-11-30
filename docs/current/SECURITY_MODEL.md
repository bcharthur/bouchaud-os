# Sécurité

Rôles principaux : UI/Broker, Renderer/Content, Worker, Network, ImageDecoder,
Compositor et Media selon le chemin.

`no_new_privs`, profils et tests négatifs empêchent les escalades implicites par
exec.

La sécurité inclut le recovery : une panne doit rester confinée, classée et
bornée.

## Frontières et limites

Le noyau, les pilotes, le bureau et la pile réseau ne constituent pas des compartiments ring 3 indépendants. Les processus Ladybird et services natifs utilisent des espaces d’adressage séparés ; la seule présence d’un processus ne démontre pas son confinement complet. Les droits des handles natifs et les transferts atténués sont décrits dans [NATIVE_ABI.md](NATIVE_ABI.md). Les refus de copie utilisateur, la gestion des références, W^X et les tests négatifs font partie du contrat à vérifier sur le SHA exact.

La PR #341 propose une exception JIT_RWX bornée pour HotSpot ; elle n’est pas intégrée par cette documentation. Ne pas généraliser cette exception à tous les processus. La signature Ed25519 du mécanisme A/B et la relecture disque ont des preuves historiques HOST/TCG ; elles ne constituent pas un Secure Boot de production. Clé de production et anti-rollback restent des limites documentées dans [UPDATE_RECOVERY.md](UPDATE_RECOVERY.md). Aucun changement de politique ou de protection ici.
