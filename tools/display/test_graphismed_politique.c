/* Host test of userland/services/graphismed/politique.h:
 *   cc -Wall -Wextra -Werror -Iuserland/libs/bouchaud-sdk/include -Iuserland/services/graphismed \
 *      tools/display/test_graphismed_politique.c -o /tmp/t && /tmp/t */
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "politique.h"

static int asked[1000];
static int refuse_pid;
static int order(void *ctx, const struct bo_graphics_load *l, int graphics)
{
    (void)ctx;
    if ((int)l->pid == refuse_pid) return 0;
    asked[l->pid] = graphics ? 1 : -1;
    return 1;
}
static void apply(struct bo_graphics_load *l, int n)
{
    int i;
    for (i = 0; i < n; i++) {
        if (asked[l[i].pid] == 1) l[i].flags |= BO_GFX_LOAD_INTERACTIVE;
        if (asked[l[i].pid] == -1) l[i].flags &= ~BO_GFX_LOAD_INTERACTIVE;
    }
}

static void guard(void)
{
    struct gp_guard next, m = { GP_NONE, 0, 0 };
    int i;
    assert(gp_may_try(m, 7, &next) && next.mark == GP_TRIAL && next.failures == 0 && next.build == 7);
    /* Three boots die in the trial: each is followed by a boot at rest, and
     * the fourth attempt never happens. */
    for (i = 1; i <= GP_FAILURES_MAX; i++) {
        assert(next.mark == GP_TRIAL);
        m = next;
        assert(!gp_may_try(m, 7, &next) && next.mark == GP_REST && (int)next.failures == i);
        m = next;
        assert(gp_may_try(m, 7, &next) == (i < GP_FAILURES_MAX));
        assert((int)next.failures == i);
    }
    m = next;
    assert(!gp_may_try(m, 7, &next) && next.mark == GP_REST);
    /* Another build starts afresh; a proven display tries every time. */
    assert(gp_may_try(m, 8, &next) && next.failures == 0);
    m.mark = GP_GOOD;
    assert(gp_may_try(m, 7, &next) && next.failures == 0);
    /* Only a proven boot may hurry: never after a trial, a rest or nothing. */
    assert(gp_may_hurry(m));
    m.mark = GP_TRIAL; assert(!gp_may_hurry(m));
    m.mark = GP_REST; assert(!gp_may_hurry(m));
    m.mark = GP_NONE; assert(!gp_may_hurry(m));
}

static void native(void)
{
    struct bo_graphics_state s;
    struct gp_trial from = { 1000, 10 };
    memset(&s, 0, sizeof(s));
    s.flags = BO_GFX_NATIVE_ACTIVE | BO_GFX_FLIP_ACTIVE;
    s.measured_mhz = 100004; s.frames = 1400; s.missed = 10;
    assert(gp_native_holds(&s, from));
    s.missed = 30; assert(!gp_native_holds(&s, from)); s.missed = 10;
    s.measured_mhz = 60000; assert(!gp_native_holds(&s, from)); s.measured_mhz = 100004;
    s.flags |= BO_GFX_UNDERFLOW; assert(!gp_native_holds(&s, from));
    s.flags = BO_GFX_NATIVE_ACTIVE | BO_GFX_FLIP_FAULT; assert(!gp_native_holds(&s, from));
    s.flags = 0; assert(!gp_native_holds(&s, from));
}

/* The browser measured on the Trigkey: host, compositor and page (short
 * bursts), workers (never sleep), a service and an unrelated program. */
static void balance(void)
{
    static struct gp_table t;
    struct bo_graphics_load l[] = {
        { 74, 1, BO_GFX_LOAD_WINDOW, 27, 0, 0, 0 },
        { 77, 74, 0, 33, 0, 0, 80000 }, { 78, 74, 0, 27, 0, 0, 3 * GP_MS },
        { 90, 78, 0, 6, 0, 0, 900 * GP_MS }, { 24, 11, 0, 2, 0, 0, 0 },
        { 500, 1, 0, 1, 0, 0, 5000 * GP_MS }, { 73, 1, BO_GFX_LOAD_WINDOW | BO_GFX_LOAD_FOCUS, 1, 0, 0, 5000 * GP_MS },
    };
    const int n = sizeof(l) / sizeof(l[0]);
    int i;
    assert(gp_balance(&t, l, n, order, 0) == 1 && asked[73] == 1);   /* in front: at once */
    apply(l, n);
    gp_balance(&t, l, n, order, 0); apply(l, n);
    assert(asked[74] == 1 && asked[77] == 1 && asked[78] == 1);
    assert(asked[90] == 0 && asked[24] == 0 && asked[500] == 0);
    /* Settled: silent. */
    for (i = 0; i < 20; i++) assert(gp_balance(&t, l, n, order, 0) == 0);
    /* A thread born in a renderer (class normal) is caught up. */
    l[1].flags = 0; asked[77] = 0;
    assert(gp_balance(&t, l, n, order, 0) == 1 && asked[77] == 1); apply(l, n);
    /* The page starts computing: demoted at once, trusted again 2 s later. */
    l[2].burst_ns = GP_BURST_NS;
    assert(gp_balance(&t, l, n, order, 0) == 1 && asked[78] == -1); apply(l, n);
    l[2].burst_ns = GP_MS;
    for (i = 0; i < GP_CALM_AFTER - 1; i++) assert(gp_balance(&t, l, n, order, 0) == 0);
    assert(gp_balance(&t, l, n, order, 0) == 1 && asked[78] == 1); apply(l, n);
    /* Doom leaves the front while it still computes. */
    l[6].flags &= ~BO_GFX_LOAD_FOCUS;
    assert(gp_balance(&t, l, n, order, 0) == 1 && asked[73] == -1); apply(l, n);
    /* A refused order is asked again. */
    refuse_pid = 78; l[2].burst_ns = GP_BURST_NS;
    assert(gp_balance(&t, l, n, order, 0) == 0);
    refuse_pid = 0;
    assert(gp_balance(&t, l, n, order, 0) == 1); apply(l, n);
    /* A dead pid leaves the table: its successor starts from nothing. */
    assert(gp_balance(&t, l, 2, order, 0) == 0);
    asked[78] = 0; l[2].burst_ns = 0; l[2].flags = 0;
    assert(gp_balance(&t, l, 3, order, 0) == 0);
    assert(gp_balance(&t, l, 3, order, 0) == 1 && asked[78] == 1);
}

static void rearm(void)
{
    assert(!gp_may_rearm(0, 0, GP_REARM_AFTER));
    assert(!gp_may_rearm(1, 0, GP_REARM_AFTER - 1));
    assert(gp_may_rearm(1, 0, GP_REARM_AFTER));
    assert(gp_may_rearm(9, GP_REARM_MAX - 1, GP_REARM_AFTER));
    assert(!gp_may_rearm(9, GP_REARM_MAX, 100 * GP_REARM_AFTER));
}

int main(void)
{
    guard();
    rearm();
    native();
    balance();
    puts("GRAPHISMED_POLITIQUE_OK");
    return 0;
}
