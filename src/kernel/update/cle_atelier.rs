// BOUCHAUD_CANAL_ATELIER_V1 -- la moitie PUBLIQUE de la cle du canal atelier.
//
// GitHub Actions (.github/workflows/trigkey-atelier.yml, environnement protege
// `trigkey-testing`) signe avec sa moitie privee les mises a jour du systeme de
// DEVELOPPEMENT du Trigkey (`lab-nvme`). Ce n'est ni la cle de production
// (cles_production.rs), ni la cle du PC de labo : une image de production ne la
// reconnait jamais, et une release de production ne peut pas etre signee avec.
//
// `None` : le canal est ferme, et le workflow refuse de construire.
// Ouvrir ou tourner la cle : docs/current/AUTO_DEVELOPPEMENT.md, « OTA sans le PC ».
pub const CLE_ATELIER: Option<&str> = None;
