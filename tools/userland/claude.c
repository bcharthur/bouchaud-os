/* W^X : Node tourne sans JIT, donc sans WebAssembly. Le prechargement rend
 * llhttp, et donc fetch, en JavaScript (tools/paquets/llhttp_sans_wasm.py).
 * Conserver le terminal et les arguments. */
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
int main(int argc, char **argv)
{
    char **args = calloc((size_t)argc + 5, sizeof *args);
    if (!args) return 1;
    args[0] = "/usr/lib/node/bin/node";
    args[1] = "--jitless";
    args[2] = "--require";
    args[3] = "/usr/lib/node/sans-wasm.js";
    args[4] = "/usr/lib/claude-code/cli.js";
    for (int i = 1; i < argc; ++i) args[i + 4] = argv[i];
    /* Le rg embarque n'est pas fourni : celui du volume le remplace. */
    setenv("USE_BUILTIN_RIPGREP", "0", 0);
    setenv("DISABLE_AUTOUPDATER", "1", 0);
    execv(args[0], args);
    perror("claude");
    return 1;
}
