#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>

#define CHECK(x) do { if (!(x)) { printf("MSYNC_ECHEC ligne=%d errno=%d\n", __LINE__, errno); return 1; } } while (0)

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
    puts("MSYNC_PLAGE_OK");
    return 0;
}
