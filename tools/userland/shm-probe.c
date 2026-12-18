// Memoire partagee : ce sur quoi repose un moteur web multi-processus.
//
// WebKit et Chromium ne rendent pas une page dans un seul processus. Celui qui
// decode une image, celui qui met en page, celui qui compose et celui qui parle
// au reseau sont distincts — c'est ce qui fait qu'un site qui plante n'emporte
// pas le navigateur. Ils se passent leurs tampons **sans les copier** : un
// descripteur anonyme, mappe en `MAP_SHARED` de part et d'autre, et les deux
// processus ecrivent dans les memes pages physiques.
//
// Cette sonde etablit exactement cela, et rien de plus :
//
//   1. `memfd_create` rend un descripteur sans nom dans l'arborescence ;
//   2. `ftruncate` lui donne une taille ;
//   3. `mmap(MAP_SHARED)` le projette ;
//   4. un `fork`, et le fils ecrit dans sa projection ;
//   5. le pere relit la sienne et doit y voir ce que le fils a ecrit.
//
// Si la derniere etape echoue, les deux processus ont chacun leur copie : le
// partage est un mensonge, et aucun moteur multi-processus ne fonctionnera.
//
// `/dev/shm` est verifie au passage : c'est la que `shm_open` cree ses
// segments, et son absence fait echouer toute memoire partagee nommee.

#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/sysinfo.h>
#include <sys/wait.h>
#include <unistd.h>

static int echecs = 0;
static int reussites = 0;

static void verifie(const char *nom, int condition, const char *detail)
{
    if (condition) {
        reussites++;
    } else {
        echecs++;
        printf("  - %s%s%s\n", nom, detail ? " : " : "", detail ? detail : "");
    }
}

#ifndef SYS_memfd_create
#define SYS_memfd_create 319
#endif

static int memfd(const char *nom)
{
    return (int)syscall(SYS_memfd_create, nom, 1 /* MFD_CLOEXEC */);
}

#define TAILLE 8192
static const char TEMOIN[] = "ecrit par le fils, lu par le pere";
static const char PASSE[] = "tampon cree par le fils, projete par le pere";

// Envoie un descripteur sur un socket, facon `SCM_RIGHTS`.
static int envoie_descripteur(int socket, int fd)
{
    char octet = 'x';
    struct iovec iov = { .iov_base = &octet, .iov_len = 1 };
    char place[CMSG_SPACE(sizeof(int))];
    memset(place, 0, sizeof place);

    struct msghdr message;
    memset(&message, 0, sizeof message);
    message.msg_iov = &iov;
    message.msg_iovlen = 1;
    message.msg_control = place;
    message.msg_controllen = sizeof place;

    struct cmsghdr *entete = CMSG_FIRSTHDR(&message);
    entete->cmsg_level = SOL_SOCKET;
    entete->cmsg_type = SCM_RIGHTS;
    entete->cmsg_len = CMSG_LEN(sizeof(int));
    memcpy(CMSG_DATA(entete), &fd, sizeof(int));

    return sendmsg(socket, &message, 0) >= 0 ? 0 : -1;
}

// Recoit un descripteur, ou -1.
static int recoit_descripteur(int socket)
{
    char octet = 0;
    struct iovec iov = { .iov_base = &octet, .iov_len = 1 };
    char place[CMSG_SPACE(sizeof(int))];
    memset(place, 0, sizeof place);

    struct msghdr message;
    memset(&message, 0, sizeof message);
    message.msg_iov = &iov;
    message.msg_iovlen = 1;
    message.msg_control = place;
    message.msg_controllen = sizeof place;

    if (recvmsg(socket, &message, 0) < 0)
        return -1;
    struct cmsghdr *entete = CMSG_FIRSTHDR(&message);
    if (!entete || entete->cmsg_level != SOL_SOCKET
            || entete->cmsg_type != SCM_RIGHTS)
        return -1;
    int recu = -1;
    memcpy(&recu, CMSG_DATA(entete), sizeof(int));
    return recu;
}

// Le fils cree un tampon, y ecrit, et **passe le descripteur** au pere par un
// socket. Le pere le projette et doit y voir l'ecriture : partager de la
// memoire ne sert a rien si l'on ne peut pas confier ce qui la designe.
static void verifie_passage(void)
{
    int paire[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, paire) != 0) {
        verifie("socketpair pour le passage", 0, NULL);
        return;
    }
    verifie("socketpair pour le passage", 1, NULL);

    pid_t enfant = fork();
    if (enfant < 0) {
        verifie("fork pour le passage", 0, NULL);
        return;
    }

    if (enfant == 0) {
        close(paire[0]);
        int tampon = memfd("passe-par-le-fils");
        if (tampon < 0 || ftruncate(tampon, 4096) != 0)
            _exit(2);
        char *zone = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED,
                          tampon, 0);
        if (zone == MAP_FAILED)
            _exit(3);
        strcpy(zone, PASSE);
        munmap(zone, 4096);
        if (envoie_descripteur(paire[1], tampon) != 0)
            _exit(4);
        close(tampon);
        close(paire[1]);
        _exit(0);
    }

    close(paire[1]);
    int recu = recoit_descripteur(paire[0]);
    verifie("un descripteur traverse le socket", recu >= 0, NULL);

    if (recu >= 0) {
        char *zone = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED,
                          recu, 0);
        verifie("le descripteur recu se projette", zone != MAP_FAILED, NULL);
        if (zone != MAP_FAILED) {
            // Le pere n'a jamais ouvert ce tampon : il ne l'a recu que par le
            // socket. S'il y lit ce que le fils a ecrit, le descripteur designe
            // bien la meme memoire.
            verifie("et porte ce que le fils y avait ecrit",
                    strcmp(zone, PASSE) == 0, zone);
            munmap(zone, 4096);
        }
        close(recu);
    }

    int statut = 0;
    waitpid(enfant, &statut, 0);
    verifie("le fils qui a passe le descripteur a fini normalement",
            WIFEXITED(statut) && WEXITSTATUS(statut) == 0, NULL);
    close(paire[0]);
}

// Memoire physique encore libre, en kibioctets.
//
// `sysinfo` interroge l'allocateur de frames en direct — contrairement a
// `/proc/meminfo`, qui n'est qu'un instantane pris au demarrage. C'est la seule
// observation qui puisse distinguer « le descripteur a disparu » de « les pages
// sont revenues », et c'est la seconde qui nous interesse.
static unsigned long libre_kb(void)
{
    struct sysinfo info;
    if (sysinfo(&info) != 0)
        return 0;
    return (unsigned long)(info.freeram / 1024);
}

#define CYCLES 1000
#define PAGES_PAR_CYCLE 8

// Le cycle de vie complet d'une surface partagee, mille fois.
//
// C'est le scenario d'un compositeur qui recree son tampon a chaque
// redimensionnement. Chaque tour alloue huit pages, les projette, y ecrit, les
// relit, puis rend tout. Si le cache de pages ne rendait rien — ce qui etait le
// cas —, mille tours coutent 32 MiB qui ne reviennent jamais, et la centieme
// fenetre redimensionnee tue la machine.
//
// Le test ne se contente pas de verifier que `close` rend 0 : il compare la
// memoire physique libre avant et apres. C'est la seule chose qui prouve que
// les frames sont revenues.
static void verifie_eviction(void)
{
    printf("  cycle de vie : %d creations/destructions de surface\n", CYCLES);

    // Un tour a blanc d'abord : la premiere iteration peut faire grossir des
    // structures du noyau (table de nœuds, vecteur du cache) qui ne
    // retrecissent pas. Les mesurer comme une fuite serait une fausse alerte.
    for (int i = 0; i < 4; i++) {
        int fd = memfd("prechauffage");
        if (fd < 0)
            return;
        if (ftruncate(fd, PAGES_PAR_CYCLE * 4096) != 0) {
            close(fd);
            return;
        }
        char *z = mmap(NULL, PAGES_PAR_CYCLE * 4096, PROT_READ | PROT_WRITE,
                       MAP_SHARED, fd, 0);
        if (z != MAP_FAILED)
            munmap(z, PAGES_PAR_CYCLE * 4096);
        close(fd);
    }

    unsigned long avant = libre_kb();
    verifie("sysinfo rend la memoire libre", avant > 0, NULL);
    if (avant == 0)
        return;

    int rates = 0;
    int perdus = 0;
    for (int tour = 0; tour < CYCLES; tour++) {
        int fd = memfd("surface");
        if (fd < 0) {
            rates++;
            break;
        }
        if (ftruncate(fd, PAGES_PAR_CYCLE * 4096) != 0) {
            rates++;
            close(fd);
            break;
        }
        char *zone = mmap(NULL, PAGES_PAR_CYCLE * 4096, PROT_READ | PROT_WRITE,
                          MAP_SHARED, fd, 0);
        if (zone == MAP_FAILED) {
            rates++;
            close(fd);
            break;
        }
        // Toucher chaque page : sans cela le cache pourrait n'en materialiser
        // aucune, et le test ne prouverait rien.
        for (int page = 0; page < PAGES_PAR_CYCLE; page++)
            zone[page * 4096] = (char)(tour + page);
        for (int page = 0; page < PAGES_PAR_CYCLE; page++) {
            if (zone[page * 4096] != (char)(tour + page))
                perdus++;
        }
        munmap(zone, PAGES_PAR_CYCLE * 4096);
        close(fd);
    }

    verifie("les mille cycles se sont tous ouverts", rates == 0, NULL);
    verifie("chaque page relue porte ce qu'on y a ecrit", perdus == 0, NULL);

    unsigned long apres = libre_kb();
    // Le budget total qui aurait fui sans eviction.
    unsigned long fuite_totale = (unsigned long)CYCLES * PAGES_PAR_CYCLE * 4;
    // On tolere un dixieme de ce budget : le noyau alloue aussi pour ses
    // propres structures, et exiger l'egalite stricte ferait un test instable —
    // ce qui est pire qu'un test absent, parce qu'il apprend a ignorer les
    // echecs.
    unsigned long seuil = fuite_totale / 10;
    unsigned long consomme = apres < avant ? avant - apres : 0;

    char detail[128];
    snprintf(detail, sizeof detail,
             "%lu KiB avant, %lu KiB apres (%lu consommes, budget de fuite %lu)",
             avant, apres, consomme, fuite_totale);
    verifie("la memoire physique revient apres chaque surface",
            consomme < seuil, detail);

    // Et la contre-epreuve : un mappage encore vivant ne doit **pas** etre
    // evince par la fermeture de son descripteur. Liberer la, ce serait
    // corrompre la memoire d'un processus qui travaille.
    int fd = memfd("survivante");
    if (fd >= 0 && ftruncate(fd, 4096) == 0) {
        char *zone = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        if (zone != MAP_FAILED) {
            strcpy(zone, "toujours la");
            close(fd); // le descripteur part, le mappage reste
            verifie("un mappage vivant survit a la fermeture du descripteur",
                    strcmp(zone, "toujours la") == 0, zone);
            munmap(zone, 4096);
        } else {
            close(fd);
        }
    }
}

// BOUCHAUD_MEMFD_CREUX_V1 -- l'echange de LibWasm avec `cranelift-compiler`
// pour un gros module : une zone de plus de 64 Mio dimensionnee par
// `ftruncate`, remplie par projection, relue par le fils en `pread`, puis
// rendue par UN `pwrite` de plus de 64 Mio. `ftruncate` rendait EFBIG.
#define GRAND (80UL * 1024 * 1024)
#define RENDU (68UL * 1024 * 1024)

static void verifie_grand_memfd(void)
{
    unsigned long avant = libre_kb();
    int fd = (int)syscall(SYS_memfd_create, "grand", 0);
    verifie("un memfd de 80 Mio se dimensionne", fd >= 0 && ftruncate(fd, GRAND) == 0, NULL);
    struct stat etat;
    verifie("fstat rend les 80 Mio", fstat(fd, &etat) == 0 && etat.st_size == (off_t)GRAND, NULL);
    unsigned char *zone = mmap(NULL, GRAND, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    verifie("il se projette en entier", zone != MAP_FAILED, NULL);
    if (zone == MAP_FAILED) {
        close(fd);
        return;
    }
    unsigned long reserve = libre_kb();
    verifie("sa memoire n'est pas reservee d'avance",
            avant < reserve || avant - reserve < GRAND / 1024 / 4, NULL);
    zone[5] = 42;
    zone[GRAND - 3] = 43;

    pid_t enfant = fork();
    if (enfant == 0) {
        // A cheval sur deux pages, puis dans un trou jamais touche.
        unsigned char lu[8192];
        if (pread(fd, lu, sizeof lu, 0) != (ssize_t)sizeof lu || lu[5] != 42 || lu[4096] != 0)
            _exit(2);
        if (pread(fd, lu, sizeof lu, GRAND - 100) != 100 || lu[97] != 43 || lu[0] != 0)
            _exit(3);
        if (pread(fd, lu, sizeof lu, GRAND / 2) != (ssize_t)sizeof lu || lu[17] != 0)
            _exit(4);
        unsigned char *sortie = mmap(NULL, RENDU, PROT_READ | PROT_WRITE,
                                     MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (sortie == MAP_FAILED)
            _exit(5);
        for (unsigned long i = 0; i < RENDU; i += 4096)
            sortie[i] = (unsigned char)(i >> 12) | 1;
        if (pwrite(fd, sortie, RENDU, 4096 + 7) != (ssize_t)RENDU)
            _exit(6);
        _exit(0);
    }
    int statut = 0;
    waitpid(enfant, &statut, 0);
    char detail[64];
    snprintf(detail, sizeof detail, "code %d", WIFEXITED(statut) ? WEXITSTATUS(statut) : -1);
    verifie("le fils relit la zone et rend 68 Mio en un pwrite",
            WIFEXITED(statut) && WEXITSTATUS(statut) == 0, detail);
    unsigned long faux = 0;
    for (unsigned long i = 0; i < RENDU; i += 4096)
        faux += zone[4096 + 7 + i] != ((unsigned char)(i >> 12) | 1);
    verifie("le pere voit tout le rendu par sa projection", faux == 0, NULL);
    verifie("et le reste intact", zone[5] == 42 && zone[GRAND - 3] == 43, NULL);

    // Reduire puis agrandir : ce qui a ete coupe se relit a zero.
    unsigned char octet = 9;
    verifie("reduction puis agrandissement",
            ftruncate(fd, 4096) == 0 && pread(fd, &octet, 1, 4096 + 7) == 0
                && ftruncate(fd, GRAND) == 0 && pread(fd, &octet, 1, 4096 + 7) == 1 && octet == 0
                && zone[5] == 42, NULL);
    munmap(zone, GRAND);
    close(fd);
    unsigned long apres = libre_kb();
    snprintf(detail, sizeof detail, "%lu KiB avant, %lu apres", avant, apres);
    verifie("la memoire du grand memfd revient",
            apres >= avant || avant - apres < GRAND / 1024 / 10, detail);
}

// BOUCHAUD_MEMFD_CREUX_SERIALISE_V1 -- deux ecrivains, pere et fils, qui
// ajoutent en `O_APPEND` dans un memfd creux par le meme descripteur. Chaque
// ajout doit prendre sa propre place a la fin logique : aucun bloc ecrase,
// taille finale egale a la somme (garantie de Linux, verifiee sur l'hote).
// La position partagee SANS `O_APPEND` n'est pas testee : Linux ne la
// serialise pas pour un memfd (pas de FMODE_ATOMIC_POS).
#define BLOC 512
#define BLOCS 400
#define CREUX (8UL << 20)

static int compte_blocs(int fd, off_t base, unsigned long total, int *pere, int *fils)
{
    unsigned char b[BLOC];
    *pere = *fils = 0;
    for (unsigned long i = 0; i < total; i++) {
        if (pread(fd, b, BLOC, base + (off_t)(i * BLOC)) != BLOC)
            return 0;
        for (int k = 1; k < BLOC; k++)
            if (b[k] != b[0])
                return 0; // bloc dechire
        if (b[0] == 'P')
            (*pere)++;
        else if (b[0] == 'F')
            (*fils)++;
        else
            return 0; // trou : un ajout en a ecrase un autre
    }
    return 1;
}

static void ecrit_blocs(int fd, unsigned char tag)
{
    unsigned char b[BLOC];
    memset(b, tag, BLOC);
    for (int i = 0; i < BLOCS; i++)
        if (write(fd, b, BLOC) != BLOC)
            _exit(7);
}

static void verifie_memfd_creux_concurrent(void)
{
    int fd = (int)syscall(SYS_memfd_create, "creux-concurrent", 0);
    // Au-dela du seuil de 4 Mio : le memfd est creux (taille logique 8 Mio).
    verifie("memfd creux en O_APPEND", fd >= 0 && ftruncate(fd, CREUX) == 0
            && fcntl(fd, F_SETFL, O_APPEND) == 0, NULL);
    pid_t enfant = fork();
    if (enfant == 0) {
        ecrit_blocs(fd, 'F');
        _exit(0);
    }
    ecrit_blocs(fd, 'P');
    int statut = 0;
    waitpid(enfant, &statut, 0);
    struct stat etat;
    int p = 0, f = 0;
    int ok = WIFEXITED(statut) && WEXITSTATUS(statut) == 0 && fstat(fd, &etat) == 0
        && compte_blocs(fd, (off_t)CREUX, 2 * BLOCS, &p, &f);
    char detail[96];
    snprintf(detail, sizeof detail, "taille %ld, pere %d, fils %d",
             fstat(fd, &etat) == 0 ? (long)etat.st_size : -1L, p, f);
    verifie("ajouts concurrents : chacun a sa place",
            ok && etat.st_size == (off_t)(CREUX + 2 * BLOCS * BLOC) && p == BLOCS && f == BLOCS, detail);
    close(fd);
}

// BOUCHAUD_MEMFD_CREUX_SERIALISE_V1, 2e volet : une troncature concurrente a
// une ecriture. Le pere ajoute des blocs 'P' (O_APPEND), le fils tronque le
// memfd a zero en boucle. Chaque ecriture creuse et chaque troncature font,
// l'une l'allocation et le remplissage de pages, l'autre leur effacement et
// la republication de la taille logique. Sans serialisation, l'effacement
// d'une troncature peut zeroter une page qu'une ecriture remplit au meme
// instant : un bloc de la zone vivante se retrouve DECHIRE (moitie 'P',
// moitie zero). Avec le verrou, un bloc est toujours ENTIER -- tout 'P' (une
// ecriture complete) ou tout zero (un trou laisse par une troncature). Un
// bloc dechire est la preuve de la course. C'est une GARDE : en TCG
// mono-thread, les deux acteurs ne touchent jamais la meme page au meme
// cycle, donc le dechirement ne se reproduit que sous vrai parallelisme
// (KVM, materiel). Le test atteste surtout que le memfd survit a la tempete
// et reste sain ; la correction tient par construction (serialisation, comme
// le i_rwsem de Linux entre truncate et write).
static int bloc_dechire(int fd, off_t taille)
{
    unsigned char b[BLOC];
    for (off_t o = 0; o + BLOC <= taille; o += BLOC) {
        if (pread(fd, b, BLOC, o) != BLOC)
            return -1;
        int p = 0, z = 0;
        for (int k = 0; k < BLOC; k++) {
            if (b[k] == 'P') p++;
            else if (b[k] == 0) z++;
        }
        if (p != 0 && z != 0)
            return 1; // moitie ecrite, moitie effacee : la course
        if (p + z != BLOC)
            return 2; // octet etranger : corruption de page
    }
    return 0;
}

static void verifie_troncature_vs_ecriture(void)
{
    enum { TOURS = 600 };
    int fd = (int)syscall(SYS_memfd_create, "creux-troncature", 0);
    verifie("memfd creux pour la troncature", fd >= 0 && ftruncate(fd, CREUX) == 0
            && ftruncate(fd, 0) == 0 && fcntl(fd, F_SETFL, O_APPEND) == 0, NULL);
    pid_t enfant = fork();
    if (enfant == 0) {
        // Le fils tronque sans relache : il efface puis republie la taille.
        for (int i = 0; i < TOURS; i++) {
            if (ftruncate(fd, 0) != 0) _exit(7);
        }
        _exit(0);
    }
    // Le pere ajoute des blocs pleins de 'P' pendant ce temps.
    unsigned char b[BLOC];
    memset(b, 'P', BLOC);
    for (int i = 0; i < TOURS; i++) {
        if (write(fd, b, BLOC) != BLOC) { /* course avec la troncature : toleree */ }
    }
    int statut = 0;
    waitpid(enfant, &statut, 0);
    struct stat etat;
    int dechire = -2;
    if (fstat(fd, &etat) == 0)
        dechire = bloc_dechire(fd, etat.st_size);
    char detail[96];
    snprintf(detail, sizeof detail, "taille %ld, verdict %d",
             fstat(fd, &etat) == 0 ? (long)etat.st_size : -1L, dechire);
    verifie("troncature vs ecriture : aucun bloc dechire",
            WIFEXITED(statut) && WEXITSTATUS(statut) == 0 && dechire == 0, detail);

    // Le memfd reste utilisable apres la tempete : un cycle complet redonne
    // une zone entierement a zero (une croissance depuis zero expose des trous).
    unsigned char z[BLOC];
    int propre = ftruncate(fd, 0) == 0 && ftruncate(fd, CREUX) == 0
        && pread(fd, z, BLOC, CREUX - BLOC) == BLOC;
    for (int k = 0; propre && k < BLOC; k++)
        if (z[k] != 0) propre = 0;
    verifie("memfd creux sain apres la tempete de troncatures", propre, NULL);
    close(fd);
}

// BOUCHAUD_MEMFD_CREUX_ATOMIQUE_V1 -- (1) un `write` O_APPEND de plus d'une
// tranche de copie du noyau (256 Kio) reste UN bloc contigu : deux ecrivains
// ne s'entrelacent pas. (2) Une troncature ne s'intercale pas dans une
// ecriture creuse volumineuse : un bloc relu apres coup est entier, jamais
// moitie ecrit moitie efface.
#define GRAND_BLOC (640UL * 1024) /* 2,5 tranches */
#define GRANDS_BLOCS 6
static unsigned char tampon_grand[GRAND_BLOC];

static int bloc_uniforme(const unsigned char *b, unsigned long n, unsigned char *octet)
{
    for (unsigned long i = 1; i < n; i++)
        if (b[i] != b[0])
            return 0;
    *octet = b[0];
    return 1;
}

static void ecrit_grands_blocs(int fd, unsigned char tag)
{
    memset(tampon_grand, tag, GRAND_BLOC);
    for (int i = 0; i < GRANDS_BLOCS; i++)
        if (write(fd, tampon_grand, GRAND_BLOC) != (ssize_t)GRAND_BLOC)
            _exit(7);
}

static void verifie_memfd_creux_gros_ajouts(void)
{
    int fd = (int)syscall(SYS_memfd_create, "creux-gros-ajouts", 0);
    verifie("memfd creux pour gros ajouts", fd >= 0 && ftruncate(fd, CREUX) == 0
            && fcntl(fd, F_SETFL, O_APPEND) == 0, NULL);
    pid_t enfant = fork();
    if (enfant == 0) {
        ecrit_grands_blocs(fd, 'F');
        _exit(0);
    }
    ecrit_grands_blocs(fd, 'P');
    int statut = 0;
    waitpid(enfant, &statut, 0);
    int p = 0, f = 0, entiers = 1;
    for (int i = 0; i < 2 * GRANDS_BLOCS; i++) {
        unsigned char octet = 0;
        if (pread(fd, tampon_grand, GRAND_BLOC, (off_t)(CREUX + i * GRAND_BLOC)) != (ssize_t)GRAND_BLOC
            || !bloc_uniforme(tampon_grand, GRAND_BLOC, &octet)) {
            entiers = 0;
            break;
        }
        if (octet == 'P') p++;
        else if (octet == 'F') f++;
        else { entiers = 0; break; }
    }
    struct stat etat;
    char detail[96];
    snprintf(detail, sizeof detail, "pere %d, fils %d, entiers %d", p, f, entiers);
    verifie("gros ajouts concurrents : chacun reste un bloc entier",
            WIFEXITED(statut) && WEXITSTATUS(statut) == 0 && fstat(fd, &etat) == 0
            && etat.st_size == (off_t)(CREUX + 2 * GRANDS_BLOCS * GRAND_BLOC)
            && entiers && p == GRANDS_BLOCS && f == GRANDS_BLOCS, detail);
    close(fd);
}

#define TRONC_BASE (6UL << 20)
#define TRONC_TOURS 40

static void verifie_memfd_creux_troncature(void)
{
    int fd = (int)syscall(SYS_memfd_create, "creux-troncature", 0);
    verifie("memfd creux pour troncatures", fd >= 0 && ftruncate(fd, TRONC_BASE) == 0, NULL);
    pid_t enfant = fork();
    if (enfant == 0) {
        memset(tampon_grand, 'W', GRAND_BLOC);
        for (int i = 0; i < TRONC_TOURS; i++)
            if (pwrite(fd, tampon_grand, GRAND_BLOC, (off_t)TRONC_BASE) != (ssize_t)GRAND_BLOC)
                _exit(7);
        _exit(0);
    }
    int statut = 0;
    for (;;) {
        ftruncate(fd, TRONC_BASE);
        ftruncate(fd, TRONC_BASE + GRAND_BLOC);
        if (waitpid(enfant, &statut, WNOHANG) == enfant)
            break;
    }
    // Une derniere reduction/extension apres la fin de l'ecrivain : tout ce
    // qui est au-dela de TRONC_BASE doit relire a zero.
    int ok = WIFEXITED(statut) && WEXITSTATUS(statut) == 0
        && ftruncate(fd, TRONC_BASE) == 0 && ftruncate(fd, TRONC_BASE + GRAND_BLOC) == 0
        && pread(fd, tampon_grand, GRAND_BLOC, (off_t)TRONC_BASE) == (ssize_t)GRAND_BLOC;
    unsigned char octet = 1;
    verifie("apres troncature, l'au-dela relit a zero (aucune ecriture rendue apres l'effacement)",
            ok && bloc_uniforme(tampon_grand, GRAND_BLOC, &octet) && octet == 0, NULL);
    close(fd);
}

// BOUCHAUD_MEMFD_CREUX_ATOMIQUE_V1 -- un memfd passe de creux a ordinaire par
// `ftruncate(0)`, et redevient creux par un grand `ftruncate`. Une ecriture qui
// attend pendant ce passage ne doit pas reprendre l'ancien mode : elle
// republiait une taille d'un octet par-dessus les 8192 que le pere vient
// d'ecrire, ou laissait des octets que plus aucune taille ne designe.
#define MODE_OCTETS 8192
#define MODE_TOURS 4000

static void verifie_memfd_creux_changement_de_mode(void)
{
    int fd = (int)syscall(SYS_memfd_create, "creux-mode", 0);
    static unsigned char bloc[MODE_OCTETS], lu[MODE_OCTETS];
    memset(bloc, 'B', sizeof bloc);
    pid_t enfant = fork();
    if (enfant == 0) {
        for (;;)
            if (pwrite(fd, "A", 1, 0) != 1)
                _exit(7);
    }
    int tailles = 0, contenus = 0, refus = 0;
    for (int i = 0; i < MODE_TOURS; i++) {
        struct stat etat;
        if (ftruncate(fd, CREUX) != 0 || ftruncate(fd, 0) != 0
            || pwrite(fd, bloc, sizeof bloc, 0) != (ssize_t)sizeof bloc || fstat(fd, &etat) != 0) {
            refus++;
            continue;
        }
        if (etat.st_size != MODE_OCTETS)
            tailles++;
        // L'octet 0 appartient aux deux ecrivains ; le reste est au pere.
        if (pread(fd, lu, sizeof lu, 0) != (ssize_t)sizeof lu || memcmp(lu + 1, bloc + 1, sizeof lu - 1) != 0)
            contenus++;
    }
    int statut = 0, vivant = waitpid(enfant, &statut, WNOHANG) == 0;
    kill(enfant, SIGKILL);
    if (vivant)
        waitpid(enfant, &statut, 0);
    struct stat etat;
    char detail[128];
    int vide = ftruncate(fd, 0) == 0 && fstat(fd, &etat) == 0 && etat.st_size == 0;
    snprintf(detail, sizeof detail, "%d tours : %d tailles fausses, %d contenus perdus, %d refus, vide %d",
             MODE_TOURS, tailles, contenus, refus, vide);
    verifie("un memfd qui change de mode sous un pwrite ne perd aucun octet",
            vivant && !tailles && !contenus && !refus && vide, detail);
    close(fd);
}

int main(void)
{
    printf("shm-probe: memoire partagee entre processus\n");

    // 1. Le descripteur anonyme.
    int fd = memfd("tampon-de-rendu");
    verifie("memfd_create rend un descripteur", fd >= 0, NULL);
    if (fd < 0) {
        printf("RESULTAT : %d verification(s) en echec (%d passees)\n",
               echecs, reussites);
        return 1;
    }

    // Le nœud peut etre inscriptible alors que son descripteur ne l'est pas.
    // Une projection partagee en ecriture doit donc verifier explicitement le
    // mode publie par le noyau, avant meme de tenter le mmap.
    int drapeaux = fcntl(fd, F_GETFL);
    verifie("le descripteur autorise lecture et ecriture",
            drapeaux >= 0 && (drapeaux & O_ACCMODE) == O_RDWR, NULL);

    // Il ne doit apparaitre nulle part dans l'arborescence : c'est ce qui le
    // distingue d'un fichier ordinaire, et ce qui le rend sur.
    struct stat etat;
    verifie("il a une taille (nulle au depart)", fstat(fd, &etat) == 0, NULL);
    verifie("et cette taille est bien nulle", etat.st_size == 0, NULL);

    verifie("ftruncate lui donne sa taille", ftruncate(fd, TAILLE) == 0, NULL);
    verifie("la taille est prise en compte",
            fstat(fd, &etat) == 0 && etat.st_size == TAILLE, NULL);

    // 2. La projection partagee.
    char *zone = mmap(NULL, TAILLE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    verifie("mmap MAP_SHARED reussit", zone != MAP_FAILED, NULL);
    if (zone == MAP_FAILED) {
        printf("RESULTAT : %d verification(s) en echec (%d passees)\n",
               echecs, reussites);
        return 1;
    }

    memset(zone, 0, TAILLE);
    strcpy(zone, "ecrit par le pere");
    verifie("le pere ecrit dans sa projection",
            strcmp(zone, "ecrit par le pere") == 0, zone);

    // 3. Le partage lui-meme.
    pid_t enfant = fork();
    verifie("fork reussit", enfant >= 0, NULL);
    if (enfant == 0) {
        // Le fils projette **le meme** descripteur, herite par le fork.
        char *sienne = mmap(NULL, TAILLE, PROT_READ | PROT_WRITE,
                            MAP_SHARED, fd, 0);
        if (sienne == MAP_FAILED)
            _exit(2);
        // Il doit d'abord voir ce que le pere a ecrit.
        if (strcmp(sienne, "ecrit par le pere") != 0)
            _exit(3);
        strcpy(sienne, TEMOIN);
        // Et une ecriture plus loin dans la zone, pour verifier que le partage
        // ne porte pas que sur la premiere page.
        strcpy(sienne + 4096, "seconde page");
        _exit(0);
    }

    int statut = 0;
    waitpid(enfant, &statut, 0);
    verifie("le fils s'est termine normalement",
            WIFEXITED(statut) && WEXITSTATUS(statut) == 0, NULL);
    if (WIFEXITED(statut) && WEXITSTATUS(statut) == 3)
        printf("  (le fils ne voyait pas l'ecriture du pere)\n");

    // 4. Le pere doit voir l'ecriture du fils — sans avoir rien relu.
    verifie("le pere voit ce que le fils a ecrit",
            strcmp(zone, TEMOIN) == 0, zone);
    verifie("le partage porte au-dela de la premiere page",
            strcmp(zone + 4096, "seconde page") == 0, zone + 4096);

    munmap(zone, TAILLE);
    close(fd);

    // 5. `/dev/shm`, ou `shm_open` depose ses segments nommes.
    verifie("/dev/shm existe",
            stat("/dev/shm", &etat) == 0 && S_ISDIR(etat.st_mode), NULL);
    int nomme = open("/dev/shm/essai", O_RDWR | O_CREAT, 0600);
    verifie("on peut y creer un segment", nomme >= 0, NULL);
    if (nomme >= 0) {
        verifie("et le dimensionner", ftruncate(nomme, 4096) == 0, NULL);
        char *m = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, nomme, 0);
        verifie("et le projeter en partage", m != MAP_FAILED, NULL);
        if (m != MAP_FAILED) {
            strcpy(m, "segment nomme");
            verifie("il retient ce qu'on y ecrit",
                    strcmp(m, "segment nomme") == 0, m);
            munmap(m, 4096);
        }
        close(nomme);
        unlink("/dev/shm/essai");
    }

    // 6. Le passage de descripteurs — l'autre moitie du multi-processus.
    verifie_passage();

    // 7. Le cycle de vie : partager ne suffit pas, il faut aussi rendre.
    verifie_eviction();
    verifie_grand_memfd();
    verifie_memfd_creux_concurrent();
    verifie_memfd_creux_gros_ajouts();
    verifie_memfd_creux_troncature();
    verifie_memfd_creux_changement_de_mode();
    verifie_troncature_vs_ecriture();

    printf("RESULTAT : %d verification(s) en echec (%d passees)\n",
           echecs, reussites);
    return echecs == 0 ? 0 : 1;
}
