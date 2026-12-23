/* Memoire partagee System V et SO_PEERCRED : ce dont MIT-SHM a besoin.
 * Meme resultat attendu sous Linux. */
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/ipc.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

static int fautes;
#define VERIFIE(c, nom) do { int ok_ = !!(c); printf("  %s %s\n", ok_ ? "ok" : "ECHEC", nom); fflush(stdout); fautes += !ok_; } while (0)
#define TAILLE 300000
#define CLE 0x424f5348

int main(void)
{
    struct shmid_ds d;
    int id = shmget(IPC_PRIVATE, TAILLE, IPC_CREAT | 0600);
    char *a = shmat(id, 0, 0);
    VERIFIE(id >= 0 && a != (void *)-1 && a[0] == 0 && a[TAILLE - 1] == 0, "neuf-a-zero");
    VERIFIE(!shmctl(id, IPC_STAT, &d) && d.shm_segsz == TAILLE && d.shm_nattch == 1 && (d.shm_perm.mode & 0777) == 0600
            && d.shm_cpid == getpid(), "etat");
    /* Deux projections du meme segment, puis un processus sans lien d'heritage. */
    char *b = shmat(id, 0, SHM_RDONLY);
    a[12345] = 7;
    VERIFIE(b != (void *)-1 && b != a && b[12345] == 7, "deux-projections");
    int st = 0;
    if (!fork()) {
        shmdt(a); shmdt(b);
        char *c = shmat(id, 0, 0);
        if (c == (void *)-1 || c[12345] != 7) _exit(1);
        c[TAILLE - 1] = 9;
        _exit(0);
    }
    wait(&st);
    VERIFIE(st == 0 && a[TAILLE - 1] == 9, "autre-processus");
    VERIFIE(!shmctl(id, IPC_STAT, &d) && d.shm_nattch == 2, "compte-apres-sa-fin");
    /* Retire mais encore tenu : utilisable jusqu'au dernier detachement. */
    VERIFIE(!shmctl(id, IPC_RMID, 0) && a[12345] == 7 && !shmctl(id, IPC_STAT, &d) && (d.shm_perm.mode & SHM_DEST), "retire-mais-tenu");
    VERIFIE(!shmdt(a) && !shmdt(b) && shmctl(id, IPC_STAT, &d) == -1 && errno == EINVAL, "disparait");
    VERIFIE(shmdt(a) == -1 && errno == EINVAL, "deja-detache");

    int n = shmget(CLE, 4096, IPC_CREAT | IPC_EXCL | 0600);
    VERIFIE(n >= 0 && shmget(CLE, 4096, 0) == n && shmget(CLE, 4096, IPC_CREAT | IPC_EXCL) == -1 && errno == EEXIST, "cle");
    VERIFIE(shmget(CLE, 1 << 20, 0) == -1 && errno == EINVAL, "trop-grand");
    shmctl(n, IPC_RMID, 0);
    VERIFIE(shmget(CLE, 4096, 0) == -1 && errno == ENOENT, "cle-liberee");

    /* 400 Mio de segments abandonnes par des processus morts ne restent pas. */
    int reste = 0, tard = 0;
    for (int i = 0; i < 400 && !reste; i++) {
        int t = shmget(IPC_PRIVATE, 1 << 20, IPC_CREAT | 0600);
        if (t < 0) { reste = 1; break; }
        if (!fork()) { char *c = shmat(t, 0, 0); shmctl(t, IPC_RMID, 0); c[0] = 1; _exit(0); }
        wait(&st);
        /* Linux rend la memoire avant `wait` ; ici, juste apres. */
        for (int k = 0; (reste = shmctl(t, IPC_STAT, &d) == 0) && k < 100; k++, tard++) usleep(1000);
    }
    printf("  segments rendus en retard : %d ms au total\n", tard);
    VERIFIE(!reste, "rendus-a-la-mort");

    struct sockaddr_un u = { .sun_family = AF_UNIX, .sun_path = "\0bo-shm-probe" };
    int e = socket(AF_UNIX, SOCK_STREAM, 0);
    bind(e, (void *)&u, sizeof u); listen(e, 1);
    pid_t p = fork();
    if (!p) { int s = socket(AF_UNIX, SOCK_STREAM, 0); connect(s, (void *)&u, sizeof u); char o; _exit(read(s, &o, 1) != 1); }
    int s = accept(e, 0, 0);
    struct ucred qui = { -1, -1, -1 };
    socklen_t l = sizeof qui;
    VERIFIE(!getsockopt(s, SOL_SOCKET, SO_PEERCRED, &qui, &l) && l == sizeof qui && qui.pid == p && qui.uid == geteuid(), "identite-du-pair");
    if (write(s, "x", 1) != 1) fautes++;
    wait(&st);
    printf(fautes ? "SYSV_SHM_PROBE_ECHEC fautes=%d\n" : "SHM_PROBE_OK\n", fautes);
    return fautes != 0;
}
