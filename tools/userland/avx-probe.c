/* BOUCHAUD_AVX_V1 : AVX2 est-il offert aux programmes, et les registres YMM
 * d'un fil survivent-ils aux changements de fil ? Chaque fil charge dans les
 * 16 registres un motif qui n'appartient qu'a lui, tourne assez longtemps pour
 * etre preempte, rend parfois la main, puis relit ses 512 octets. */
#include <cpuid.h>
#include <pthread.h>
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define FILS 32
#define TOURS 400

static int erreurs;

__attribute__((target("avx2"))) static void *fil(void *arg)
{
    uint64_t moi = (uintptr_t)arg + 1;
    uint8_t attendu[512] __attribute__((aligned(32)));
    uint8_t relu[512] __attribute__((aligned(32)));
    for (int t = 0; t < TOURS; t++) {
        for (int i = 0; i < 64; i++) {
            uint64_t v = (moi << 48) ^ ((uint64_t)t << 24) ^ (uint64_t)i * 0x9E3779B9u;
            memcpy(attendu + 8 * i, &v, 8);
        }
        long boucle = 200000;
        __asm__ volatile(
            "vmovdqa 0(%1), %%ymm0\n vmovdqa 32(%1), %%ymm1\n vmovdqa 64(%1), %%ymm2\n vmovdqa 96(%1), %%ymm3\n"
            "vmovdqa 128(%1), %%ymm4\n vmovdqa 160(%1), %%ymm5\n vmovdqa 192(%1), %%ymm6\n vmovdqa 224(%1), %%ymm7\n"
            "vmovdqa 256(%1), %%ymm8\n vmovdqa 288(%1), %%ymm9\n vmovdqa 320(%1), %%ymm10\n vmovdqa 352(%1), %%ymm11\n"
            "vmovdqa 384(%1), %%ymm12\n vmovdqa 416(%1), %%ymm13\n vmovdqa 448(%1), %%ymm14\n vmovdqa 480(%1), %%ymm15\n"
            "1: dec %0\n jnz 1b\n"
            "vmovdqa %%ymm0, 0(%2)\n vmovdqa %%ymm1, 32(%2)\n vmovdqa %%ymm2, 64(%2)\n vmovdqa %%ymm3, 96(%2)\n"
            "vmovdqa %%ymm4, 128(%2)\n vmovdqa %%ymm5, 160(%2)\n vmovdqa %%ymm6, 192(%2)\n vmovdqa %%ymm7, 224(%2)\n"
            "vmovdqa %%ymm8, 256(%2)\n vmovdqa %%ymm9, 288(%2)\n vmovdqa %%ymm10, 320(%2)\n vmovdqa %%ymm11, 352(%2)\n"
            "vmovdqa %%ymm12, 384(%2)\n vmovdqa %%ymm13, 416(%2)\n vmovdqa %%ymm14, 448(%2)\n vmovdqa %%ymm15, 480(%2)\n"
            "vzeroupper\n"
            : "+r"(boucle)
            : "r"(attendu), "r"(relu)
            : "memory", "xmm0", "xmm1", "xmm2", "xmm3", "xmm4", "xmm5", "xmm6", "xmm7", "xmm8",
              "xmm9", "xmm10", "xmm11", "xmm12", "xmm13", "xmm14", "xmm15", "cc");
        if (memcmp(attendu, relu, sizeof relu) != 0)
            __atomic_add_fetch(&erreurs, 1, __ATOMIC_RELAXED);
        if ((t & 7) == 0)
            sched_yield();
    }
    return 0;
}

int main(void)
{
    unsigned a, b, c, d;
    __get_cpuid(1, &a, &b, &c, &d);
    int osxsave = (c >> 27) & 1;
    __builtin_cpu_init();
    int avx2 = __builtin_cpu_supports("avx2");
    printf("AVX_PROBE osxsave=%d avx2=%d\n", osxsave, avx2);
    if (!osxsave || !avx2) {
        printf("AVX_PROBE_ABSENT\n");
        return 1;
    }
    pthread_t f[FILS];
    for (int i = 0; i < FILS; i++)
        if (pthread_create(&f[i], 0, fil, (void *)(uintptr_t)i))
            return 2;
    for (int i = 0; i < FILS; i++)
        pthread_join(f[i], 0);
    printf("AVX_PROBE_%s fils=%d tours=%d erreurs=%d\n", erreurs ? "KO" : "OK", FILS, TOURS, erreurs);
    return erreurs != 0;
}
