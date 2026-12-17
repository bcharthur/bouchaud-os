#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

#define CHECK(x) do { if (!(x)) { printf("BOUCLE_ECHEC ligne=%d errno=%d\n", __LINE__, errno); return 1; } } while (0)
int main(void)
{
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK) };
    socklen_t len = sizeof a;
    int srv = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    CHECK(srv >= 0 && !bind(srv, (void *)&a, len) && !listen(srv, 2));
    CHECK(!getsockname(srv, (void *)&a, &len) && len == sizeof a && a.sin_port);
    CHECK(ntohl(a.sin_addr.s_addr) == INADDR_LOOPBACK);
    CHECK(accept(srv, NULL, NULL) < 0 && errno == EAGAIN);
    int cl = socket(AF_INET, SOCK_STREAM, 0);
    int autre = socket(AF_INET, SOCK_STREAM, 0);
    CHECK(bind(autre, (void *)&a, len) == -1 && errno == EADDRINUSE);
    CHECK(!connect(cl, (void *)&a, len));
    struct pollfd p = { .fd = srv, .events = POLLIN };
    CHECK(poll(&p, 1, 200) == 1 && (p.revents & POLLIN));
    struct sockaddr_in pair, local;
    int fd = accept4(srv, (void *)&pair, &len, SOCK_CLOEXEC);
    CHECK(fd >= 0 && len == sizeof pair && pair.sin_family == AF_INET);
    CHECK(!getsockname(cl, (void *)&local, &len) && !memcmp(&local, &pair, len));
    CHECK(!getpeername(cl, (void *)&pair, &len) && !memcmp(&a, &pair, len));
    CHECK(!getsockname(fd, (void *)&local, &len) && !memcmp(&a, &local, len));
    CHECK(send(cl, "ping", 4, 0) == 4);
    char b[5] = {0};
    CHECK(read(fd, b, 4) == 4 && !strcmp(b, "ping"));
    CHECK(write(fd, "pong", 4) == 4 && recv(cl, b, 4, 0) == 4 && !strcmp(b, "pong"));
    close(cl); close(fd); close(srv);
    CHECK(bind(autre, (void *)&a, len) == 0 && listen(autre, 8) == 0);
    close(autre);
    a.sin_addr.s_addr = htonl(INADDR_ANY);
    srv = socket(AF_INET, SOCK_STREAM, 0);
    CHECK(!bind(srv, (void *)&a, len) && listen(srv, 1) < 0);
    close(srv);
    puts("BOUCLE_LOCALE_OK");
    return 0;
}
