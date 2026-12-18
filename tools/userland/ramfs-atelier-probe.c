/* Le clone, les index JetBrains et Cargo depassent ensemble 16 384 inodes.
 * Cette sonde s'execute uniquement sur le disque jetable du banc. */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/statvfs.h>
#include <unistd.h>

#define CHECK(x) do { if (!(x)) { printf("RAMFS_ATELIER_ECHEC ligne=%d errno=%d\n", __LINE__, errno); return 1; } } while (0)
enum { DOSSIERS = 132, FICHIERS = 128 };

int main(void)
{
    char chemin[64];
    struct statvfs avant, plein, fin;
    struct stat a, b, s;
    CHECK(statvfs("/", &avant) == 0);
    CHECK(mkdir("/tmp/ramfs-atelier", 0700) == 0);
    CHECK(chdir("/tmp/ramfs-atelier") == 0);
    for (int d = 0; d < DOSSIERS; ++d) {
        snprintf(chemin, sizeof chemin, "%d", d);
        CHECK(mkdir(chemin, 0700) == 0);
        for (int i = 0; i < FICHIERS; ++i) {
            snprintf(chemin, sizeof chemin, "%d/%d", d, i);
            int fd = open(chemin, O_CREAT | O_EXCL | O_RDWR, 0600);
            CHECK(fd >= 0 && close(fd) == 0);
        }
    }
    CHECK(statvfs("/", &plein) == 0);
    CHECK(avant.f_ffree - plein.f_ffree == 1 + DOSSIERS * (1 + FICHIERS));
    CHECK(stat("0/0", &a) == 0 && stat("131/127", &b) == 0);
    CHECK(syscall(SYS_renameat2, AT_FDCWD, "0/0", AT_FDCWD, "131/127", 2) == 0);
    CHECK(stat("0/0", &s) == 0 && s.st_ino == b.st_ino);
    CHECK(stat("131/127", &s) == 0 && s.st_ino == a.st_ino);
    CHECK(rename("0/0", "1/0") == 0);
    CHECK(rename("1/0", "0/bis") == 0);
    int fd = open("1/bis", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && close(fd) == 0);
    CHECK(stat("0/bis", &s) == 0 && s.st_ino == b.st_ino);
    /* readdir doit poursuivre apres suppression des entrees deja lues. */
    for (int d = 0; d < DOSSIERS; ++d) {
        snprintf(chemin, sizeof chemin, "%d", d);
        DIR *dir = opendir(chemin);
        CHECK(dir != NULL);
        int n = 0;
        struct dirent *e;
        while ((e = readdir(dir))) {
            if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
            CHECK(unlinkat(dirfd(dir), e->d_name, 0) == 0);
            ++n;
        }
        CHECK(n == FICHIERS && closedir(dir) == 0);
        CHECK(rmdir(chemin) == 0);
    }
    CHECK(chdir("/") == 0 && rmdir("/tmp/ramfs-atelier") == 0);
    CHECK(statvfs("/", &fin) == 0 && avant.f_ffree == fin.f_ffree);
    puts("RAMFS_ATELIER_OK");
    return 0;
}
