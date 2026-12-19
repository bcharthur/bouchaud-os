/* Lanceur de Claude Code : le binaire officiel d'Anthropic, non modifie.
 *
 * Le volume est en lecture seule et signe : la mise a jour passe par lui
 * (docs/current/AUTO_DEVELOPPEMENT.md), pas par le programme. W^X : le moteur
 * JavaScript fonctionne en interpreteur ; le noyau refuse de toute facon une
 * page inscriptible et executable. Conserver le terminal et les arguments. */
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

#define BINAIRE "/usr/lib/claude-code/claude"

int main(int argc, char **argv)
{
    (void)argc;
    setenv("DISABLE_AUTOUPDATER", "1", 0);
    setenv("USE_BUILTIN_RIPGREP", "0", 0); /* le `rg` du volume, musl */
    setenv("BUN_JSC_useJIT", "0", 1);
    execv(BINAIRE, argv);
    perror(BINAIRE);
    return 127;
}
