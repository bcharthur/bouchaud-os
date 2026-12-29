#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

#define CHECK(x) do { if (!(x)) { printf("MSYNC_ECHEC ligne=%d errno=%d\n", __LINE__, errno); return 1; } } while (0)

static double cent(char *p, size_t n, int mode) {
    struct timespec a, b;
    clock_gettime(CLOCK_MONOTONIC, &a);
    for (int i = 0; i < 100; ++i) if (msync(p, n, mode)) return -1;
    clock_gettime(CLOCK_MONOTONIC, &b);
    return (b.tv_sec - a.tv_sec) * 1e3 + (b.tv_nsec - a.tv_nsec) / 1e6;
}

/* L'ecran de Xvfb : 8 Mio projetes, MS_ASYNC a chaque tour de boucle. */
static int ecran(void) {
    const size_t n = 8 << 20;
    int f = open("/tmp/msync-ecran", O_RDWR | O_CREAT | O_TRUNC, 0600);
    CHECK(f >= 0 && ftruncate(f, n) == 0);
    char *p = mmap(NULL, n, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0), c;
    CHECK(p != MAP_FAILED);
    for (size_t i = 0; i < n; i += 4096) p[i] = 1;
    double attendu = cent(p, n, MS_SYNC), differe = cent(p, n, MS_ASYNC);
    p[5 << 20] = 'z';
    CHECK(msync(p, n, MS_ASYNC) == 0);
    CHECK(pread(f, &c, 1, 5 << 20) == 1 && c == 'z');
    printf("MSYNC_ECRAN cent_sync_ms=%.1f cent_async_ms=%.1f\n", attendu, differe);
    CHECK(attendu >= 0 && differe >= 0 && differe < 5 + attendu / 10);
    CHECK(munmap(p, n) == 0 && close(f) == 0 && unlink("/tmp/msync-ecran") == 0);
    return 0;
}

int main(void) {
    const size_t page = 4096;
    char *p = mmap(NULL, 3 * page, PROT_NONE, MAP_ANONYMOUS | MAP_PRIVATE, -1, 0);
    CHECK(p != MAP_FAILED);
    int f[2];
    for (int i = 0; i < 2; ++i) {
        f[i] = memfd_create("msync", 0);
        CHECK(f[i] >= 0 && ftruncate(f[i], page) == 0);
        CHECK(mmap(p + i * page, page, PROT_READ | PROT_WRITE,
                   MAP_SHARED | MAP_FIXED, f[i], 0) == p + i * page);
        p[i * page] = 'a' + i;
    }
    CHECK(msync(p, page + 1, MS_SYNC) == 0);
    for (int i = 0; i < 2; ++i) {
        char c;
        CHECK(pread(f[i], &c, 1, 0) == 1 && c == 'a' + i);
        close(f[i]);
    }
    CHECK(msync(p + 1, page, MS_SYNC) == -1 && errno == EINVAL);
    CHECK(msync(p, page, MS_SYNC | MS_ASYNC) == -1 && errno == EINVAL);
    CHECK(msync(p, page, 8) == -1 && errno == EINVAL);
    CHECK(munmap(p + page, page) == 0);
    CHECK(msync(p, 3 * page, MS_SYNC) == -1 && errno == ENOMEM);
    CHECK(msync(p, 0, MS_SYNC) == 0);
    CHECK(munmap(p, 3 * page) == 0);
    if (ecran()) return 1;
    puts("MSYNC_PLAGE_OK");
    return 0;
}
