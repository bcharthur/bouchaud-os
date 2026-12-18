/* Transmettre uniquement le lien à l'atelier graphique, sans shell ni journal. */
#define _GNU_SOURCE
#include <stdio.h>
#include <string.h>
#include <unistd.h>
int main(int argc, char **argv)
{
    if (argc != 2) return 2;
    if (syscall(0x424f01, argv[1], strlen(argv[1])) != 0) {
        perror("xdg-open");
        return 1;
    }
    return 0;
}
