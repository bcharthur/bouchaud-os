/* Lanceur de Claude Code sur Bouchaud OS.
 *
 * BOUCHAUD_JIT_NODE_V1 : le noyau accorde JIT_RWX a /usr/lib/node/bin/node
 * quand ce fichier et chacun de ses repertoires appartiennent a root et ne
 * sont inscriptibles ni par le groupe ni par les autres
 * (policy::lanceur_jit_de_confiance). Node tourne alors avec son JIT et
 * WebAssembly : nettement plus reactif. Sinon -- installation non conforme,
 * ou BO_NODE_JITLESS=1 -- repli sur --jitless : sans WebAssembly, le
 * prechargement rend llhttp, et donc fetch, en JavaScript
 * (tools/paquets/llhttp_sans_wasm.py). Sans ce repli, V8 mourrait au premier
 * mmap RWX refuse. Conserver le terminal et les arguments. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define NODE "/usr/lib/node/bin/node"

/* La meme regle que le noyau, relue ici pour choisir le mode : chaque
 * composant du chemin, depuis /, appartient a root et n'est pas inscriptible
 * par le groupe ni par les autres. Le noyau reste seul juge. */
static int jit_accorde(void)
{
    static const char *const chemins[] = {
        "/", "/usr", "/usr/lib", "/usr/lib/node", "/usr/lib/node/bin", NODE,
    };
    const char *force = getenv("BO_NODE_JITLESS");
    if (force && strcmp(force, "1") == 0) return 0;
    for (size_t i = 0; i < sizeof chemins / sizeof *chemins; ++i) {
        struct stat st;
        if (stat(chemins[i], &st) != 0) return 0;
        if (st.st_uid != 0 || (st.st_mode & 022)) return 0;
    }
    return 1;
}

int main(int argc, char **argv)
{
    char **args = calloc((size_t)argc + 5, sizeof *args);
    if (!args) return 1;
    int n = 0;
    args[n++] = NODE;
    if (!jit_accorde()) {
        args[n++] = "--jitless";
        args[n++] = "--require";
        args[n++] = "/usr/lib/node/sans-wasm.js";
    }
    args[n++] = "/usr/lib/claude-code/cli.js";
    for (int i = 1; i < argc; ++i) args[n++] = argv[i];
    /* Le rg embarque n'est pas fourni : celui du volume le remplace. */
    setenv("USE_BUILTIN_RIPGREP", "0", 0);
    setenv("DISABLE_AUTOUPDATER", "1", 0);
    /* Sans JIT, analyser cli.js (10 Mio) domine le lancement. Le cache de
     * compilation de Node le divise par 2,3 (0,43 s -> 0,18 s, mesure PC). */
    const char *home = getenv("HOME");
    if (home && !getenv("NODE_COMPILE_CACHE")) {
        char chemin[4096];
        snprintf(chemin, sizeof chemin, "%s/.claude/cache-compilation-node", home);
        setenv("NODE_COMPILE_CACHE", chemin, 0);
    }
    execv(args[0], args);
    perror("claude");
    return 1;
}
