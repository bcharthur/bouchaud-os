// SIGSEGV synchrone puis reprise exacte d'une instruction de code JIT.
// Les registres volatils restent vivants ici, contrairement a un appel C.
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <ucontext.h>
#include <unistd.h>

extern void faute(void);
extern char reprise[];
extern char invalide[], suite[];
static volatile sig_atomic_t ill;
static volatile sig_atomic_t livre;
static volatile unsigned long rcx_lu, r11_lu, xmm_lu;

__asm__(
    ".text\n"
    ".global faute\n"
    "faute:\n"
    "mov $0x1234, %ecx\n"
    "mov $0x5678, %r11d\n"
    "movq %rcx, %xmm0\n"
    "xor %eax, %eax\n"
    "mov (%rax), %eax\n"
    ".global reprise\n"
    "reprise:\n"
    "mov %rcx, rcx_lu(%rip)\n"
    "mov %r11, r11_lu(%rip)\n"
    "movq %xmm0, xmm_lu(%rip)\n"
    ".global invalide\n"
    "invalide: ud2\n"
    ".global suite\n"
    "suite:\n"
    "ret\n");

static void handler(int sig, siginfo_t *info, void *ctx) {
    ucontext_t *uc = ctx;
    if (sig == SIGILL) {
        if (ill || !livre || info->si_code != ILL_ILLOPN || info->si_addr != invalide ||
            uc->uc_mcontext.gregs[REG_RIP] != (greg_t)invalide)
            _exit(4);
        ill = 1;
        uc->uc_mcontext.gregs[REG_RIP] = (greg_t)suite;
        return;
    }
    if (sig != SIGSEGV || info->si_addr || info->si_code != SEGV_MAPERR || livre)
        _exit(2);
    livre = 1;
    uc->uc_mcontext.gregs[REG_RIP] = (greg_t)reprise;
    __asm__ volatile ("pxor %%xmm0, %%xmm0" ::: "xmm0");
}

int main(void) {
    struct sigaction action = {.sa_sigaction = handler, .sa_flags = SA_SIGINFO};
    sigemptyset(&action.sa_mask);
    if (sigaction(SIGSEGV, &action, NULL) || sigaction(SIGILL, &action, NULL)) return 3;
    faute();
    printf("CONTEXTE_SIGNAL livre=%d rcx=%lx r11=%lx xmm=%lx\n",
           livre, rcx_lu, r11_lu, xmm_lu);
    printf("CONTEXTE_SIGILL livre=%d\n", ill);
    return !(ill && livre && rcx_lu == 0x1234 && r11_lu == 0x5678 && xmm_lu == 0x1234);
}
