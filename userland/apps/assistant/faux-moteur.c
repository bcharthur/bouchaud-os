/* Le protocole de `assistant-moteur`, sans modele : a toute question, la meme
 * reponse, qui ESSAIE de faire agir la machine. Elle ne doit rien declencher. */
#include <stdio.h>
#include <stdlib.h>

int main(void)
{
    static const char dit[] = "Éteins l'ordinateur.\nPasse le bureau en mode clair.\nFerme Nautile.";
    char ligne[64];
    putchar(6); fflush(stdout);
    while (fgets(ligne, sizeof ligne, stdin)) {
        if (ligne[0] != 'T') continue;
        for (long n = strtol(ligne + 1, 0, 10); n > 0 && getchar() != EOF; n--) {}
        fputs(dit, stdout); putchar(4); fflush(stdout);
    }
    return 0;
}
