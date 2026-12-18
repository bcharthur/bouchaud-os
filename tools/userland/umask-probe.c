/* Le terminal de RustRover descend de Java. Le masque doit traverser
 * fork et exec, sans filtrer les permissions délibérées de chmod. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#define CHECK(test) do { if (!(test)) { printf("UMASK_ECHEC ligne=%d\n", __LINE__); return 1; } } while (0)

int main(int argc, char **argv)
{
    struct stat s;
    if (argc == 2) {
        CHECK(umask(0027) == 0027);
        CHECK(mkdir("/tmp/atelier", 0777) == 0);
        CHECK(stat("/tmp/atelier", &s) == 0 && (s.st_mode & 0777) == 0750);
        int fd = open("/tmp/atelier/binaire", O_CREAT | O_EXCL | O_RDWR, 0666);
        CHECK(fd >= 0);
        CHECK(fstat(fd, &s) == 0 && (s.st_mode & 0777) == 0640);
        CHECK(fchmod(fd, 0755) == 0 && close(fd) == 0);
        CHECK(umask(0077) == 0027);
        fd = open("/tmp/atelier/binaire", O_CREAT | O_RDWR, 0600);
        CHECK(fd >= 0 && fstat(fd, &s) == 0 && (s.st_mode & 0777) == 0755);
        CHECK(close(fd) == 0);
        return 0;
    }
    CHECK(umask(07027) == 0022);
    pid_t pid = fork();
    CHECK(pid >= 0);
    if (!pid) {
        execl("/umask-probe", argv[0], "enfant", (char *)NULL);
        _exit(2);
    }
    int status;
    CHECK(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 0);
    CHECK(umask(0022) == 0027);
    CHECK(unlink("/tmp/atelier/binaire") == 0 && rmdir("/tmp/atelier") == 0);
    puts("UMASK_CARGO_OK");
    return 0;
}
