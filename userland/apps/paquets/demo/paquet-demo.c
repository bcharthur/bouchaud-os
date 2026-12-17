/* Application de DEMONSTRATION de la bibliotheque (BOUCHAUD_PAQUETS_V1) :
 * un vrai programme ring 3 natif, livre dans un paquet signe, lance depuis
 * /persist/apps/paquet-demo/bin/paquet-demo apres installation. */
#include "bouchaud/sdk.h"

int bo_main(const struct bo_start *start) {
    (void)start;
    bo_say("PAQUET_DEMO_OK\n");
    return 0;
}
