#define _GNU_SOURCE
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

static void verifie(int fd, const char *attendu)
{
    size_t n = strlen(attendu);
    while (n) {
        struct pollfd f = {fd, POLLIN, 0};
        assert(poll(&f, 1, 2000) == 1 && (f.revents & POLLIN));
        char buf[64];
        ssize_t lus = read(fd, buf, n < sizeof buf ? n : sizeof buf);
        assert(lus > 0 && !memcmp(buf, attendu, lus));
        n -= lus;
        attendu += lus;
    }
}

int main(void)
{
    int m = posix_openpt(O_RDWR | O_NOCTTY | O_NONBLOCK);
    assert(m >= 0);
    char path[128];
    assert(!ptsname_r(m, path, sizeof path));
    assert(open(path, O_RDWR | O_NOCTTY) < 0);
    assert(!grantpt(m) && !unlockpt(m));
    int s = open(path, O_RDWR | O_NOCTTY);
    assert(s >= 0 && isatty(s));
    struct winsize taille = {.ws_row=38, .ws_col=126}, lu;
    assert(!ioctl(m, TIOCSWINSZ, &taille));
    assert(!ioctl(s, TIOCGWINSZ, &lu) && lu.ws_col==126 && lu.ws_row==38);
    assert(write(m, "abc", 3)==3);
    struct pollfd f = {s, POLLIN, 0};
    assert(!poll(&f, 1, 20));
    assert(write(m, "\r", 1)==1);
    verifie(s,"abc\n");
    verifie(m,"abc\r\n");
    struct termios modes;
    assert(!tcgetattr(s,&modes));
    cfmakeraw(&modes);
    assert(!tcsetattr(s,TCSANOW,&modes));
    assert(!tcgetattr(m,&modes) && !(modes.c_lflag & (ICANON|ECHO)));
    pid_t pid=fork();
    assert(pid>=0);
    if (!pid) {
        close(m);
        assert(dup2(s,0)==0 && dup2(s,1)==1);
        close(s);
        verifie(0, "\033[A");
        assert(write(1,"ok\n",3)==3);
        _exit(0);
    }
    int autre=dup(s);
    close(s);
    assert(write(m,"\033[A",3)==3);
    verifie(m,"ok\n");
    int st;
    assert(waitpid(pid,&st,0)==pid && WIFEXITED(st) && WEXITSTATUS(st)==0);
    char b;
    assert(read(m,&b,1)==-1 && errno==EAGAIN);
    close(autre);
    f=(struct pollfd){m,POLLIN,0};
    assert(poll(&f,1,2000)==1 && (f.revents&POLLHUP));
    assert(read(m,&b,1)==-1 && errno==EIO);
    close(m);
    puts("PTY_INTERACTIF_OK");
}
