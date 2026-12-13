/* Le runtime Node du banc utilise --jitless. Conserver le terminal et les arguments. */
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
int main(int argc, char **argv)
{
    char **args = calloc((size_t)argc + 3, sizeof *args);
    if (!args) return 1;
    args[0] = "/usr/lib/node/bin/node";
    args[1] = "--jitless";
    args[2] = "/usr/lib/claude-code/cli.js";
    for (int i = 1; i < argc; ++i) args[i + 2] = argv[i];
    execv(args[0], args);
    perror("claude");
    return 1;
}
