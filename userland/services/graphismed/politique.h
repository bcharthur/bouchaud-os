/*
 * BOUCHAUD_REPARTITEUR_GRAPHIQUE_V1 -- the decisions of graphismed, and nothing
 * else: no system call, so tools/display/test_graphismed_politique.c plays
 * them on the host.
 */
#ifndef GRAPHISMED_POLITIQUE_H
#define GRAPHISMED_POLITIQUE_H

#include "bouchaud/abi.h"

#define GP_MS 1000000UL

/* ---- crash guard ---------------------------------------------------------- */
/* Written durably BEFORE the first order to the hardware, and again once the
 * display has held. A boot that finds "trial" died, or was switched off by
 * somebody facing a black screen: it stays on the firmware mode. */
enum gp_mark { GP_NONE, GP_TRIAL, GP_REST, GP_GOOD };
struct gp_guard { enum gp_mark mark; bo_u32 failures; bo_u64 build; };
#define GP_FAILURES_MAX 3

/* Reads the previous mark, returns 1 when this boot may try, and writes in
 * `next` what must be durable before anything else happens. */
static inline int gp_may_try(struct gp_guard prev, bo_u64 build, struct gp_guard *next)
{
    next->build = build;
    next->failures = 0;
    next->mark = GP_TRIAL;
    if (prev.mark == GP_NONE || prev.build != build || prev.mark == GP_GOOD) return 1;
    next->failures = prev.failures;
    if (prev.mark == GP_TRIAL) {
        next->failures++;
        next->mark = GP_REST;
        return 0;
    }
    if (prev.failures >= GP_FAILURES_MAX) { next->mark = GP_REST; return 0; }
    return 1;
}

/* The 3D engine normally opens once the native mode has held. A machine whose
 * last boot proved everything may open it BEFORE the desktop, so that the
 * wallpaper moves from its first image. The mark already says "trial": a boot
 * that dies there is followed by a boot at rest, as for the display. */
static inline int gp_may_hurry(struct gp_guard prev) { return prev.mark == GP_GOOD; }

/* ---- is the native mode worth keeping? ------------------------------------ */
struct gp_trial { bo_u64 frames; bo_u64 missed; };
static inline int gp_native_holds(const struct bo_graphics_state *s, struct gp_trial from)
{
    bo_u64 frames = s->frames - from.frames, missed = s->missed - from.missed;
    return (s->flags & BO_GFX_NATIVE_ACTIVE) && !(s->flags & (BO_GFX_UNDERFLOW | BO_GFX_FLIP_FAULT))
        && s->measured_mhz >= 99000 && s->measured_mhz <= 101000
        && missed * 50 <= frames + 50;
}

/* ---- bringing the copy engine back ----------------------------------------- */
/* A fault sends every copy back to the CPU. The engine is worth another start,
 * from scratch, once the desktop has settled -- but one that keeps failing is
 * left alone until the next boot. */
#define GP_REARM_AFTER  (20000 * GP_MS)
#define GP_REARM_MAX    3
static inline int gp_may_rearm(bo_u64 faults, bo_u32 rearms, bo_u64 since_fault)
{
    return faults != 0 && rearms < GP_REARM_MAX && since_fault >= GP_REARM_AFTER;
}

/* ---- graphics or compute? -------------------------------------------------- */
/* A renderer sleeps between two frames; a computation never does. The kernel
 * gives the CPU time of the longest activation in progress (`burst_ns`): it
 * keeps growing across preemptions and restarts at each real wake-up. */
#define GP_PROCS        256
#define GP_BURST_NS     (150 * GP_MS)
#define GP_CALM_NEW     2     /* ticks before a new process is served as graphics */
#define GP_CALM_AFTER   8     /* ticks before a computation is trusted again */

struct gp_proc { bo_u32 pid; bo_u32 calm; bo_u8 compute; bo_u8 graphics; bo_u8 seen; };
struct gp_table { struct gp_proc p[GP_PROCS]; };

static inline const struct bo_graphics_load *gp_find(const struct bo_graphics_load *l, int n, bo_u32 pid)
{
    int i;
    for (i = 0; i < n; i++) if (l[i].pid == pid) return &l[i];
    return 0;
}

/* Does this process belong to the family of an open window? */
static inline int gp_in_window(const struct bo_graphics_load *l, int n, const struct bo_graphics_load *x)
{
    int hop;
    for (hop = 0; x && hop < 32; hop++) {
        if (x->flags & BO_GFX_LOAD_WINDOW) return 1;
        x = gp_find(l, n, x->parent);
    }
    return 0;
}

static inline struct gp_proc *gp_slot(struct gp_table *t, bo_u32 pid)
{
    struct gp_proc *vacant = 0;
    int i;
    for (i = 0; i < GP_PROCS; i++) {
        if (t->p[i].pid == pid) return &t->p[i];
        if (!t->p[i].pid && !vacant) vacant = &t->p[i];
    }
    if (vacant) { vacant->pid = pid; vacant->calm = 0; vacant->compute = 0; vacant->graphics = 0; }
    return vacant;
}

/* One tick. Calls order(ctx, pid, graphics) only where something must change. */
static inline int gp_balance(struct gp_table *t, const struct bo_graphics_load *l, int n,
                             int (*order)(void *, const struct bo_graphics_load *, int), void *ctx)
{
    int i, changes = 0;
    for (i = 0; i < GP_PROCS; i++) t->p[i].seen = 0;
    for (i = 0; i < n; i++) {
        struct gp_proc *p;
        int want;
        if (!gp_in_window(l, n, &l[i]) || !(p = gp_slot(t, l[i].pid))) continue;
        p->seen = 1;
        if (l[i].burst_ns >= GP_BURST_NS) { p->compute = 1; p->calm = 0; }
        else if (p->calm < 1000) p->calm++;
        if (p->calm >= GP_CALM_AFTER) p->compute = 0;
        /* The window in front answers the user, even if it never sleeps. */
        want = (l[i].flags & BO_GFX_LOAD_FOCUS) ? 1 : p->compute ? 0 : p->calm >= GP_CALM_NEW;
        if (want != p->graphics || (want && !(l[i].flags & BO_GFX_LOAD_INTERACTIVE))) {
            if (order(ctx, &l[i], want)) { p->graphics = (bo_u8)want; changes++; }
        }
    }
    for (i = 0; i < GP_PROCS; i++) if (!t->p[i].seen) t->p[i].pid = 0;
    return changes;
}

#endif
