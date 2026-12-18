/* Le déballage des .crate utilise futimens. Vérifier aussi le chemin
 * relatif au dossier et l'absence de mutation après une erreur. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

#define CHECK(test) do { if (!(test)) { printf("UTIMENS_ECHEC ligne=%d errno=%d\n", __LINE__, errno); return 1; } } while (0)

int main(void)
{
    struct stat s;
    struct timespec dates[2] = {{12345, 99}, {56789, 123456789}};
    int dir = open("/tmp", O_RDONLY | O_DIRECTORY);
    CHECK(dir >= 0);
    int fd = openat(dir, "utimens-probe", O_RDWR | O_CREAT | O_EXCL, 0600);
    CHECK(fd >= 0);
    CHECK(futimens(fd, dates) == 0);
    CHECK(fstat(fd, &s) == 0 && s.st_atim.tv_sec == 12345 && s.st_atim.tv_nsec == 99);
    CHECK(s.st_mtim.tv_sec == 56789 && s.st_mtim.tv_nsec == 123456789);
    dates[0].tv_nsec = UTIME_OMIT;
    dates[1].tv_sec = 70000;
    CHECK(utimensat(dir, "utimens-probe", dates, AT_SYMLINK_NOFOLLOW) == 0);
    dates[0].tv_sec = 1;
    dates[0].tv_nsec = 2;
    dates[1].tv_nsec = 1000000000;
    CHECK(futimens(fd, dates) == -1 && errno == EINVAL);
    CHECK(stat("/tmp/utimens-probe", &s) == 0 && s.st_atim.tv_sec == 12345);
    CHECK(s.st_mtim.tv_sec == 70000 && s.st_mtim.tv_nsec == 123456789);
    CHECK(futimens(fd, NULL) == 0 && fstat(fd, &s) == 0 && s.st_mtim.tv_sec > 70000);
    CHECK(close(fd) == 0 && close(dir) == 0);
    CHECK(unlink("/tmp/utimens-probe") == 0);
    puts("UTIMENS_CARGO_OK");
    return 0;
}
