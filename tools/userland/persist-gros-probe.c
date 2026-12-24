/* Sans zone disque, /persist vit en memoire et accepte un gros fichier : fsync
 * n'a rien a ecrire. Avant, le noyau copiait quand meme tout /persist, d'un
 * bloc par fichier, et paniquait (138 280 960 octets, installation de Wine). */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <unistd.h>

#define TAILLE (140L << 20)
static unsigned char bloc[1 << 20], relu[1 << 20];

static void motif(long i) { memset(bloc, (int)(i * 7 + 1), sizeof bloc); }

/* La taille d'un sendmsg vient du programme : elle se refuse, sans panique. */
static void message(void)
{
    enum { MORCEAU = 69140480 };
    int s[2];
    char *m = malloc(MORCEAU);
    if (!m || socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, s)) { perror("message"); return; }
    memset(m, 1, MORCEAU);
    struct iovec v[2] = { { m, MORCEAU }, { m, MORCEAU } };
    struct msghdr h = { .msg_iov = v, .msg_iovlen = 2 };
    errno = 0;
    long n = sendmsg(s[0], &h, 0);
    printf("SENDMSG_GROS n=%ld errno=%d\n", n, errno);
    free(m);
}

int main(void)
{
    message();
    int fd = open("/persist/gros", O_CREAT | O_TRUNC | O_RDWR, 0600);
    if (fd < 0) return perror("creation"), 1;
    for (long i = 0; i < TAILLE >> 20; i++) {
        motif(i);
        if (write(fd, bloc, sizeof bloc) != sizeof bloc) return perror("ecriture"), 1;
    }
    errno = 0;
    int rc = fsync(fd), err = errno;
    int justes = 0;
    lseek(fd, 0, SEEK_SET);
    for (long i = 0; i < TAILLE >> 20; i++) {
        motif(i);
        justes += read(fd, relu, sizeof relu) == sizeof relu && !memcmp(bloc, relu, sizeof relu);
    }
    close(fd);
    int retire = unlink("/persist/gros");
    fd = open("/persist/petit", O_CREAT | O_TRUNC | O_RDWR, 0600);
    int ecrit = write(fd, "petit", 5) == 5;
    errno = 0;
    int rc2 = fsync(fd), err2 = errno;
    printf("PERSIST_GROS rc=%d errno=%d justes=%d/%ld retire=%d ecrit=%d ensuite=%d errno=%d\n",
           rc, err, justes, TAILLE >> 20, retire, ecrit, rc2, err2);
    return 0;
}
