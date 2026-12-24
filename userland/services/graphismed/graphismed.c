/*
 * graphismed -- the graphics balancer (BOUCHAUD_REPARTITEUR_GRAPHIQUE_V1).
 *
 * Ring 3, supervised by serviced, NOT part of the health contract. Bootstrap:
 *   [0] control channel    READ | WRITE | WAIT
 *   [1] graphics capability INSPECT | GRAPHICS_CONTROL
 *
 * Two jobs, both policy; the kernel keeps the mechanisms:
 *   * display: once per boot, take the monitor's native mode BEFORE the desktop
 *     appears (switching blanks the screen), then bring up the copy engine and
 *     the page flip, watch them, keep or give back (crash guard on /persist,
 *     automatic return to the firmware mode held by the kernel);
 *   * balance: every 250 ms, tell the renderers of the open windows from the
 *     computations, so that a busy machine delays the second, not the first.
 * The copies go to the GPU engine while it works, to the CPU otherwise. That
 * engine only copies: drawing and computing stay on the CPU cores.
 */
#include "bouchaud/sdk.h"
#include "politique.h"

#define TICK          (250 * GP_MS)
#define SETTLE        (3000 * GP_MS)
#define RETURN_S      20
#define EARLY_RETURN_S 60       /* counted from the desktop: copies and flip come first */
#define PERSIST_WAIT  (1000 * GP_MS)
#define EARLY_TICK    (20 * GP_MS)
#define WATCH_NS      (5000 * GP_MS)
#define PROOF_NS      (30000 * GP_MS)
#define MARK_PATH     "/persist/graphismed.etat"
#define CLASS_LOGS    40

enum phase { BEFORE_DESKTOP, WAIT_DESKTOP, GPU, FLIP, NATIVE, NATIVE_UP, WATCH, PROOF, CRUISE, REARM };

static bo_handle_t gfx;
static enum phase phase;
static bo_u64 phase_at, first_frame_at, faults_seen, summary_at, class_changes, class_logged;
static bo_u32 gpu_step, rearms;
static bo_u64 fault_at;   /* 0: no fault waiting for a new start */
static struct gp_guard guard;
static struct gp_trial trial;
static int cleared, proven, early, hurry, engine_tried;
static struct gp_table table;
static struct bo_graphics_load loads[GP_PROCS];

static bo_u64 now(void) { bo_i64 t = bo_time_now_ns(); return t < 0 ? 0 : (bo_u64)t; }

static void to(enum phase p) { phase = p; phase_at = now(); }

static void say(const char *what, const char *k, bo_i64 v)
{
    bo_say("[GRAPHISMED] ");
    bo_say(what);
    if (k) bo_say_kv(k, v);
    bo_say_kv("t_ms", (bo_i64)(now() / GP_MS));
    bo_say("\n");
}

/* ---- durable mark: "<mark> <failures> <build>\n" --------------------------- */

static bo_usize put_u64(char *d, bo_usize at, bo_u64 v)
{
    char t[24]; int i = 24;
    do { t[--i] = (char)('0' + v % 10); v /= 10; } while (v);
    while (i < 24) d[at++] = t[i++];
    return at;
}

static bo_u64 get_u64(const char *s, bo_usize n, bo_usize *at)
{
    bo_u64 v = 0;
    while (*at < n && s[*at] == ' ') (*at)++;
    while (*at < n && s[*at] >= '0' && s[*at] <= '9') v = v * 10 + (bo_u64)(s[(*at)++] - '0');
    return v;
}

static struct gp_guard read_mark(void)
{
    struct gp_guard g = { GP_NONE, 0, 0 };
    char b[80];
    bo_usize at = 0;
    bo_i64 n, fd = bo_posix_open(MARK_PATH, 0);
    if (fd < 0) return g;
    n = bo_posix_read(fd, b, sizeof(b));
    bo_posix_close(fd);
    if (n <= 0 || b[n - 1] != '\n') return g;
    g.mark = (enum gp_mark)get_u64(b, (bo_usize)n, &at);
    g.failures = (bo_u32)get_u64(b, (bo_usize)n, &at);
    g.build = get_u64(b, (bo_usize)n, &at);
    if (g.mark > GP_GOOD) g.mark = GP_NONE;
    return g;
}

static int write_mark(struct gp_guard g)
{
    char b[80];
    bo_usize n = 0;
    bo_i64 rc, fd = bo__sys6(2 /* open */, (bo_u64)MARK_PATH, 01 | 0100 | 01000, 0600, 0, 0, 0);
    bo_u64 t = now();
    if (fd < 0) { say("marque=refusee", "rc", fd); return 0; }
    n = put_u64(b, n, g.mark); b[n++] = ' ';
    n = put_u64(b, n, g.failures); b[n++] = ' ';
    n = put_u64(b, n, g.build); b[n++] = '\n';
    rc = bo_posix_write(fd, b, n);
    if (rc == (bo_i64)n) rc = bo_posix_fsync(fd);
    bo_posix_close(fd);
    say("marque=ecrite", "etat", g.mark);
    say("marque=duree", "us", (bo_i64)((now() - t) / 1000));
    return rc >= 0;
}

/* ---- display ---------------------------------------------------------------- */

static int order(bo_u32 what, bo_u64 a) { return bo_graphics_order(gfx, what, a, 0) == 0; }

static void give_back(const char *why)
{
    say(why, 0, 0);
    order(BO_GFX_FIRMWARE, 0);
    /* The machine is alive: the attempt ended by a decision, not by a crash. */
    guard.mark = GP_GOOD;
    write_mark(guard);
    to(CRUISE);
}

static void display(const struct bo_graphics_state *s)
{
    bo_u64 t = now();
    switch (phase) {
    case BEFORE_DESKTOP:
        /* The mark must be readable: without it, a boot that died here would
         * die again. No answer in time: the desktop comes, the switch later. */
        if (!s->frames && !s->orders && (s->flags & BO_GFX_NATIVE_AVAILABLE)) {
            if (!(s->flags & BO_GFX_PERSIST_READY) && t - phase_at < PERSIST_WAIT) return;
            if (s->flags & BO_GFX_PERSIST_READY) {
                struct gp_guard prev = read_mark();
                if (gp_may_try(prev, s->build, &guard) && write_mark(guard))
                    early = order(BO_GFX_NATIVE, EARLY_RETURN_S);
                hurry = early && gp_may_hurry(prev);
            }
        }
        order(BO_GFX_SHOW, (bo_u64)hurry);
        say("avant_bureau", "mode_demande", early);
        to(WAIT_DESKTOP);
        return;
    case WAIT_DESKTOP:
        /* The desktop's thread switches the mode: the engine right after it. */
        if (hurry && !engine_tried && (s->flags & BO_GFX_NATIVE_ACTIVE)) {
            engine_tried = 1;
            say("moteur_3d avant_bureau=1", "demande", order(BO_GFX_ENGINE, 0));
        }
        if (!s->frames) return;
        if (!first_frame_at) first_frame_at = t;
        if (t - first_frame_at < SETTLE) return;
        faults_seen = s->gpu_faults;
        if (early) { gpu_step = 1; to(GPU); return; }
        if (s->orders) { say("reprise=1", "ordres", (bo_i64)s->orders); guard.build = s->build; to(PROOF); return; }
        if (!(s->flags & (BO_GFX_NATIVE_AVAILABLE | BO_GFX_FLIP_READY))) {
            say("affichage=micrologiciel raison=materiel", 0, 0);
            to(CRUISE);
            return;
        }
        if (!gp_may_try(read_mark(), s->build, &guard)) {
            write_mark(guard);
            say("affichage=micrologiciel raison=essai_precedent_interrompu", "echecs", guard.failures);
            to(CRUISE);
            return;
        }
        if (!write_mark(guard)) {
            say("affichage=micrologiciel raison=marque_non_durable", 0, 0);
            to(CRUISE);
            return;
        }
        gpu_step = 1;
        to(GPU);
        return;
    case GPU:       /* one step per tick: serviced must hear us in between */
        if (s->flags & BO_GFX_ENGINE_BUSY) return; /* one bring-up at a time */
        if (!order(BO_GFX_GPU_STEP, gpu_step)) {
            say("copies=processeur", "etape_refusee", gpu_step);
            to(FLIP);
        } else if (++gpu_step > 5) {
            say("copies=gpu", 0, 0);
            to(FLIP);
        }
        return;
    case FLIP:
        if (!(s->flags & BO_GFX_FLIP_READY)) { to(NATIVE); return; }
        if (!(s->flags & BO_GFX_FLIP_ACTIVE) && t - phase_at < 3000 * GP_MS) { order(BO_GFX_FLIP, 1); return; }
        say("echange", "actif", s->flags & BO_GFX_FLIP_ACTIVE ? 1 : 0);
        to(NATIVE);
        return;
    case NATIVE:
        if (!(s->flags & BO_GFX_NATIVE_AVAILABLE)) { to(PROOF); return; }
        /* Asked before the desktop: it holds, or the hardware refused it. A
         * second switch would blank the screen under the user's eyes. */
        if (early) { to(NATIVE_UP); return; }
        if (!order(BO_GFX_NATIVE, RETURN_S)) { give_back("mode=refuse"); return; }
        to(NATIVE_UP);
        return;
    case NATIVE_UP:
        if ((s->flags & BO_GFX_NATIVE_ACTIVE) && (s->flags & BO_GFX_UNCONFIRMED)) { cleared = 0; to(WATCH); }
        else if (t - phase_at > 5000 * GP_MS) give_back("mode=non_applique");
        return;
    case WATCH:
        /* The switch itself starves the screen for an instant: the witnesses
         * and the counters start one second later. */
        if (!cleared) {
            if (t - phase_at < 1000 * GP_MS) return;
            order(BO_GFX_CLEAR, 0);
            trial.frames = s->frames;
            trial.missed = s->missed;
            cleared = 1;
            return;
        }
        if (t - phase_at < WATCH_NS) return;
        if (!gp_native_holds(s, trial)) { give_back("mode=rendu"); return; }
        order(BO_GFX_CONFIRM, 0);
        say("mode=confirme", "millihz", s->measured_mhz);
        to(PROOF);
        return;
    case PROOF:
        /* The 3D engine, once per boot, while the mark still says "trial": a
         * machine that dies here leaves it closed at the next boot. */
        if (!engine_tried && t - phase_at >= 1000 * GP_MS) {
            engine_tried = 1;
            say("moteur_3d", "demande", order(BO_GFX_ENGINE, 0));
            return;
        }
        if (t - phase_at < PROOF_NS) return;
        guard.mark = GP_GOOD;
        guard.failures = 0;
        write_mark(guard);
        proven = 1;
        to(CRUISE);
        return;
    case CRUISE:
        /* Somebody chose the native mode by hand and it holds: trust it again. */
        if (guard.mark == GP_REST && !proven && (s->flags & BO_GFX_NATIVE_ACTIVE) && !(s->flags & BO_GFX_UNCONFIRMED))
            to(PROOF);
        else if (fault_at && gp_may_rearm(s->gpu_faults, rearms, t - fault_at)) {
            rearms++;
            fault_at = 0;
            gpu_step = 1;
            say("copies=relance", "essai", rearms);
            to(REARM);
        }
        return;
    case REARM:     /* the same proofs as at boot, one per tick */
        if (!order(BO_GFX_GPU_STEP, gpu_step)) {
            say("copies=processeur", "etape_refusee", gpu_step);
            fault_at = t;
            to(CRUISE);
        } else if (++gpu_step > 5) {
            say("copies=gpu reprise=1", "essai", rearms);
            to(CRUISE);
        }
        return;
    }
}

/* ---- balance ---------------------------------------------------------------- */

static int set_class(void *ctx, const struct bo_graphics_load *l, int graphics)
{
    (void)ctx;
    if (bo_graphics_order(gfx, BO_GFX_CLASS, l->pid, (bo_u64)graphics) != 0) return 0;
    class_changes++;
    if (class_logged < CLASS_LOGS) {
        class_logged++;
        bo_say("[GRAPHISMED] classe=");
        bo_say(graphics ? "rendu" : "calcul");
        bo_say_kv("pid", l->pid);
        bo_say_kv("salve_ms", (bo_i64)(l->burst_ns / GP_MS));
        bo_say("\n");
    }
    return 1;
}

static void tick(void)
{
    struct bo_graphics_state s;
    bo_i64 n;
    if (bo_graphics_state(gfx, &s) != 0) return;
    display(&s);
    if (s.gpu_faults != faults_seen && phase > GPU) {
        faults_seen = s.gpu_faults;
        fault_at = now();
        say("copies=processeur raison=panne_gpu", "pannes", (bo_i64)s.gpu_faults);
    }
    n = bo_graphics_loads(gfx, loads, GP_PROCS);
    if (n > 0) gp_balance(&table, loads, (int)n, set_class, 0);
    if (now() - summary_at >= 60000 * GP_MS) {
        summary_at = now();
        class_logged = 0;
        bo_say("[GRAPHISMED] releve");
        bo_say_kv("drapeaux", s.flags);
        bo_say_kv("trames", (bo_i64)s.frames);
        bo_say_kv("manques", (bo_i64)s.missed);
        bo_say_kv("classements", (bo_i64)class_changes);
        bo_say("\n");
    }
}

/* ---- control channel (same protocol as healthd) ------------------------------ */

static int prefix(const char *s, bo_usize n, const char *p)
{
    bo_usize i;
    for (i = 0; p[i]; i++) if (i >= n || s[i] != p[i]) return 0;
    return 1;
}

static bo_usize put(char *d, bo_usize at, bo_usize cap, const char *s, bo_usize n)
{
    bo_usize i;
    for (i = 0; i < n && at < cap; i++) d[at++] = s[i];
    return at;
}

/* 0: go on, 1: leave. */
static int control(bo_handle_t ch)
{
    char in[128], out[160];
    struct bo_recv_meta meta;
    for (;;) {
        bo_usize len;
        bo_i64 got = bo_channel_recv(ch, in, sizeof(in), 0, 0, &meta);
        if (got == -BO_E_WOULD_BLOCK) return 0;
        if (got < 0) return 1;
        if (prefix(in, (bo_usize)got, "ping ")) {
            len = put(out, 0, sizeof(out), "pong ", 5);
            len = put(out, len, sizeof(out), in + 5, (bo_usize)got - 5);
            out[len++] = ' ';
            len = put_u64(out, len, (bo_u64)bo_handle_count());
            out[len++] = ' ';
            len = put_u64(out, len, now());
        } else if (prefix(in, (bo_usize)got, "hello ")) {
            len = put(out, 0, sizeof(out), "ready ", 6);
            len = put(out, len, sizeof(out), in + 6, (bo_usize)got - 6);
        } else if (prefix(in, (bo_usize)got, "stop")) {
            (void)bo_channel_send(ch, "bye", 3, 0, 0);
            return 1;
        } else {
            len = put(out, 0, sizeof(out), "error", 5);
        }
        if (bo_channel_send(ch, out, len, 0, 0) < 0) return 1;
    }
}

int bo_main(const struct bo_start *start)
{
    struct bo_handle_info info;
    struct bo_wait_event ev[1];
    bo_u64 next;
    bo_i64 ws, v = bo_version();
    if (v < 0 || (v >> 16) != BO_ABI_MAJOR || (v & 0xffff) < 9) return 2;
    if (start->bootstrap_count < 1) return 3;
    if (start->bootstrap_count >= 2 && bo_handle_info(start->bootstrap[1], &info) == 0
        && info.kind == BO_KIND_GRAPHISMES && (info.rights & BO_RIGHT_GRAPHICS_CONTROL))
        gfx = start->bootstrap[1];
    if ((ws = bo_waitset_create()) < 0) return 3;
    if (bo_waitset_add((bo_handle_t)ws, start->bootstrap[0], 1) != 0) return 3;
    say("debut", "capacite", gfx ? 1 : 0);
    summary_at = now();
    phase_at = now();
    for (next = now();;) {
        bo_u64 t = now();
        if (gfx && t >= next) { tick(); next = now() + (phase == BEFORE_DESKTOP || (hurry && !engine_tried) ? EARLY_TICK : TICK); t = now(); }
        bo_waitset_wait((bo_handle_t)ws, ev, 1, next > t ? next - t : TICK);
        if (control(start->bootstrap[0])) return 0;
    }
}
