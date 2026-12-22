/* Descripteurs passes par SCM_RIGHTS : chacun reste attache a SON envoi.
 * Meme resultat attendu sous Linux et sous Bouchaud OS. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <unistd.h>

static int fautes;
#define VERIFIE(c, nom) do { int ok_ = !!(c); printf("  %s %s\n", ok_ ? "ok" : "ECHEC", nom); fautes += !ok_; } while (0)

static int envoie(int s, const char *t, const int *fd, int n)
{
    union { struct cmsghdr h; char o[CMSG_SPACE(4 * sizeof(int))]; } c = { 0 };
    struct iovec v = { (void *)t, strlen(t) };
    struct msghdr m = { .msg_iov = &v, .msg_iovlen = 1 };
    if (n) {
        m.msg_control = &c; m.msg_controllen = CMSG_SPACE(n * sizeof(int));
        c.h.cmsg_level = SOL_SOCKET; c.h.cmsg_type = SCM_RIGHTS; c.h.cmsg_len = CMSG_LEN(n * sizeof(int));
        memcpy(CMSG_DATA(&c.h), fd, n * sizeof(int));
    }
    return sendmsg(s, &m, 0) == (ssize_t)strlen(t);
}

static int combien, recus[4], coupe;
/* Lit au plus `max` octets avec la place de `place` descripteurs ; vrai si c'est `t` avec `n` descripteurs. */
static int recoit(int s, size_t max, int place, const char *t, int n)
{
    union { struct cmsghdr h; char o[CMSG_SPACE(4 * sizeof(int))]; } c = { 0 };
    char b[64] = { 0 };
    struct iovec v = { b, max };
    struct msghdr m = { .msg_iov = &v, .msg_iovlen = 1, .msg_control = &c, .msg_controllen = place ? CMSG_LEN(place * sizeof(int)) : 0 };
    ssize_t r = recvmsg(s, &m, MSG_DONTWAIT);
    combien = 0; coupe = !!(m.msg_flags & MSG_CTRUNC);
    struct cmsghdr *h = r > 0 ? CMSG_FIRSTHDR(&m) : 0;
    if (h && h->cmsg_type == SCM_RIGHTS) {
        combien = (int)((h->cmsg_len - CMSG_LEN(0)) / sizeof(int));
        memcpy(recus, CMSG_DATA(h), combien * sizeof(int));
    }
    int bon = r == (ssize_t)strlen(t) && !memcmp(b, t, r) && combien == n;
    if (!bon) printf("    lu=%zd <%s> descripteurs=%d errno=%d\n", r, b, combien, r < 0 ? errno : 0);
    return bon;
}
static void ferme(void) { for (int i = 0; i < combien; i++) close(recus[i]); }

int main(void)
{
    int s[2], a[2], b[2]; char o[16];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, s) || pipe(a) || pipe(b)) return 1;
    int deux[2] = { a[1], b[1] };
    /* Le dialogue de Wine : deux envois, un descripteur chacun, lus ensuite. */
    envoie(s[0], "premier.", &a[1], 1); envoie(s[0], "second..", &b[1], 1);
    VERIFIE(recoit(s[1], 8, 4, "premier.", 1) && write(recus[0], "A", 1) == 1 && read(a[0], o, 1) == 1 && o[0] == 'A', "premier-envoi"); ferme();
    VERIFIE(recoit(s[1], 8, 4, "second..", 1) && write(recus[0], "B", 1) == 1 && read(b[0], o, 1) == 1 && o[0] == 'B', "second-envoi"); ferme();
    envoie(s[0], "un", &a[1], 1); envoie(s[0], "deux", &b[1], 1);
    VERIFIE(recoit(s[1], 60, 4, "un", 1), "grand-tampon-s-arrete"); ferme();
    VERIFIE(recoit(s[1], 60, 4, "deux", 1), "puis-le-suivant"); ferme();
    envoie(s[0], "nu", 0, 0); envoie(s[0], "avec", &a[1], 1); envoie(s[0], "apres", 0, 0);
    VERIFIE(recoit(s[1], 60, 4, "nuavec", 1), "octets-nus-avant"); ferme();
    VERIFIE(recoit(s[1], 60, 4, "apres", 0), "octets-nus-apres");
    envoie(s[0], "morceaux", &a[1], 1); envoie(s[0], "!", 0, 0);
    VERIFIE(recoit(s[1], 3, 4, "mor", 1), "debut-d-un-envoi"); ferme();
    VERIFIE(recoit(s[1], 60, 4, "ceaux!", 0), "sa-fin-sans-descripteur");
    envoie(s[0], "paire", deux, 2);
    VERIFIE(recoit(s[1], 60, 4, "paire", 2) && !coupe, "deux-dans-un-envoi"); ferme();
    /* Sans place pour eux, ou lus par `read`, ils se ferment vraiment. */
    int p[2]; if (pipe(p)) return 1;
    envoie(s[0], "perdu", &p[1], 1); close(p[1]);
    VERIFIE(recoit(s[1], 60, 0, "perdu", 0) && coupe && read(p[0], o, 1) == 0, "sans-place-ferme"); close(p[0]);
    if (pipe(p)) return 1;
    envoie(s[0], "lu", &p[1], 1); close(p[1]); envoie(s[0], "suite", 0, 0);
    VERIFIE(read(s[1], o, 16) == 2 && read(p[0], o, 1) == 0, "read-ferme");
    VERIFIE(read(s[1], o, 16) == 5, "read-suivant");
    printf(fautes ? "DROITS_PROBE_ECHEC fautes=%d\n" : "DROITS_PROBE_OK\n", fautes);
    return fautes != 0;
}
