/* Signaux adresses a UN FIL (tkill, tgkill, pthread_kill) et attentes futex.
 *
 * JavaScriptCore (Claude Code) suspend un fil par un signal cible : le
 * gestionnaire doit s'executer sur CE fil, meme endormi sans delai dans un
 * futex, puis le futex doit reprendre. Meme sonde sous Linux : tout est ok.
 *   gcc -O2 -static-pie -fPIE -pthread signal-fil-probe.c
 */
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <sched.h>
#include <semaphore.h>
#include <setjmp.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

static int echecs;
static void juge(int bon, const char *nom, long a, long b)
{
    printf("  %s %s (%ld/%ld)\n", bon ? "ok   " : "ECHEC", nom, a, b);
    fflush(stdout);
    echecs += !bon;
}
static double maintenant(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}
static pid_t tid(void) { return syscall(SYS_gettid); }
static int attends(atomic_int *v, int voulu, double delai)
{
    double fin = maintenant() + delai;
    while (atomic_load(v) < voulu) {
        if (maintenant() > fin)
            return 0;
        usleep(200);
    }
    return 1;
}
static int sem_borne(sem_t *s, double delai)
{
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    t.tv_sec += (time_t)delai;
    int r;
    while ((r = sem_timedwait(s, &t)) && errno == EINTR);
    return r == 0;
}

static atomic_int cible, recus, egares, fini;
static void note(int s) { (void)s; atomic_fetch_add(tid() == cible ? &recus : &egares, 1); }

/* FUTEX_WAKE_OP : le second mot change, et ses attendants se reveillent selon
 * son ANCIENNE valeur (Qt et la glibc en dependent). */
#define CODE(op, val, cmp, borne) ((unsigned)(op) << 28 | (cmp) << 24 | ((val) & 0xfff) << 12 | ((borne) & 0xfff))
static _Atomic unsigned mot_b;
static atomic_int prets_b, leves_b;
static void *dormeur_b(void *x)
{
    atomic_fetch_add(&prets_b, 1);
    syscall(SYS_futex, &mot_b, 128, 7, NULL, NULL, 0);
    atomic_fetch_add(&leves_b, 1);
    return x;
}
static void *compteur_b(void *x)
{
    for (int i = 0; i < 100000; i++) atomic_fetch_add(&mot_b, 1);
    return x;
}
static void wake_op(void)
{
    static const struct { unsigned avant, code, apres; int leve; } cas[] = {
        { 7, CODE(1, 5, 0, 7), 12, 1 },       /* += 5 si == 7 */
        { 7, CODE(2, 8, 4, 0), 15, 1 },       /* |= 8 si > 0 : la forme de Qt */
        { 7, CODE(0, -1, 4, 7), -1u, 0 },     /* = -1 si > 7 : non */
        { 7, CODE(3, 3, 1, 7), 4, 0 },        /* &= ~3 si != 7 : non */
        { 7, CODE(8 | 4, 5, 3, 7), 39, 1 },   /* ^= 1 << 5 si <= 7 */
    };
    static unsigned mot_a;
    int bons = 0;
    for (unsigned i = 0; i < sizeof cas / sizeof *cas; i++) {
        pthread_t d;
        mot_b = cas[i].avant; prets_b = leves_b = 0;
        pthread_create(&d, NULL, dormeur_b, NULL);
        attends(&prets_b, 1, 5);
        usleep(30000);
        long n = syscall(SYS_futex, &mot_a, 5 | 128, 1, 1L, &mot_b, cas[i].code);
        int leve = attends(&leves_b, 1, cas[i].leve ? 2 : 0.05);
        bons += n == cas[i].leve && leve == cas[i].leve && mot_b == cas[i].apres;
        syscall(SYS_futex, &mot_b, 129, 1, NULL, NULL, 0);
        pthread_join(d, NULL);
    }
    juge(bons == 5, "FUTEX_WAKE_OP : operations et comparaisons", bons, 5);

    /* Atomique face aux ecritures ordinaires des autres fils. */
    pthread_t c;
    mot_b = 0;
    pthread_create(&c, NULL, compteur_b, NULL);
    for (int i = 0; i < 20000; i++) syscall(SYS_futex, &mot_a, 5 | 128, 0, 0L, &mot_b, CODE(1, 1, 0, 0));
    pthread_join(c, NULL);
    juge(mot_b == 120000, "FUTEX_WAKE_OP : aucune addition perdue", mot_b, 120000);
    juge(syscall(SYS_futex, &mot_a, 5 | 128, 1, 1L, (void *)16, 0) == -1 && errno == EFAULT &&
         syscall(SYS_futex, &mot_a, 5 | 128, 1, 1L, &mot_b, CODE(6, 0, 0, 0)) == -1 && errno == ENOSYS,
         "FUTEX_WAKE_OP : erreurs", errno, ENOSYS);
    unsigned r = 9, e = 9, s = 9;
    juge(!syscall(SYS_getresuid, &r, &e, &s) && r == getuid() && e == geteuid() && s == r, "getresuid", r, e);
}

/* Des voisins toujours en appel systeme : les premiers a voler un signal. */
static void *voisin(void *x) { while (!fini) syscall(SYS_getppid); return x; }

static atomic_int mot, endormi, revenu;
static void *dormeur_futex(void *x)
{
    cible = tid();
    endormi = 1;
    while (!mot)
        syscall(SYS_futex, &mot, 128, 0, NULL, NULL, 0);
    revenu = 1;
    return x;
}
static void *dormeur_bref(void *x)
{
    cible = tid();
    endormi = 1;
    while (!mot)
        usleep(100);
    return x;
}

/* La suspension de WTF::Thread : signal, sem_post, sigsuspend, signal. */
static sem_t accuse;
static atomic_int suspendu;
static void suspend_ou_reprend(int s)
{
    if (tid() != cible) { atomic_fetch_add(&egares, 1); return; }
    if (suspendu) return; /* signal de reprise : sort de sigsuspend */
    suspendu = 1;
    sem_post(&accuse);
    sigset_t m;
    sigfillset(&m);
    sigdelset(&m, s);
    sigsuspend(&m);
    suspendu = 0;
    sem_post(&accuse);
}

/* Aller-retour par variables de condition, sous une pluie de signaux. */
static pthread_mutex_t verrou = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cond_a = PTHREAD_COND_INITIALIZER, cond_b = PTHREAD_COND_INITIALIZER;
static int tour;
static atomic_int echanges, tid_b;
#define ECHANGES 20000
static void *joueur(void *x)
{
    int moi = x != NULL;
    if (moi) tid_b = tid(); else cible = tid();
    for (int i = 0; i < ECHANGES; i++) {
        pthread_mutex_lock(&verrou);
        while (tour != moi)
            pthread_cond_wait(moi ? &cond_b : &cond_a, &verrou);
        tour = !moi;
        pthread_cond_signal(moi ? &cond_a : &cond_b);
        pthread_mutex_unlock(&verrou);
        atomic_fetch_add(&echanges, 1);
    }
    return x;
}
static void rien(int s) { (void)s; }

static void pose(int s, void (*f)(int), int drapeaux)
{
    struct sigaction a = { .sa_handler = f, .sa_flags = drapeaux };
    sigemptyset(&a.sa_mask);
    sigaction(s, &a, NULL);
}

/* Un calcul sans aucun appel systeme, sous une pluie de signaux : ils arrivent,
 * et aucun registre ne bouge. */
static atomic_int calcule, pluie;
static long derive;
static void *calcul(void *x)
{
    cible = tid();
    calcule = 1;
    while (pluie < 2000) {
        long g = 0;
        __asm__ volatile(
            "mov $1, %%rax\n mov $2, %%rbx\n mov $3, %%rcx\n mov $4, %%rdx\n mov $5, %%rsi\n"
            "mov $6, %%rdi\n mov $7, %%r8\n mov $8, %%r9\n mov $9, %%r10\n mov $10, %%r11\n"
            "mov $11, %%r12\n mov $12, %%r13\n mov $13, %%r14\n mov $14, %%r15\n movq %%r15, %%xmm7\n"
            "movq $77, -64(%%rsp)\n"
            "movq $200000, %0\n1: decq %0\n jnz 1b\n"
            "add %%rbx, %%rax\n add %%rcx, %%rax\n add %%rdx, %%rax\n add %%rsi, %%rax\n"
            "add %%rdi, %%rax\n add %%r8, %%rax\n add %%r9, %%rax\n add %%r10, %%rax\n"
            "add %%r11, %%rax\n add %%r12, %%rax\n add %%r13, %%rax\n add %%r14, %%rax\n add %%r15, %%rax\n"
            "movq %%xmm7, %%rbx\n add %%rbx, %%rax\n add -64(%%rsp), %%rax\n mov %%rax, %0\n"
            : "+m"(g) :: "rax", "rbx", "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12",
              "r13", "r14", "r15", "xmm7", "cc", "memory");
        derive += g != 105 + 14 + 77;
    }
    return x;
}
static void goutte(int s) { double x = s; __asm__ volatile("movq %0, %%xmm7" :: "x"(x) : "xmm7"); atomic_fetch_add(&pluie, 1); }

static siginfo_t vue;
static atomic_int vues;
static int valeurs[8];
static void lis_info(int s, siginfo_t *i, void *u)
{
    (void)s; (void)u;
    vue = *i;
    if (vues < 8) valeurs[vues] = i->si_value.sival_int;
    vues++;
}
static char pile_autre[65536];
static atomic_int sur_autre;
static sigjmp_buf retour;
static void debordement(int s, siginfo_t *i, void *u)
{
    (void)s; (void)i; (void)u;
    char ici;
    stack_t p;
    sigaltstack(NULL, &p);
    sur_autre = &ici > pile_autre && &ici < pile_autre + sizeof pile_autre && p.ss_flags == SS_ONSTACK;
    siglongjmp(retour, 1);
}
static int creuse(int n) { volatile char bloc[4096]; bloc[0] = n; return creuse(n + 1) + bloc[0]; }
static void *deborde(void *x)
{
    stack_t p = { .ss_sp = pile_autre, .ss_size = sizeof pile_autre };
    sigaltstack(&p, NULL);
    if (!sigsetjmp(retour, 1)) creuse(0);
    return x;
}
static void complements(pid_t pid)
{
    pthread_t c;
    struct sigaction a = { .sa_sigaction = lis_info, .sa_flags = SA_SIGINFO };
    sigemptyset(&a.sa_mask);

    pose(SIGUSR1, goutte, SA_RESTART);
    cible = 0;
    pthread_create(&c, NULL, calcul, NULL);
    double fin = maintenant() + 60;
    attends(&calcule, 1, 5);
    while (pluie < 2000 && maintenant() < fin) {
        int avant = pluie;
        syscall(SYS_tgkill, pid, cible, SIGUSR1);
        for (double f = maintenant() + 2; pluie == avant && maintenant() < f;);
        if (pluie == avant) break;
    }
    juge(pluie >= 2000 && !derive, "calcul sans appel systeme : signaux, registres", pluie, derive);
    if (pluie >= 2000) pthread_join(c, NULL);

    sigaction(SIGUSR2, &a, NULL);
    syscall(SYS_tgkill, pid, tid(), SIGUSR2);
    juge(vues == 1 && vue.si_code == SI_TKILL && vue.si_pid == pid && vue.si_uid == getuid(), "siginfo de tgkill", vue.si_code, vue.si_pid);
    kill(pid, SIGUSR2);
    juge(vues == 2 && vue.si_code == SI_USER && vue.si_pid == pid, "siginfo de kill", vue.si_code, vue.si_pid);

    /* Temps reel : autant de livraisons que de levees, dans l'ordre. */
    sigset_t m, avant;
    sigemptyset(&m);
    sigaddset(&m, SIGRTMIN + 2);
    sigaddset(&m, SIGUSR2);
    pthread_sigmask(SIG_BLOCK, &m, &avant);
    sigaction(SIGRTMIN + 2, &a, NULL);
    vues = 0;
    for (int i = 0; i < 5; i++) sigqueue(pid, SIGRTMIN + 2, (union sigval){ .sival_int = 40 + i });
    kill(pid, SIGUSR2); kill(pid, SIGUSR2);
    siginfo_t i;
    struct timespec bref = { 0, 20000000 };
    int pris = sigtimedwait(&m, &i, &bref);
    juge(pris == SIGUSR2 && i.si_pid == pid && !vues, "sigtimedwait", pris, vues);
    pthread_sigmask(SIG_SETMASK, &avant, NULL);
    while (vues < 5 && maintenant() < fin) sched_yield();
    int ordre = 0;
    for (int k = 0; k < 5; k++) ordre += valeurs[k] == 40 + k;
    juge(vues == 5 && ordre == 5 && vue.si_code == SI_QUEUE, "signaux temps reel en file", vues, ordre);
    pthread_sigmask(SIG_BLOCK, &m, NULL);
    double t0 = maintenant();
    pris = sigtimedwait(&m, &i, &bref);
    juge(pris == -1 && errno == EAGAIN && maintenant() - t0 >= 0.02, "sigtimedwait : echeance", pris, (maintenant() - t0) * 1000);
    pthread_sigmask(SIG_SETMASK, &avant, NULL);

    struct sigaction d = { .sa_sigaction = debordement, .sa_flags = SA_SIGINFO | SA_ONSTACK };
    sigaction(SIGSEGV, &d, NULL);
    pthread_create(&c, NULL, deborde, NULL);
    pthread_join(c, NULL);
    juge(sur_autre, "debordement de pile, traite sur la pile alternative", sur_autre, 1);
    stack_t p = { .ss_sp = pile_autre, .ss_size = 100 };
    int trop = sigaltstack(&p, NULL), e = errno;
    juge(trop == -1 && e == ENOMEM && !sigaltstack(NULL, &p) && p.ss_flags == SS_DISABLE, "sigaltstack : refus, et une pile par fil", e, p.ss_flags);
}

int main(void)
{
    pthread_t v[3], d;
    pid_t pid = getpid();
    pose(SIGUSR1, note, SA_RESTART);
    for (int i = 0; i < 3; i++)
        pthread_create(&v[i], NULL, voisin, NULL);

    for (int genre = 0; genre < 2; genre++) {
        mot = endormi = recus = egares = 0;
        pthread_create(&d, NULL, dormeur_bref, NULL);
        attends(&endormi, 1, 5);
        int n = 0;
        for (; n < 200; n++) {
            int avant = recus + egares;
            genre ? syscall(SYS_tkill, cible, SIGUSR1) : syscall(SYS_tgkill, pid, cible, SIGUSR1);
            double fin = maintenant() + 2;
            while (recus + egares == avant && maintenant() < fin) usleep(50);
            if (recus + egares == avant) break;
        }
        juge(recus == 200 && !egares, genre ? "tkill : le fil vise" : "tgkill : le fil vise", recus, egares);
        mot = 1;
        pthread_join(d, NULL);
    }

    wake_op();

    mot = endormi = recus = egares = revenu = 0;
    pthread_create(&d, NULL, dormeur_futex, NULL);
    attends(&endormi, 1, 5);
    usleep(50000);
    syscall(SYS_tgkill, pid, cible, SIGUSR1);
    juge(attends(&recus, 1, 2) && !egares, "fil endormi dans un futex", recus, egares);
    mot = 1;
    syscall(SYS_futex, &mot, 129, 1, NULL, NULL, 0);
    juge(attends(&revenu, 1, 2), "le futex reprend apres le signal", revenu, 1);

    pose(SIGUSR2, suspend_ou_reprend, SA_RESTART);
    sem_init(&accuse, 0, 0);
    mot = endormi = egares = revenu = 0;
    pthread_create(&d, NULL, dormeur_futex, NULL);
    attends(&endormi, 1, 5);
    int tours = 0;
    for (; tours < 500; tours++) {
        syscall(SYS_tgkill, pid, cible, SIGUSR2);
        if (!sem_borne(&accuse, 3)) break;
        syscall(SYS_tgkill, pid, cible, SIGUSR2);
        if (!sem_borne(&accuse, 3)) break;
    }
    juge(tours == 500 && !egares, "suspension et reprise (JavaScriptCore)", tours, egares);
    mot = 1;
    syscall(SYS_futex, &mot, 129, 1, NULL, NULL, 0);
    attends(&revenu, 1, 2);
    fini = 1;

    pthread_t a, b;
    pose(SIGUSR1, rien, SA_RESTART);
    cible = 0;
    pthread_create(&a, NULL, joueur, NULL);
    pthread_create(&b, NULL, joueur, (void *)1);
    while (!cible || !tid_b) usleep(100);
    int vu = -1;
    double depuis = maintenant();
    while (echanges < 2 * ECHANGES && maintenant() - depuis < 8) {
        if (echanges != vu) { vu = echanges; depuis = maintenant(); }
        syscall(SYS_tgkill, pid, cible, SIGUSR1);
        syscall(SYS_tgkill, pid, tid_b, SIGUSR1);
        usleep(100);
    }
    juge(echanges == 2 * ECHANGES, "variables de condition sous signaux", echanges, 2 * ECHANGES);
    complements(pid);
    printf("SIGNAL_FIL_PROBE_%s echecs=%d\n", echecs ? "FAIL" : "OK", echecs);
    fflush(stdout);
    _exit(echecs != 0);
}
