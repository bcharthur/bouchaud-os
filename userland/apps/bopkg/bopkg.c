/*
 * bopkg -- installeur de logiciels non natifs de Bouchaud OS.
 *
 *   bopkg update                     telecharge l'index des paquets
 *   bopkg get NOM                    telecharge NOM et ses dependances dans ~/Downloads
 *   bopkg install-file FICHIER.apk   installe un paquet deja telecharge
 *   bopkg install NOM                get + installe, dependances comprises
 *   bopkg remove NOM                 desinstalle (fichiers du manifeste seulement)
 *   bopkg list                       paquets installes
 *   bopkg files NOM                  fichiers d'un paquet installe
 *   bopkg fige LISTE DOSSIER         bibliotheques glibc : paquets Debian dont la
 *                                    LISTE donne l'empreinte, gardes dans DOSSIER
 *                                    et relies depuis /lib/x86_64-linux-gnu
 *
 * APK v2 : signature RSA Alpine obligatoire sur l'index ET le controle
 * (y compris install-file), Q1 pour la liaison index/controle, SHA-256
 * datahash pour le segment de donnees. Seules les donnees sont installees.
 * HTTP reste lisible et permet le rejeu d'anciens index signes.
 *
 * BOUCHAUD_APPLICATIONS_DURABLES_V1 : les fichiers installes vivent dans un
 * depot ($BOPKG_DEPOT, defaut /home/atelier/.logiciels, sur le disque) ; la
 * racine, en memoire, n'en recoit que des liens. `bopkg repose`, lance au
 * demarrage, refait ces liens : rien ne se retelecharge ni ne se reinstalle.
 *
 * Etat : $BOPKG_ETAT (defaut /var/lib/bopkg), un manifeste par paquet :
 *   NOM.files  un chemin par ligne (ordre d'extraction)
 *   NOM.info   version, dependances
 */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <ftw.h>
#include <netdb.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#include <zlib.h>

#define MIO (1024u * 1024u)
/* Wine deplie fait 350 Mio, le plus gros paquet utile a ce jour. */
#define MAX_BRUT (512u * MIO)
extern _Bool apk_rsa(const uint8_t signature[512], const uint8_t condensat[20]);
extern void apk_sha256(const uint8_t *d, size_t n, uint8_t resultat[32]);

#define MAXPAQ 28000

static const char *racine, *etat, *telechargements, *depot;
static char *miroirs[8]; static int nmiroirs;

static void mkdirs(const char *chemin, mode_t mode) {
    char tmp[1024];
    snprintf(tmp, sizeof tmp, "%s", chemin);
    for (char *p = tmp + 1; *p; p++)
        if (*p == '/') { *p = 0; mkdir(tmp, mode); *p = '/'; }
    mkdir(tmp, mode);
}

/* ---- SHA-1 et base64 ---- */
typedef struct { uint32_t h[5]; uint64_t n; uint8_t b[64]; size_t l; } sha1_t;
#define ROL(x, k) (((x) << (k)) | ((x) >> (32 - (k))))
static void sha1_bloc(sha1_t *s, const uint8_t *p) {
    uint32_t w[80], a = s->h[0], b = s->h[1], c = s->h[2], d = s->h[3], e = s->h[4];
    for (int i = 0; i < 16; i++) w[i] = (uint32_t)p[4*i] << 24 | p[4*i+1] << 16 | p[4*i+2] << 8 | p[4*i+3];
    for (int i = 16; i < 80; i++) w[i] = ROL(w[i-3] ^ w[i-8] ^ w[i-14] ^ w[i-16], 1);
    for (int i = 0; i < 80; i++) {
        uint32_t f, k;
        if (i < 20) { f = (b & c) | (~b & d); k = 0x5A827999; }
        else if (i < 40) { f = b ^ c ^ d; k = 0x6ED9EBA1; }
        else if (i < 60) { f = (b & c) | (b & d) | (c & d); k = 0x8F1BBCDC; }
        else { f = b ^ c ^ d; k = 0xCA62C1D6; }
        uint32_t t = ROL(a, 5) + f + e + k + w[i];
        e = d; d = c; c = ROL(b, 30); b = a; a = t;
    }
    s->h[0] += a; s->h[1] += b; s->h[2] += c; s->h[3] += d; s->h[4] += e;
}
static void sha1_init(sha1_t *s) {
    s->h[0] = 0x67452301; s->h[1] = 0xEFCDAB89; s->h[2] = 0x98BADCFE; s->h[3] = 0x10325476; s->h[4] = 0xC3D2E1F0;
    s->n = 0; s->l = 0;
}
static void sha1_add(sha1_t *s, const uint8_t *p, size_t n) {
    s->n += n;
    while (n) {
        size_t k = 64 - s->l; if (k > n) k = n;
        memcpy(s->b + s->l, p, k); s->l += k; p += k; n -= k;
        if (s->l == 64) { sha1_bloc(s, s->b); s->l = 0; }
    }
}
static void sha1_fin(sha1_t *s, uint8_t out[20]) {
    uint64_t bits = s->n * 8; uint8_t un = 0x80, zero = 0;
    sha1_add(s, &un, 1);
    while (s->l != 56) sha1_add(s, &zero, 1);
    uint8_t lg[8]; for (int i = 0; i < 8; i++) lg[i] = bits >> (56 - 8 * i);
    sha1_add(s, lg, 8);
    for (int i = 0; i < 5; i++) { out[4*i] = s->h[i] >> 24; out[4*i+1] = s->h[i] >> 16; out[4*i+2] = s->h[i] >> 8; out[4*i+3] = s->h[i]; }
}
static void b64(const uint8_t *p, size_t n, char *out) {
    static const char T[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    size_t o = 0;
    for (size_t i = 0; i < n; i += 3) {
        uint32_t v = p[i] << 16 | (i + 1 < n ? p[i+1] << 8 : 0) | (i + 2 < n ? p[i+2] : 0);
        out[o++] = T[v >> 18]; out[o++] = T[(v >> 12) & 63];
        out[o++] = i + 1 < n ? T[(v >> 6) & 63] : '='; out[o++] = i + 2 < n ? T[v & 63] : '=';
    }
    out[o] = 0;
}

/* ---- fichiers en memoire ---- */
typedef struct { uint8_t *d; size_t n; } tampon;
static int lit_fichier(const char *chemin, tampon *t) {
    int fd = open(chemin, O_RDONLY); if (fd < 0) return -1;
    struct stat st;
    if (fstat(fd, &st) || st.st_size < 0 || st.st_size > MAX_BRUT) { close(fd); return -1; }
    t->d = malloc(st.st_size + 1); t->n = 0;
    if (!t->d) { close(fd); return -1; }
    ssize_t r;
    while ((r = read(fd, t->d + t->n, st.st_size - t->n)) > 0) t->n += r;
    close(fd);
    if (r < 0 || t->n != (size_t)st.st_size) { free(t->d); return -1; }
    t->d[t->n] = 0; return 0;
}
static int ecrit_fichier(const char *chemin, const uint8_t *d, size_t n, mode_t mode) {
    int fd = open(chemin, O_WRONLY | O_CREAT | O_TRUNC, mode); if (fd < 0) return -1;
    size_t o = 0; while (o < n) { ssize_t w = write(fd, d + o, n - o); if (w <= 0) { close(fd); return -1; } o += w; }
    close(fd); return 0;
}

/* ---- HTTP minimal (HTTP/1.0, pas de TLS) ---- */
static int http_get(const char *url, tampon *t) {
    if (strncmp(url, "http://", 7)) { fprintf(stderr, "bopkg: seul http:// est gere (%s)\n", url); return -1; }
    char hote[256], chemin[1024]; const char *p = url + 7, *s = strchr(p, '/');
    snprintf(hote, sizeof hote, "%.*s", (int)(s ? s - p : strlen(p)), p);
    snprintf(chemin, sizeof chemin, "%s", s ? s : "/");
    char *port = "80", *deux = strchr(hote, ':'); if (deux) { *deux = 0; port = deux + 1; }
    struct addrinfo h = {0}, *r; h.ai_socktype = SOCK_STREAM;
    if (getaddrinfo(hote, port, &h, &r)) { fprintf(stderr, "bopkg: DNS %s\n", hote); return -1; }
    int fd = socket(r->ai_family, SOCK_STREAM, 0);
    if (fd < 0 || connect(fd, r->ai_addr, r->ai_addrlen)) { fprintf(stderr, "bopkg: connexion %s\n", hote); freeaddrinfo(r); return -1; }
    freeaddrinfo(r);
    char req[1400]; int rl = snprintf(req, sizeof req, "GET %s HTTP/1.0\r\nHost: %s\r\nUser-Agent: bopkg\r\nConnection: close\r\n\r\n", chemin, hote);
    if (write(fd, req, rl) != rl) { close(fd); return -1; }
    size_t cap = 1 << 20; uint8_t *b = malloc(cap); size_t n = 0; ssize_t k;
    if (!b) { close(fd); return -1; }
    while ((k = read(fd, b + n, cap - n)) > 0) {
        n += k;
        if (n == cap) {
            uint8_t *tmp = cap < MAX_BRUT ? realloc(b, cap * 2) : NULL;
            if (!tmp) { close(fd); free(b); return -1; }
            b = tmp; cap *= 2;
        }
    }
    close(fd);
    if (k < 0) { free(b); return -1; }
    b[n] = 0;
    char *fin = memmem(b, n, "\r\n\r\n", 4);
    if (!fin || n < 12 || memcmp(b, "HTTP/", 5) || strncmp((char *)b + 8, " 200", 4)) { fprintf(stderr, "bopkg: reponse HTTP refusee pour %s : %.40s\n", url, b); free(b); return -1; }
    size_t ent = (uint8_t *)fin + 4 - b;
    t->n = n - ent; t->d = b; memmove(b, b + ent, t->n); b[t->n] = 0;
    return 0;
}

/* Ne decompresse qu'un membre gzip borne. Le membre suivant commence
 * exactement apres la fin indiquee par zlib, sans recherche de magic. */
static int membre(tampon *reste, tampon *sortie, size_t max) {
    z_stream z = {0};
    if (!reste->n || inflateInit2(&z, 31) != Z_OK) return -1;
    z.next_in = reste->d; z.avail_in = reste->n;
    size_t cap = 4096;
    uint8_t *d = NULL;
    int rc;
    do {
        if (cap > max) cap = max;
        uint8_t *tmp = realloc(d, cap + 1);
        if (!tmp) { rc = Z_MEM_ERROR; break; }
        d = tmp;
        z.next_out = d + z.total_out; z.avail_out = cap - z.total_out;
        rc = inflate(&z, Z_NO_FLUSH);
        if (cap == max) break;
        cap *= 2;
    } while (rc == Z_OK);
    inflateEnd(&z);
    if (rc != Z_STREAM_END) { free(d); return -1; }
    reste->d += z.total_in; reste->n -= z.total_in;
    d[z.total_out] = 0;
    *sortie = (tampon){d, z.total_out};
    return 0;
}

/* ---- tar ---- */
static uint64_t octal(const char *p, int n) { uint64_t v = 0; for (int i = 0; i < n && p[i] >= '0' && p[i] <= '7'; i++) v = v * 8 + (p[i] - '0'); return v; }

/* APK v2 : RSA PKCS#1 v1.5 signe le deuxieme membre gzip brut.
 * Ne jamais interpreter le premier membre comme un tar a installer. */
static int controle_signe(tampon *reste, tampon *controle, size_t max, const char *q1) {
    static const char cle[] = ".SIGN.RSA.alpine-devel@lists.alpinelinux.org-6165ee59.rsa.pub";
    tampon sig;
    if (membre(reste, &sig, 2048)) return -1;
    uint8_t *debut = reste->d;
    if (sig.n != 1024 || memcmp(sig.d, cle, sizeof cle) ||
        octal((char *)sig.d + 124, 12) != 512 || membre(reste, controle, max)) {
        free(sig.d); return -1;
    }
    sha1_t s; uint8_t h[20]; char somme[32] = "Q1";
    sha1_init(&s); sha1_add(&s, debut, reste->d - debut); sha1_fin(&s, h);
    b64(h, 20, somme + 2);
    int ok = (!q1 || !strcmp(q1, somme)) && apk_rsa(sig.d + 512, h);
    free(sig.d);
    if (!ok) { free(controle->d); return -1; }
    return 0;
}

/* Extrait un fichier du tar signe sans traverser les frontieres du membre. */
static int champ_tar(tampon tar, const char *nom, tampon *champ) {
    while (tar.n >= 512 && tar.d[0]) {
        const char *h = (char *)tar.d;
        size_t n = octal(h + 124, 12), pas = 512 + ((n + 511) & ~511ULL);
        if (pas > tar.n) return -1;
        if ((h[156] == '0' || !h[156]) && !strncmp(h, nom, 100)) {
            *champ = (tampon){tar.d + 512, n};
            return 0;
        }
        tar.d += pas; tar.n -= pas;
    }
    return -1;
}

static int index_signe(tampon brut, tampon *texte) {
    tampon tar, description, index;
    if (controle_signe(&brut, &tar, 32 * MIO, NULL)) return -1;
    if (brut.n || champ_tar(tar, "DESCRIPTION", &description) ||
        description.n < 6 || memcmp(description.d, "v3.20.", 6) ||
        champ_tar(tar, "APKINDEX", &index) || !index.n) {
        free(tar.d); return -1;
    }
    memmove(tar.d, index.d, index.n);
    tar.d[index.n] = 0;
    *texte = (tampon){tar.d, index.n};
    return 0;
}

typedef struct { char nom[256]; char version[64]; char depend[2048]; } info_t;
typedef struct { char *nom, *ver, *somme, *depend, *fournit; int depot; } entree;

static int nom_sur(const char *nom) {
    return nom && *nom && nom[0] != '.' && !strpbrk(nom, "/ \t\r\n");
}

static int verifie_apk(tampon *reste, const entree *attendu, info_t *info) {
    tampon tar, meta;
    if (attendu && !attendu->somme) return -1;
    if (controle_signe(reste, &tar, MIO, attendu ? attendu->somme : NULL)) return -1;
    int ok = 0;
    if (!reste->n || champ_tar(tar, ".PKGINFO", &meta)) goto fin;
    meta.d[meta.n] = 0;
    char *suite, *empreinte = NULL;
    memset(info, 0, sizeof *info);
    for (char *l = strtok_r((char *)meta.d, "\n", &suite); l; l = strtok_r(NULL, "\n", &suite)) {
        if (!strncmp(l, "pkgname = ", 10)) {
            if (strlen(l + 10) >= sizeof info->nom) goto fin;
            strcpy(info->nom, l + 10);
        } else if (!strncmp(l, "pkgver = ", 9)) {
            if (strlen(l + 9) >= sizeof info->version) goto fin;
            strcpy(info->version, l + 9);
        } else if (!strncmp(l, "depend = ", 9)) {
            size_t n = strlen(info->depend);
            if (n + strlen(l + 9) + 2 <= sizeof info->depend) {
                strcpy(info->depend + n, l + 9); strcat(info->depend, " ");
            }
        } else if (!strncmp(l, "datahash = ", 11)) empreinte = l + 11;
    }
    if (!nom_sur(info->nom) || !*info->version || !empreinte || strlen(empreinte) != 64) goto fin;
    if (attendu && (strcmp(info->nom, attendu->nom) || strcmp(info->version, attendu->ver))) goto fin;
    uint8_t empreinte_bin[32]; char hex[65];
    apk_sha256(reste->d, reste->n, empreinte_bin);
    for (int i = 0; i < 32; i++) snprintf(hex + i * 2, 3, "%02x", empreinte_bin[i]);
    ok = !strcmp(hex, empreinte);
fin:
    free(tar.d);
    return ok ? 0 : -1;
}

static int chemin_sur(const char *c) {
    if (!*c || strpbrk(c, "\r\n")) return 0;
    for (;;) {
        size_t n = strcspn(c, "/");
        if (!n || (n == 1 && *c == '.') || (n == 2 && !strncmp(c, "..", 2))) return 0;
        if (!c[n]) return 1;
        c += n + 1;
    }
}

/* ---- depot durable ---- */
static int copie_fichier(const char *de, const char *vers, mode_t mode) {
    tampon c; if (lit_fichier(de, &c)) return -1;
    int rc = ecrit_fichier(vers, c.d, c.n, mode); free(c.d); return rc;
}
/* Les lanceurs que le noyau n'autorise qu'a leur chemin exact (JIT) : poses en
 * vrai fichier, jamais en lien vers le depot. */
static int lanceur_jit(const char *nom) {
    if (!strcmp(nom, "usr/bin/wine") || !strcmp(nom, "usr/bin/wine-preloader")) return 1;
    size_t l = strlen(nom);
    return !strncmp(nom, "usr/lib/jvm/", 12) && l > 9 && !strcmp(nom + l - 9, "/bin/java");
}
static void parent(const char *chemin) {
    char d[1400]; snprintf(d, sizeof d, "%s", chemin);
    char *s = strrchr(d, '/'); if (s && s != d) { *s = 0; mkdirs(d, 0755); }
}
/* Montre dans la racine un fichier du depot. 1 : l'image systeme a deja le
 * sien, qui ne s'ecrit pas et reste maitre. */
static int montre(const char *nom) {
    char de[1400], vers[1400], cible[1024]; struct stat st, la;
    snprintf(de, sizeof de, "%s/racine/%s", depot, nom); snprintf(vers, sizeof vers, "%s/%s", racine, nom);
    if (lstat(de, &st)) return -1;
    if (lstat(vers, &la) == 0) {
        if (S_ISDIR(la.st_mode)) return 1;
        if (unlink(vers)) return errno == EROFS ? 1 : -1;
    } else parent(vers);
    if (S_ISLNK(st.st_mode)) {
        ssize_t n = readlink(de, cible, sizeof cible - 1); if (n < 0) return -1;
        cible[n] = 0;
        return symlink(cible, vers) ? -1 : 0;
    }
    if (lanceur_jit(nom)) return copie_fichier(de, vers, st.st_mode & 0777);
    return symlink(de, vers) ? -1 : 0;
}

/* Installe depuis un .apk en memoire. */
static int cmd_remove(const char *nom);
static int installe_apk(const char *fichier, tampon brut, const entree *attendu) {
    info_t info;
    if (verifie_apk(&brut, attendu, &info)) {
        fprintf(stderr, "bopkg: AUTHENTIFICATION_REFUSEE %s\n", fichier); return -1;
    }
    tampon tar;
    if (membre(&brut, &tar, 512 * MIO)) return -1;
    if (brut.n) { free(tar.d); return -1; }
    char manif[1024], infop[1024], range[1400];
    /* Le contenu va dans le depot s'il existe, sinon directement a sa place. */
    if (depot) snprintf(range, sizeof range, "%s/racine", depot); else snprintf(range, sizeof range, "%s", racine);
    mkdirs(etat, 0755);
    snprintf(manif, sizeof manif, "%s/%s.files", etat, info.nom);
    snprintf(infop, sizeof infop, "%s/%s.info", etat, info.nom);
    FILE *mf = fopen(manif, "w");
    if (!mf) { free(tar.d); return -1; }
    size_t o = 0; int ok = 1, nfic = 0, gardes = 0;
    struct { char dest[1400], cible[400], nom[512]; } *liens = calloc(256, sizeof *liens); int nl = 0;
    if (!liens) { fclose(mf); free(tar.d); return -1; }
    while (o + 512 <= tar.n) {
        const char *h = (const char *)tar.d + o;
        if (!h[0]) break;
        char nom[512]; size_t pl = strnlen(h + 345, 155);
        if (pl) snprintf(nom, sizeof nom, "%.*s/%.100s", (int)pl, h + 345, h); else snprintf(nom, sizeof nom, "%.100s", h);
        uint64_t taille = octal(h + 124, 12); mode_t mode = octal(h + 100, 8) & 0777; char type = h[156];
        const uint8_t *data = tar.d + o + 512;
        o += 512 + ((taille + 511) & ~511ULL);
        if (o > tar.n) { ok = 0; break; }
        if (type == 'x' || type == 'g') continue;
        if (nom[0] == '.') continue;
        size_t ln = strlen(nom); while (ln && nom[ln - 1] == '/') nom[--ln] = 0;
        if (!chemin_sur(nom)) { fprintf(stderr, "bopkg: chemin refuse %s\n", nom); ok = 0; continue; }
        char dest[1400]; snprintf(dest, sizeof dest, "%s/%s", range, nom);
        if (type == '5') {
            mkdirs(dest, mode ? mode : 0755);
            if (depot) { snprintf(dest, sizeof dest, "%s/%s", racine, nom); mkdirs(dest, mode ? mode : 0755); }
            continue;
        }
        char dossier[1400]; snprintf(dossier, sizeof dossier, "%s", dest); char *sl = strrchr(dossier, '/'); if (sl) { *sl = 0; mkdirs(dossier, 0755); }
        if (type == '2') {                                  /* lien symbolique */
            char cible[101]; snprintf(cible, sizeof cible, "%.100s", h + 157);
            unlink(dest);
            if (symlink(cible, dest) == 0) { fprintf(mf, "%s\n", nom); nfic++; continue; }
            /* Pas de liens symboliques dans ce systeme de fichiers : on les remplace par une copie de la
             * cible une fois l'archive entierement depliee (la cible peut venir plus tard). */
            if (nl < 256) { snprintf(liens[nl].dest, sizeof liens[nl].dest, "%s", dest); snprintf(liens[nl].cible, sizeof liens[nl].cible, "%s", cible); snprintf(liens[nl].nom, sizeof liens[nl].nom, "%s", nom); nl++; }
            continue;
        }
        if (type == '1') {                                  /* lien dur : copie */
            char cible[1400]; snprintf(cible, sizeof cible, "%s/%.100s", range, h + 157);
            if (!chemin_sur(cible + strlen(range) + 1)) { ok = 0; continue; }
            tampon c; if (lit_fichier(cible, &c) == 0) { ecrit_fichier(dest, c.d, c.n, mode ? mode : 0644); free(c.d); fprintf(mf, "%s\n", nom); nfic++; }
            continue;
        }
        if (type == '0' || type == 0) {
            int rate = ecrit_fichier(dest, data, taille, mode ? mode : 0644);
            /* Deja dans l'image du systeme, qui ne s'ecrit pas : la sienne sert. */
            if (rate && errno == EROFS && access(dest, F_OK) == 0) { gardes++; continue; }
            if (rate) { fprintf(stderr, "bopkg: ecriture %s : %s\n", dest, strerror(errno)); ok = 0; continue; }
            fprintf(mf, "%s\n", nom); nfic++;
        }
    }
    for (int pass = 0; pass < 3; pass++)             /* chaines de liens : jusqu'a 3 niveaux */
        for (int k = 0; k < nl; k++) {
            if (!liens[k].dest[0]) continue;
            char src[1800];
            if (liens[k].cible[0] == '/') snprintf(src, sizeof src, "%s%s", racine, liens[k].cible);
            else { char dir[1400]; snprintf(dir, sizeof dir, "%s", liens[k].dest); char *sl = strrchr(dir, '/'); if (sl) *sl = 0; snprintf(src, sizeof src, "%s/%s", dir, liens[k].cible); }
            tampon c; struct stat st;
            if (stat(src, &st) == 0 && S_ISREG(st.st_mode) && lit_fichier(src, &c) == 0) {
                ecrit_fichier(liens[k].dest, c.d, c.n, st.st_mode & 0777 ? st.st_mode & 0777 : 0644); free(c.d);
                if (mf) { fprintf(mf, "%s\n", liens[k].nom); nfic++; }
                liens[k].dest[0] = 0;
            }
        }
    for (int k = 0; k < nl; k++) if (liens[k].dest[0]) { fprintf(stderr, "bopkg: lien sans cible %s -> %s\n", liens[k].nom, liens[k].cible); }
    free(liens);
    if (ferror(mf)) ok = 0;
    if (fclose(mf)) ok = 0;
    if (depot) {
        FILE *l = fopen(manif, "r"); char nom[600];
        while (l && fgets(nom, sizeof nom, l)) {
            nom[strcspn(nom, "\n")] = 0;
            int rc = montre(nom);
            if (rc < 0) { fprintf(stderr, "bopkg: pose %s : %s\n", nom, strerror(errno)); ok = 0; }
            gardes += rc == 1;
        }
        if (l) fclose(l); else ok = 0;
    }
    FILE *fi = fopen(infop, "w"); if (fi) { fprintf(fi, "version=%s\ndepend=%s\n", info.version, info.depend); fclose(fi); }
    if (gardes) printf("BOPKG_GARDE %s fichiers_du_systeme=%d\n", info.nom, gardes);
    printf("BOPKG_INSTALLE %s %s fichiers=%d%s\n", info.nom, info.version, nfic, ok ? "" : " AVEC_ERREURS");
    free(tar.d);
    /* Une installation incomplete ne reste pas : elle passerait pour faite. */
    if (!ok) cmd_remove(info.nom);
    return ok ? 0 : -1;
}

/* ---- index ---- */
static entree *idx; static int nidx;

static int charge_index(void) {
    idx = calloc(MAXPAQ, sizeof *idx); nidx = 0;
    if (!idx) return -1;
    for (int r = 0; r < nmiroirs; r++) {
        char chemin[1024]; snprintf(chemin, sizeof chemin, "%s/APKINDEX.%d", etat, r);
        tampon brut, t; if (lit_fichier(chemin, &brut)) { fprintf(stderr, "bopkg: index absent, lancer `bopkg update`\n"); return -1; }
        int rc = index_signe(brut, &t);
        free(brut.d);
        if (rc) { fprintf(stderr, "bopkg: INDEX_REFUSE depot=%d, lancer bopkg update\n", r); return -1; }
        entree cur; memset(&cur, 0, sizeof cur); cur.depot = r;
        for (char *l = (char *)t.d; *l;) {
            char *e = strchr(l, '\n'); if (e) *e = 0;
            if (!*l) { if (cur.nom && nidx < MAXPAQ && nom_sur(cur.nom) && nom_sur(cur.ver) && cur.somme) idx[nidx++] = cur; memset(&cur, 0, sizeof cur); cur.depot = r; }
            else if (!strncmp(l, "P:", 2)) cur.nom = strdup(l + 2);
            else if (!strncmp(l, "V:", 2)) cur.ver = strdup(l + 2);
            else if (!strncmp(l, "C:", 2)) cur.somme = strdup(l + 2);
            else if (!strncmp(l, "D:", 2)) cur.depend = strdup(l + 2);
            else if (!strncmp(l, "p:", 2)) cur.fournit = strdup(l + 2);
            if (!e) break; l = e + 1;
        }
        free(t.d);
    }
    return 0;
}
static int trouve(const char *nom) {
    for (int i = 0; i < nidx; i++) if (idx[i].nom && !strcmp(idx[i].nom, nom)) return i;
    char motif[128];
    for (int i = 0; i < nidx; i++) {
        for (char *f = idx[i].fournit ? idx[i].fournit : ""; *f;) {
            while (*f == ' ') f++;
            size_t l = strcspn(f, " ="); snprintf(motif, sizeof motif, "%.*s", (int)l, f);
            if (!strcmp(motif, nom)) return i;
            f += strcspn(f, " "); }
    }
    return -1;
}
/* Fournis par le systeme lui-meme : ne jamais les ecraser. */
static int du_systeme(const char *nom) {
    static const char *base[] = { "musl", "alpine-baselayout", "alpine-baselayout-data", "musl-utils", 0 };
    for (int i = 0; base[i]; i++) if (!strcmp(nom, base[i])) return 1;
    return 0;
}
static int installe_deja(const char *nom) {
    if (du_systeme(nom)) return 1; char c[1024]; snprintf(c, sizeof c, "%s/%s.files", etat, nom); return access(c, F_OK) == 0; }

static int ordre[MAXPAQ], nordre; static char vu[MAXPAQ];
static int resout(int i) {
    if (vu[i]) return 0; vu[i] = 1;
    for (char *d = idx[i].depend ? idx[i].depend : ""; *d;) {
        while (*d == ' ') d++;
        size_t l = strcspn(d, " "); char dep[128]; snprintf(dep, sizeof dep, "%.*s", (int)(l < 127 ? l : 127), d); d += l;
        if (dep[0] == '!') continue;
        dep[strcspn(dep, "<>=~")] = 0;
        int j = trouve(dep);
        if (j < 0) { fprintf(stderr, "bopkg: dependance introuvable %s (pour %s)\n", dep, idx[i].nom); if (!strncmp(dep, "so:", 3) || !strncmp(dep, "cmd:", 4) || !strncmp(dep, "pc:", 3)) continue; return -1; }
        if (resout(j)) return -1;
    }
    ordre[nordre++] = i; return 0;
}

/* Le paquet demande va dans Telechargements ; ses dependances dans
 * Telechargements/dependances, pour que l'utilisateur ne voie que ce qu'il a choisi. */
static const char *principal;
static void chemin_apk(const entree *e, char *out, size_t n) {
    if (principal && strcmp(principal, e->nom))
        snprintf(out, n, "%s/dependances/%s-%s.apk", telechargements, e->nom, e->ver);
    else snprintf(out, n, "%s/%s-%s.apk", telechargements, e->nom, e->ver);
}

static int cmd_update(void) {
    for (int r = 0; r < nmiroirs; r++) {
        char url[1024]; snprintf(url, sizeof url, "%s/APKINDEX.tar.gz", miroirs[r]);
        tampon t; if (http_get(url, &t)) return 1;
        tampon texte;
        if (index_signe(t, &texte)) { fprintf(stderr, "bopkg: INDEX_REFUSE depot=%d\n", r); free(t.d); return 1; }
        mkdirs(etat, 0755);
        char c[1024]; snprintf(c, sizeof c, "%s/APKINDEX.%d", etat, r);
        int rc = ecrit_fichier(c, t.d, t.n, 0644);
        free(t.d); free(texte.d);
        if (rc) return 1;
        printf("BOPKG_INDEX depot=%d octets=%zu signature=OK\n", r, texte.n);
    }
    return 0;
}

static int telecharge(const entree *e) {
    char fic[1024]; chemin_apk(e, fic, sizeof fic);
    tampon t; info_t info;
    if (lit_fichier(fic, &t) == 0) {
        tampon reste = t;
        int rc = verifie_apk(&reste, e, &info);
        free(t.d);
        if (!rc) return 0;
        fprintf(stderr, "bopkg: CACHE_REFUSE %s\n", fic);
    }
    char url[1400]; snprintf(url, sizeof url, "%s/%s-%s.apk", miroirs[e->depot], e->nom, e->ver);
    if (http_get(url, &t)) return -1;
    tampon reste = t;
    if (verifie_apk(&reste, e, &info)) {
        fprintf(stderr, "bopkg: AUTHENTIFICATION_REFUSEE %s\n", fic); free(t.d); return -1;
    }
    { char dd[1100]; snprintf(dd, sizeof dd, "%s/dependances", telechargements); mkdirs(dd, 0755); }
    if (ecrit_fichier(fic, t.d, t.n, 0644)) { free(t.d); return -1; }
    printf("BOPKG_TELECHARGE %s octets=%zu\n", fic, t.n); free(t.d); return 0;
}

/* Declencheur « polices » d'Alpine : apres une installation, chaque dossier de
 * /usr/share/fonts doit avoir son index fonts.dir (sans lui le serveur X ne voit
 * aucune police). */
static void lance_outil(const char *a, const char *b, const char *c) {
    pid_t p = fork();
    if (p == 0) { execl(a, a, b, c, (char *)NULL); _exit(127); }
    if (p > 0) { int st; waitpid(p, &st, 0); }
}
static void declencheur_polices(void) {
    char base[1024]; snprintf(base, sizeof base, "%s/usr/share/fonts", racine);
    DIR *d = opendir(base); if (!d) return;
    struct dirent *e;
    while ((e = readdir(d))) {
        if (e->d_name[0] == '.') continue;
        char dir[1400], idx[1500]; snprintf(dir, sizeof dir, "%s/%s", base, e->d_name);
        snprintf(idx, sizeof idx, "%s/fonts.dir", dir);
        if (access(idx, F_OK) == 0) continue;
        char outil[1100];
        snprintf(outil, sizeof outil, "%s/usr/bin/mkfontscale", racine); lance_outil(outil, dir, NULL);
        snprintf(outil, sizeof outil, "%s/usr/bin/mkfontdir", racine); lance_outil(outil, dir, NULL);
        printf("BOPKG_POLICES %s %s\n", dir, access(idx, F_OK) == 0 ? "indexe" : "sans_index");
    }
    closedir(d);
}

/* Refait dans la racine les liens vers tout ce que le depot contient. */
static int cmd_repose(void) {
    int paquets = 0, fichiers = 0, rates = 0;
    DIR *d = opendir(etat); if (!d) return 1;
    for (struct dirent *e; (e = readdir(d));) {
        size_t l = strlen(e->d_name);
        if (l < 7 || strcmp(e->d_name + l - 6, ".files")) continue;
        char c[1400], nom[600]; snprintf(c, sizeof c, "%s/%s", etat, e->d_name);
        FILE *f = fopen(c, "r"); if (!f) continue;
        paquets++;
        while (fgets(nom, sizeof nom, f)) {
            nom[strcspn(nom, "\n")] = 0;
            if (chemin_sur(nom) && montre(nom) >= 0) fichiers++; else rates++;
        }
        fclose(f);
    }
    closedir(d);
    declencheur_polices();
    printf("BOPKG_REPOSE paquets=%d fichiers=%d rates=%d\n", paquets, fichiers, rates);
    return rates != 0;
}

/* Choisit le depot et, une fois par demarrage, repose ce qu'il contient. */
static int ouvre_depot(void) {
    static const char *const atelier = "/home/atelier", *const fini = "/var/lib/.bopkg-repose", *const cours = "/var/lib/.bopkg-cours";
    depot = getenv("BOPKG_DEPOT");
    if (!depot) {
        if (getenv("BOPKG_RACINE") || getenv("BOPKG_ETAT") || access(atelier, W_OK)) return 0;
        depot = "/home/atelier/.logiciels";
    }
    char c[1100]; snprintf(c, sizeof c, "%s/racine", depot); mkdirs(c, 0755);
    static char e[1100]; snprintf(e, sizeof e, "%s/etat", depot); mkdirs(e, 0755);
    if (access(c, W_OK) || access(e, W_OK)) { depot = NULL; return 0; }
    if (getenv("BOPKG_DEPOT")) { if (!getenv("BOPKG_ETAT")) etat = e; return 0; }
    if (!access(fini, F_OK)) return 0;
    mkdirs("/var/lib", 0755);
    int fd = open(cours, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (fd < 0) {                                   /* un autre bopkg s'en charge */
        for (int i = 0; i < 600 && access(fini, F_OK); i++) usleep(50000);
        return access(fini, F_OK) ? -1 : 0;
    }
    close(fd);
    /* Les programmes qui lisent l'etat le trouvent au chemin habituel. */
    rmdir(etat);
    if (symlink(e, etat) && errno != EEXIST) fprintf(stderr, "bopkg: lien %s : %s\n", etat, strerror(errno));
    cmd_repose();
    return ecrit_fichier(fini, (const uint8_t *)"1\n", 2, 0644);
}

static int cmd_get_ou_install(const char *nom, int installer) {
    if (charge_index()) return 1;
    int i = trouve(nom); if (i < 0) { fprintf(stderr, "bopkg: paquet inconnu %s\n", nom); return 1; }
    principal = idx[i].nom;
    nordre = 0; memset(vu, 0, sizeof vu);
    if (resout(i)) return 1;
    for (int k = 0; k < nordre; k++) {
        entree *e = &idx[ordre[k]];
        if (installer && installe_deja(e->nom)) continue;
        if (telecharge(e)) {
            /* Un index garde sur le disque vieillit : le depot distant a pu
             * remplacer cette version. Une seule fois, on le relit. */
            static int relu;
            if (relu++ || cmd_update()) return 1;
            free(idx);
            return cmd_get_ou_install(nom, installer);
        }
    }
    if (!installer) return 0;
    for (int k = 0; k < nordre; k++) {
        entree *e = &idx[ordre[k]];
        if (installe_deja(e->nom)) continue;
        char fic[1024]; chemin_apk(e, fic, sizeof fic);
        tampon t; if (lit_fichier(fic, &t)) return 1;
        int rc = installe_apk(fic, t, e);
        free(t.d);
        if (rc) return 1;
    }
    declencheur_polices();
    return 0;
}

static int cmd_remove(const char *nom) {
    char man[1024]; snprintf(man, sizeof man, "%s/%s.files", etat, nom);
    FILE *f = fopen(man, "r"); if (!f) { fprintf(stderr, "bopkg: %s n'est pas installe\n", nom); return 1; }
    char (*l)[512] = malloc(65536 * sizeof *l); int n = 0;
    if (!l) { fclose(f); return 1; }
    while (n < 65536 && fgets(l[n], 512, f)) {
        char *fin = strchr(l[n], '\n');
        if (fin) *fin = 0;
        if (!fin || !chemin_sur(l[n])) {
            fprintf(stderr, "bopkg: MANIFESTE_REFUSE %s\n", nom);
            fclose(f); free(l); return 1;
        }
        n++;
    }
    if (ferror(f) || (n == 65536 && fgetc(f) != EOF)) { fclose(f); free(l); return 1; }
    fclose(f);
    int ret = 0, sup = 0;
    for (int i = n - 1; i >= 0; i--) {
        char c[1400]; snprintf(c, sizeof c, "%s/%s", racine, l[i]);
        if (unlink(c) == 0) sup++; else if (errno != ENOENT && errno != EROFS) ret = 1;
        if (depot) { snprintf(c, sizeof c, "%s/racine/%s", depot, l[i]); unlink(c); }
    }
    for (int i = n - 1; i >= 0; i--) {              /* dossiers devenus vides, du plus profond */
        char c[1400]; snprintf(c, sizeof c, "%s/%s", racine, l[i]);
        for (char *s = strrchr(c, '/'); s && s > c + strlen(racine); s = strrchr(c, '/')) { *s = 0; if (rmdir(c)) break; }
        if (!depot) continue;
        snprintf(c, sizeof c, "%s/racine/%s", depot, l[i]);
        for (char *s = strrchr(c, '/'); s && s > c + strlen(depot) + 7; s = strrchr(c, '/')) { *s = 0; if (rmdir(c)) break; }
    }
    unlink(man); snprintf(man, sizeof man, "%s/%s.info", etat, nom); unlink(man);
    printf("BOPKG_DESINSTALLE %s fichiers=%d\n", nom, sup); free(l);
    return ret;
}

static int cmd_list(void) {
    DIR *d = opendir(etat); if (!d) return 0;
    struct dirent *e;
    while ((e = readdir(d))) { size_t l = strlen(e->d_name); if (l > 6 && !strcmp(e->d_name + l - 6, ".files")) printf("%.*s\n", (int)(l - 6), e->d_name); }
    closedir(d); return 0;
}

/* ---- paquets Debian figes par empreinte ---- */
static int empreinte_juste(const tampon *t, const char *hexa) {
    uint8_t h[32]; char x[65];
    apk_sha256(t->d, t->n, h);
    for (int i = 0; i < 32; i++) snprintf(x + 2 * i, 3, "%02x", h[i]);
    return !strncmp(x, hexa, 64);
}
static void relie(const char *de, const char *vers) {
    DIR *d = opendir(de); if (!d) return;
    mkdirs(vers, 0755);
    for (struct dirent *e; (e = readdir(d));) {
        char a[1400], b[1400];
        if (e->d_name[0] == '.' || !(strstr(e->d_name, ".so") || strstr(e->d_name, ".json"))) continue;
        snprintf(a, sizeof a, "%s/%s", de, e->d_name); snprintf(b, sizeof b, "%s/%s", vers, e->d_name);
        /* Ce que l'image fournit deja reste maitre. */
        if (symlink(a, b) && errno != EEXIST) fprintf(stderr, "bopkg: lien %s errno=%d\n", b, errno);
    }
    closedir(d);
}
static int execute(char *const a[]) {
    pid_t p = fork(); int st = 1;
    if (!p) { execv(a[0], a); _exit(127); }
    return p < 0 || waitpid(p, &st, 0) != p || st;
}
static int efface_un(const char *c, const struct stat *s, int genre, struct FTW *f) {
    (void)s; (void)genre; (void)f; return remove(c);
}
static int cmd_fige(const char *liste, const char *dossier) {
    tampon l; char arbre[1024], partiel[1100], src[1400], vers[1400];
    if (lit_fichier(liste, &l)) { perror(liste); return 1; }
    /* Une autre liste donne un autre arbre : jamais deux versions melees. */
    uint8_t h[32]; apk_sha256(l.d, l.n, h);
    snprintf(arbre, sizeof arbre, "%s/arbre-%02x%02x%02x%02x", dossier, h[0], h[1], h[2], h[3]);
    if (access(arbre, F_OK)) {
        snprintf(partiel, sizeof partiel, "%s.partiel", arbre); mkdirs(partiel, 0755);
        for (char *s = NULL, *x = strtok_r((char *)l.d, "\n", &s); x; x = strtok_r(NULL, "\n", &s)) {
            if (*x == '#') continue;
            const char *url = strchr(x, ' '), *nom = strrchr(x, '/');
            if (!url || url != x + 64 || !nom) { fprintf(stderr, "bopkg: LISTE_REFUSEE\n"); return 1; }
            char fic[1400]; snprintf(fic, sizeof fic, "%s/%s", dossier, nom + 1);
            tampon t;
            int la = !lit_fichier(fic, &t);
            if (la && !empreinte_juste(&t, x)) { free(t.d); la = 0; }
            if (!la) {
                if (http_get(url + 1, &t)) return 1;
                if (!empreinte_juste(&t, x)) { fprintf(stderr, "bopkg: EMPREINTE_REFUSEE %s\n", nom + 1); free(t.d); return 1; }
                if (ecrit_fichier(fic, t.d, t.n, 0644)) { free(t.d); return 1; }
            }
            printf("BOPKG_FIGE %s octets=%zu cache=%d\n", nom + 1, t.n, la); fflush(stdout);
            free(t.d);
            char *a[] = { "/usr/bin/dpkg-deb", "-x", fic, partiel, NULL };
            if (execute(a)) { fprintf(stderr, "bopkg: DEPLIAGE_REFUSE %s\n", fic); return 1; }
        }
        if (rename(partiel, arbre)) { perror(arbre); return 1; }
        DIR *d = opendir(dossier);
        for (struct dirent *e; d && (e = readdir(d));) {
            size_t n = strlen(e->d_name);
            snprintf(src, sizeof src, "%s/%s", dossier, e->d_name);
            if (n > 4 && !strcmp(e->d_name + n - 4, ".deb")) unlink(src);
            /* L'arbre d'une liste precedente : plus aucun lien n'y mene. */
            if (!strncmp(e->d_name, "arbre-", 6) && strcmp(src, arbre)) nftw(src, efface_un, 16, FTW_DEPTH | FTW_PHYS);
        }
        if (d) closedir(d);
    }
    snprintf(src, sizeof src, "%s/usr/lib/x86_64-linux-gnu", arbre);
    snprintf(vers, sizeof vers, "%s/lib/x86_64-linux-gnu", racine); relie(src, vers);
    snprintf(src, sizeof src, "%s/usr/share/glvnd/egl_vendor.d", arbre);
    snprintf(vers, sizeof vers, "%s/usr/share/glvnd/egl_vendor.d", racine); relie(src, vers);
    snprintf(src, sizeof src, "%s/usr/share/vulkan/icd.d", arbre);
    snprintf(vers, sizeof vers, "%s/usr/share/vulkan/icd.d", racine); relie(src, vers);
    return 0;
}

int main(int argc, char **argv) {
    racine = getenv("BOPKG_RACINE") ? getenv("BOPKG_RACINE") : "";
    etat = getenv("BOPKG_ETAT") ? getenv("BOPKG_ETAT") : "/var/lib/bopkg";
    telechargements = getenv("BOPKG_TELECHARGEMENTS") ? getenv("BOPKG_TELECHARGEMENTS") : (access("/persist", W_OK) == 0 ? "/persist/Downloads" : "/Downloads");
    char *m = strdup(getenv("BOPKG_MIROIR") ? getenv("BOPKG_MIROIR") :
        "http://dl-cdn.alpinelinux.org/alpine/v3.20/main/x86_64 http://dl-cdn.alpinelinux.org/alpine/v3.20/community/x86_64");
    for (char *t = strtok(m, " "); t && nmiroirs < 8; t = strtok(NULL, " ")) miroirs[nmiroirs++] = t;
    if (argc < 2) { fprintf(stderr, "usage: bopkg update|get|install|install-file|remove|list|files|repose\n"); return 2; }
    if (ouvre_depot()) { fprintf(stderr, "bopkg: depot indisponible\n"); return 1; }
    if (!strcmp(argv[1], "repose")) return !depot ? 1 : getenv("BOPKG_DEPOT") ? cmd_repose() : 0;
    if (!strcmp(argv[1], "update")) return cmd_update();
    if (!strcmp(argv[1], "get") && argc > 2) return cmd_get_ou_install(argv[2], 0);
    if (!strcmp(argv[1], "install") && argc > 2) return cmd_get_ou_install(argv[2], 1);
    if (!strcmp(argv[1], "fige") && argc > 3) return cmd_fige(argv[2], argv[3]);
    if (!strcmp(argv[1], "install-file") && argc > 2) {
        tampon t;
        if (lit_fichier(argv[2], &t)) { perror(argv[2]); return 1; }
        int rc = installe_apk(argv[2], t, NULL);
        free(t.d);
        return rc ? 1 : 0;
    }
    if (argc > 2 && !nom_sur(argv[2])) return 2;
    if (!strcmp(argv[1], "remove") && argc > 2) return cmd_remove(argv[2]);
    if (!strcmp(argv[1], "list")) return cmd_list();
    if (!strcmp(argv[1], "files") && argc > 2) { char c[1024]; snprintf(c, sizeof c, "%s/%s.files", etat, argv[2]); tampon t; if (lit_fichier(c, &t)) return 1; fwrite(t.d, 1, t.n, stdout); return 0; }
    fprintf(stderr, "bopkg: commande inconnue\n"); return 2;
}
