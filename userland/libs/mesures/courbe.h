/* La courbe d'un historique, partagee par le Moniteur et Energie. */
#ifndef BOUCHAUD_COURBE_H
#define BOUCHAUD_COURBE_H
#include "client_gui.h"
#include "mesures.h"

/* Courbe de l'historique, 1 point par seconde ; les trous (-1) restent des trous. */
static inline void courbe(int x, int y, int l, int h, const struct mes_histo *hi, uint32_t couleur)
{
    const struct at_toile *t = cg_toile();
    at_pave(t, x, y, l, h, 6, AT_VOILE, 14);
    for (int g = 1; g < 4; g++) at_pave(t, x, y + h * g / 4, l, 1, 0, AT_VOILE, 14);
    int avant = -1, x_avant = 0;
    for (unsigned i = 0; i < hi->n; i++) {
        int v = mes_histo_point(hi, i);
        if (v < 0) { avant = -1; continue; }
        int px = x + (int)((int64_t)i * (l - 1) / (MES_HISTO - 1)) + (int)((MES_HISTO - hi->n) * (int64_t)(l - 1) / (MES_HISTO - 1));
        int hauteur = (int)((int64_t)(h - 2) * (v > 1000 ? 1000 : v) / 1000);
        /* L'aire sous la courbe en transparence, puis son trait. */
        if (avant < 0) { avant = hauteur; x_avant = px; }
        for (int c = x_avant; c <= px; c++) {
            int k = px > x_avant ? avant + (hauteur - avant) * (c - x_avant) / (px - x_avant) : hauteur;
            if (c > x_avant || c == px) at_pave(t, c, y + h - 1 - k, 1, k + 1, 0, couleur, 46);
            at_pave(t, c, y + h - 2 - k, 1, 2, 0, couleur, 235);
        }
        avant = hauteur; x_avant = px;
    }
}

#endif
