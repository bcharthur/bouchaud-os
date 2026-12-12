/* Le verrou de repertoire de RustRover relit le nom local juste apres bind.
 * Comparer les octets et la longueur, y compris si le tampon est tronque. */
#include <assert.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

static void verifie(int fd, const struct sockaddr_un *attendu, socklen_t taille)
{
    const socklen_t limites[] = {0, 1, 2, 4, taille, sizeof(*attendu)};
    for (size_t i = 0; i < sizeof limites / sizeof limites[0]; i++) {
        struct sockaddr_un lu;
        memset(&lu, 0xa5, sizeof lu);
        socklen_t n = limites[i];
        assert(getsockname(fd, (struct sockaddr *)&lu, &n) == 0);
        assert(n == taille);
        size_t copie = n < limites[i] ? n : limites[i];
        assert(memcmp(&lu, attendu, copie) == 0);
        for (size_t j = copie; j < sizeof lu; j++)
            assert(((unsigned char *)&lu)[j] == 0xa5);
    }
}

int main(void)
{
    struct sockaddr_un a = {.sun_family = AF_UNIX};
    const socklen_t base = offsetof(struct sockaddr_un, sun_path);
    for (int abstrait = 0; abstrait < 2; abstrait++) {
        int fd = socket(AF_UNIX, SOCK_STREAM, 0);
        assert(fd >= 0);
        verifie(fd, &a, base);
        int n = snprintf(a.sun_path, sizeof a.sun_path, "/tmp/rr-%ld.sock", (long)getpid());
        assert(n > 5 && (size_t)n < sizeof a.sun_path);
        if (abstrait) a.sun_path[0] = a.sun_path[3] = 0;
        assert(bind(fd, (struct sockaddr *)&a, base + n) == 0);
        assert(listen(fd, 1) == 0);
        verifie(fd, &a, base + n + !abstrait);
        close(fd);
        if (!abstrait) unlink(a.sun_path);
    }
    puts("UNIX_GETSOCKNAME_OK");
    return 0;
}
