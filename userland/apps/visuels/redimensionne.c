/* Prepare une icone de BouchaudVisuels pour le dock : rogne la marge transparente et
 * centre dans un carre (comme leur ui.cpp), puis reduit par moyenne de blocs.
 * usage : redimensionne entree.png sortie.png cote */
#include <stdio.h>
#include <stdlib.h>
#include "plutovg.h"

int main(int argc, char** argv)
{
    if (argc != 4) return 2;
    plutovg_surface_t* s = plutovg_surface_load_from_image_file(argv[1]);
    int cote = atoi(argv[3]);
    if (!s || cote < 1) { fprintf(stderr, "illisible : %s\n", argv[1]); return 1; }
    int l = plutovg_surface_get_width(s), h = plutovg_surface_get_height(s), pas = plutovg_surface_get_stride(s);
    const unsigned char* d = plutovg_surface_get_data(s);
    int x0 = l, y0 = h, x1 = 0, y1 = 0;
    for (int y = 0; y < h; y++)
        for (int x = 0; x < l; x++)
            if (d[y * pas + x * 4 + 3] > 8) {
                if (x < x0) x0 = x;
                if (x >= x1) x1 = x + 1;
                if (y < y0) y0 = y;
                if (y >= y1) y1 = y + 1;
            }
    if (x1 <= x0 || y1 <= y0) return 1;
    int c = x1 - x0 > y1 - y0 ? x1 - x0 : y1 - y0;
    int ox = (x0 + x1 - c) / 2, oy = (y0 + y1 - c) / 2;
    plutovg_surface_t* r = plutovg_surface_create(cote, cote);
    unsigned char* e = plutovg_surface_get_data(r);
    for (int y = 0; y < cote; y++)
        for (int x = 0; x < cote; x++) {
            int ax = ox + x * c / cote, bx = ox + (x + 1) * c / cote, ay = oy + y * c / cote, by = oy + (y + 1) * c / cote;
            if (bx <= ax) bx = ax + 1;
            if (by <= ay) by = ay + 1;
            unsigned long somme[4] = { 0 }, n = 0;
            for (int v = ay; v < by; v++)
                for (int u = ax; u < bx; u++, n++)
                    if (u >= 0 && u < l && v >= 0 && v < h)
                        for (int k = 0; k < 4; k++) somme[k] += d[v * pas + u * 4 + k];
            for (int k = 0; k < 4; k++) e[y * plutovg_surface_get_stride(r) + x * 4 + k] = (unsigned char)((somme[k] + n / 2) / n);
        }
    return plutovg_surface_write_to_png(r, argv[2]) ? 0 : 1;
}
