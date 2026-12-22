#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>

/* Deux demarrages du meme disque. La sonde reste vivante et garde la
 * projection ouverte pour ne pas tester la synchronisation de sortie. */
int main(void) {
    int fd = open("/persist/msync-test", O_RDWR | O_CREAT | O_EXCL, 0600);
    if (fd < 0) {
        char c = 0;
        fd = open("/persist/msync-test", O_RDONLY);
        if (fd < 0 || read(fd, &c, 1) != 1 || c != 'B') {
            puts("MSYNC_DURABLE_ECHEC");
            return 1;
        }
        puts("MSYNC_DURABLE_RELU");
        return 0;
    }
    if (ftruncate(fd, 4096) || write(fd, "A", 1) != 1 || fsync(fd)) return 2;
    char *p = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (p == MAP_FAILED || p[0] != 'A') return 3;
    p[0] = 'B';
#if defined(TEST_FSYNC)
    if (fsync(fd)) return 4;
#elif defined(TEST_FDATASYNC)
    if (fdatasync(fd)) return 4;
#else
    if (msync(p, 4096, MS_SYNC)) return 4;
#endif
    puts("MSYNC_DURABLE_ACQUITTE");
    fflush(stdout);
    sleep(60);
    return 5;
}
