/* lit_registres REGS GFXOFF TABLE : trois lectures de chaque registre.
 * `amdgpu_regs` est ouvert en lecture seule ; le decalage y est en octets. */
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>

static void sommeil(const char *f, uint32_t permis)
{
    int s = open(f, O_WRONLY);
    if (s < 0) return;
    if (write(s, &permis, 4) != 4) perror("gfxoff");
    close(s);
}

int main(int n, char **v)
{
    if (n != 4) return 2;
    int r = open(v[1], O_RDONLY);
    if (r < 0) { perror(v[1]); return 1; }
    sommeil(v[2], 0);
    for (int tour = 0; tour < 3; tour++) {
        FILE *t = fopen(v[3], "r");
        unsigned a; char nom[96];
        while (t && fscanf(t, "%x %95s", &a, nom) == 2) {
            uint32_t x;
            if (pread(r, &x, 4, (off_t)a * 4) == 4) printf("%d %05x %08x\n", tour, a, x);
            else fprintf(stderr, "%05x %s illisible\n", a, nom);
        }
        if (t) fclose(t);
    }
    sommeil(v[2], 1);
    return 0;
}
