/* Un état multisection non aligné. Chaque redémarrage vérifie tous les octets. */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#define CHEMIN "/persist/barrieres-temoin"
static unsigned char contenu[8197], attendu[sizeof(contenu)];

static void construit(int nouveau)
{
    for (size_t i = 0; i < sizeof(attendu); i++)
        attendu[i] = (unsigned char)(i * 37 + nouveau);
    const char *marques[] = { "BOUCHAUD-BARRIERE-BASE-V1", "BOUCHAUD-BARRIERE-NEUVE-V1", "BOUCHAUD-BARRIERE-REPRISE-V2" };
    const char *marque = marques[nouveau];
    memcpy(attendu, marque, strlen(marque));
}

static int essai(void)
{
    int fd = open(CHEMIN, O_RDWR);
    int neuf = fd == -1 && errno == ENOENT;
    if (neuf)
        fd = open(CHEMIN, O_CREAT | O_EXCL | O_RDWR, 0600);
    if (fd < 0)
        return 1;
    if (!neuf) {
        char surplus;
        if (read(fd, contenu, sizeof(contenu)) != sizeof(contenu) || read(fd, &surplus, 1) != 0)
            return 2;
        int version = 0;
        construit(0);
        if (memcmp(contenu, attendu, sizeof(contenu))) {
            version = 1;
            construit(1);
            if (memcmp(contenu, attendu, sizeof(contenu))) {
                version = 2;
                construit(2);
                if (memcmp(contenu, attendu, sizeof(contenu)))
                    return 3;
            }
        }
        printf("BARRIERE_RELUE version=%d octets=%zu\n", version, sizeof(contenu));
        if (version)
            return 0;
    }
    construit(!neuf);
    if (pwrite(fd, attendu, sizeof(attendu), 0) != sizeof(attendu))
        return 4;
    errno = 0;
    int rc = fsync(fd);
    int err = errno;
    printf("BARRIERE_FSYNC version=%d rc=%d errno=%d\n", !neuf, rc, err);
    if (!neuf && rc == -1 && err == EIO) {
        // L'hôte peut restaurer le disque après avoir lu le refus.
        // Une troisième version distingue les deux commits au redémarrage.
        sleep(2);
        construit(2);
        if (pwrite(fd, attendu, sizeof(attendu), 0) != sizeof(attendu))
            return 5;
        errno = 0;
        rc = fsync(fd);
        err = errno;
        printf("BARRIERE_REPRISE rc=%d errno=%d\n", rc, err);
    }
    return 0;
}

int main(void)
{
    setbuf(stdout, NULL);
    int rc = essai();
    if (rc)
        printf("BARRIERE_ECHEC code=%d\n", rc);
    for (;;)
        sleep(60);
}
