# BOUCHAUD_QUALIFICATION_PHYSIQUE_V1 -- UNE passe pour toutes les fonctions du candidat.
# A lancer dans le Terminal d'Atelier :   source /etc/bouchaud/qualification-physique.sh
# Rien ne reecrit un disque, rien ne redemarre. Les lignes QUAL_* sont lues par
# tools/lab/lit_qualification.py (copie du texte de l'ecran, ou journal de telemetrie).
echo QUAL_DEBUT
echo QUAL_SYSTEME
free
nice
echo QUAL_WIFI
wifi etat
wifi firmware
wifi demarre
wifi scan
# Connexion (a saisir a la main, avec le mot de passe) :  wifi connecte MonReseau MotDePasse  puis  netetat
echo QUAL_BLUETOOTH
bluetooth etat
bluetooth demarre
bluetooth scan
echo QUAL_CPU_PARTAGE
/bin/cpu-partage
echo QUAL_FIN
