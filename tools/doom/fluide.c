/*
 * Smooth motion for DOOM on Bouchaud OS (BOUCHAUD_DOOM_FLUIDE_V1).
 * Copyright (c) 2026 — GPL-2.0-or-later, compatible with Doomgeneric.
 *
 * The game computes 35 tics a second and drew one image per tic: on a 100 Hz
 * screen each image stayed for two or three refreshes, which is what juddered.
 * The rules, the demos and the saves keep their 35 tics. Only the drawing
 * changes: one image per refresh, at a position taken between the last two
 * tics. The engine is not patched: the linker routes four of its functions
 * through this file (--wrap, see build-linux.sh).
 */
#define _GNU_SOURCE
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "doomdef.h"
#include "doomstat.h"
#include "d_loop.h"
#include "i_timer.h"
#include "net_client.h"
#include "p_local.h"
#include "r_state.h"

uint32_t DG_GetTicksMs(void);
uint32_t bo_frequence_mhz(void);

void __real_TryRunTics(void);
void __real_G_Ticker(void);
void __real_P_SetupLevel(int episode, int map, int playermask, skill_t skill);
void __real_R_RenderPlayerView(player_t *player);

/* Farther than this in one tic is a teleport, not a motion. */
#define SAUT (64 * FRACUNIT)
#define CASES 16384u /* power of two */

typedef struct { mobj_t *mo; mobjtype_t type; fixed_t x, y, z; } chose_t;
typedef struct { fixed_t sol, plafond; } secteur_t;

static chose_t avant[CASES];
static secteur_t *secteurs;
static int nb_secteurs;
static struct { mobj_t *mo; angle_t angle; fixed_t viewz; fixed_t sx[NUMPSPRITES], sy[NUMPSPRITES]; } joueur[MAXPLAYERS];
static int valide;          /* a snapshot of THIS level exists */
static int tic_vu = -1;
static fixed_t fraction = FRACUNIT;

static int64_t maintenant_ns(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

/* Sleeps until the next refresh of the grid and returns its date. */
static int64_t prochaine_image(void)
{
    uint32_t mhz = bo_frequence_mhz();
    int64_t periode = 1000000000000LL / (mhz >= 24000 && mhz <= 500000 ? mhz : 60000);
    int64_t date = (maintenant_ns() / periode + 1) * periode;
    struct timespec t = { date / 1000000000, date % 1000000000 };
    while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &t, NULL) != 0) {}
    return date;
}

static int est_mobj(thinker_t *t)
{
    return t->function.acp1 == (actionf_p1)P_MobjThinker;
}

static chose_t *case_de(mobj_t *mo)
{
    uint32_t i = (uint32_t)(((uintptr_t)mo >> 4) * 2654435761u) & (CASES - 1);
    uint32_t essais;
    for (essais = 0; essais < CASES; essais++, i = (i + 1) & (CASES - 1))
        if (!avant[i].mo || avant[i].mo == mo) return &avant[i];
    return NULL;
}

static void photographie(void)
{
    thinker_t *t;
    int i, k, n = 0;

    valide = 0;
    if (gamestate != GS_LEVEL || !thinkercap.next) return;
    memset(avant, 0, sizeof(avant));
    for (t = thinkercap.next; t != &thinkercap; t = t->next) {
        mobj_t *mo = (mobj_t *)t;
        chose_t *c;
        if (!est_mobj(t)) continue;
        if (++n > (int)CASES / 2 || !(c = case_de(mo))) return;
        c->mo = mo; c->type = mo->type;
        c->x = mo->x; c->y = mo->y; c->z = mo->z;
    }
    if (nb_secteurs != numsectors) {
        secteur_t *s = realloc(secteurs, (size_t)numsectors * sizeof(*s));
        if (!s) return;
        secteurs = s;
        nb_secteurs = numsectors;
    }
    for (i = 0; i < numsectors; i++) {
        secteurs[i].sol = sectors[i].floorheight;
        secteurs[i].plafond = sectors[i].ceilingheight;
    }
    for (i = 0; i < MAXPLAYERS; i++) {
        joueur[i].mo = playeringame[i] ? players[i].mo : NULL;
        if (!joueur[i].mo) continue;
        joueur[i].angle = joueur[i].mo->angle;
        joueur[i].viewz = players[i].viewz;
        for (k = 0; k < NUMPSPRITES; k++) {
            joueur[i].sx[k] = players[i].psprites[k].sx;
            joueur[i].sy[k] = players[i].psprites[k].sy;
        }
    }
    valide = 1;
}

static fixed_t entre(fixed_t a, fixed_t b)
{
    return a + (fixed_t)(((int64_t)b - a) * fraction >> FRACBITS);
}

static int proche(fixed_t a, fixed_t b)
{
    return llabs((int64_t)a - b) < SAUT;
}

void __wrap_P_SetupLevel(int episode, int map, int playermask, skill_t skill)
{
    valide = 0;
    __real_P_SetupLevel(episode, map, playermask, skill);
    valide = 0;
}

void __wrap_G_Ticker(void)
{
    photographie();
    __real_G_Ticker();
}

void __wrap_TryRunTics(void)
{
    int64_t date, base_ms;
    int tic;

    if (gamestate != GS_LEVEL || singletics || net_client_connected) {
        fraction = FRACUNIT;
        tic_vu = I_GetTime();
        __real_TryRunTics();
        return;
    }
    date = prochaine_image();
    tic = I_GetTime();
    if (tic != tic_vu) {
        tic_vu = tic;
        __real_TryRunTics();
    }
    /* The date of the image inside the current tic, to the microsecond:
     * I_GetTime counts from its own origin. */
    base_ms = (int64_t)DG_GetTicksMs() - I_GetTimeMS();
    fraction = (fixed_t)(((date / 1000 - base_ms * 1000) * TICRATE - (int64_t)tic_vu * 1000000) * FRACUNIT / 1000000);
    if (fraction < 0) fraction = 0;
    if (fraction > FRACUNIT) fraction = FRACUNIT;
}

#ifdef FLUIDE_CONTROLE
/* Bench build only: the world must be bit for bit what it was before. */
#include <stdio.h>
static uint64_t empreinte(player_t *p)
{
    uint64_t h = 1469598103934665603ULL;
    thinker_t *t;
    int i;
#define MELE(v) (h = (h ^ (uint32_t)(v)) * 1099511628211ULL)
    for (t = thinkercap.next; t != &thinkercap; t = t->next)
        if (est_mobj(t)) { mobj_t *m = (mobj_t *)t; MELE(m->x); MELE(m->y); MELE(m->z); MELE(m->angle); }
    for (i = 0; i < numsectors; i++) { MELE(sectors[i].floorheight); MELE(sectors[i].ceilingheight); }
    for (i = 0; i < NUMPSPRITES; i++) { MELE(p->psprites[i].sx); MELE(p->psprites[i].sy); }
    MELE(p->viewz);
    return h;
}
void dessine(player_t *player);
void __wrap_R_RenderPlayerView(player_t *player)
{
    static unsigned images;
    uint64_t h = empreinte(player);
    dessine(player);
    if (empreinte(player) != h) { fprintf(stderr, "FLUIDE_MONDE_MODIFIE\n"); abort(); }
    if (++images % 100 == 0) fprintf(stderr, "FLUIDE_MONDE_INTACT images=%u\n", images);
}
#else
#define dessine __wrap_R_RenderPlayerView
#endif

/* Moves the world between the two tics, draws, and puts everything back: the
 * game never sees an interpolated value. */
void dessine(player_t *player)
{
    static mobj_t *choses[CASES / 2];
    static struct { fixed_t x, y, z; } vraies[CASES / 2];
    static secteur_t *vrais;
    static int place;
    angle_t angle;
    fixed_t viewz, sx[NUMPSPRITES], sy[NUMPSPRITES];
    int i, k, n = 0, moi = (int)(player - players);
    thinker_t *t;

    if (!valide || fraction >= FRACUNIT || !player->mo || joueur[moi].mo != player->mo || nb_secteurs != numsectors) {
        __real_R_RenderPlayerView(player);
        return;
    }
    if (place < numsectors) {
        secteur_t *s = realloc(vrais, (size_t)numsectors * sizeof(*s));
        if (!s) { __real_R_RenderPlayerView(player); return; }
        vrais = s;
        place = numsectors;
    }
    angle = player->mo->angle;
    viewz = player->viewz;
    {
        chose_t *c = case_de(player->mo);
        if (c && c->mo && proche(c->x, player->mo->x) && proche(c->y, player->mo->y)) {
            player->mo->angle = joueur[moi].angle
                + (angle_t)(int32_t)(((int64_t)(int32_t)(angle - joueur[moi].angle) * fraction) >> FRACBITS);
            if (proche(joueur[moi].viewz, viewz)) player->viewz = entre(joueur[moi].viewz, viewz);
        }
    }
    for (k = 0; k < NUMPSPRITES; k++) {
        pspdef_t *p = &player->psprites[k];
        sx[k] = p->sx; sy[k] = p->sy;
        if (llabs((int64_t)joueur[moi].sx[k] - sx[k]) < 16 * FRACUNIT && llabs((int64_t)joueur[moi].sy[k] - sy[k]) < 16 * FRACUNIT) {
            p->sx = entre(joueur[moi].sx[k], sx[k]);
            p->sy = entre(joueur[moi].sy[k], sy[k]);
        }
    }
    for (t = thinkercap.next; t != &thinkercap && n < (int)CASES / 2; t = t->next) {
        mobj_t *mo = (mobj_t *)t;
        chose_t *c;
        if (!est_mobj(t) || !(c = case_de(mo)) || !c->mo || c->type != mo->type) continue;
        if (c->x == mo->x && c->y == mo->y && c->z == mo->z) continue;
        if (!proche(c->x, mo->x) || !proche(c->y, mo->y) || !proche(c->z, mo->z)) continue;
        choses[n] = mo;
        vraies[n].x = mo->x; vraies[n].y = mo->y; vraies[n].z = mo->z;
        n++;
        mo->x = entre(c->x, mo->x); mo->y = entre(c->y, mo->y); mo->z = entre(c->z, mo->z);
    }
    for (i = 0; i < numsectors; i++) {
        vrais[i].sol = sectors[i].floorheight;
        vrais[i].plafond = sectors[i].ceilingheight;
        if (proche(secteurs[i].sol, vrais[i].sol)) sectors[i].floorheight = entre(secteurs[i].sol, vrais[i].sol);
        if (proche(secteurs[i].plafond, vrais[i].plafond)) sectors[i].ceilingheight = entre(secteurs[i].plafond, vrais[i].plafond);
    }

    __real_R_RenderPlayerView(player);

    for (i = 0; i < numsectors; i++) {
        sectors[i].floorheight = vrais[i].sol;
        sectors[i].ceilingheight = vrais[i].plafond;
    }
    for (i = 0; i < n; i++) {
        choses[i]->x = vraies[i].x; choses[i]->y = vraies[i].y; choses[i]->z = vraies[i].z;
    }
    for (k = 0; k < NUMPSPRITES; k++) { player->psprites[k].sx = sx[k]; player->psprites[k].sy = sy[k]; }
    player->mo->angle = angle;
    player->viewz = viewz;
}
