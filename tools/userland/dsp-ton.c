/* Un programme qui joue par /dev/dsp, a 44,1 kHz mono : 300 Hz pendant 8 s
 * (tools/ci/banc_son.py). */
#include <fcntl.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/ioctl.h>
#include <unistd.h>

int main(void)
{
    int f = open("/dev/dsp", O_WRONLY), v = 44100, un = 1, bits = 16;
    if (f < 0 || ioctl(f, 0xC0045005, &bits) || ioctl(f, 0xC0045006, &un) || ioctl(f, 0xC0045002, &v)) return 1;
    int16_t t[1470]; /* 10 periodes */
    for (int i = 0; i < 1470; i++) t[i] = (int16_t)(8000 * sin(i * 2 * M_PI / 147));
    for (int n = 0; n < 240; n++)
        for (size_t fait = 0; fait < sizeof t;) {
            ssize_t e = write(f, (char *)t + fait, sizeof t - fait);
            if (e < 0) return 2;
            fait += (size_t)e;
        }
    return 0;
}
