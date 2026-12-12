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
 *
 * Format : paquets .apk (Alpine, musl). Chaque archive est verifiee contre la
 * somme de l'index (SHA-1 du segment de controle, champ C:) avant tout
 * depliage. Limite assumee : l'index est telecharge en HTTP et n'est pas
 * verifie par signature RSA -- la somme ne prouve donc que la coherence
 * index/archive, pas l'origine. Tant que ce n'est pas corrige, l'index vient
 * d'un miroir de confiance configure dans BOPKG_MIROIR.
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

#define MAXPAQ 28000

static const char *racine, *etat, *telechargements;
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
    struct stat st; fstat(fd, &st);
    t->d = malloc(st.st_size + 1); t->n = 0;
    ssize_t r;
    while ((r = read(fd, t->d + t->n, st.st_size - t->n)) > 0) t->n += r;
    close(fd); t->d[t->n] = 0; return 0;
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
    while ((k = read(fd, b + n, cap - n)) > 0) { n += k; if (n == cap) { cap *= 2; b = realloc(b, cap); } }
    close(fd);
    b = realloc(b, n + 1); b[n] = 0;
    char *fin = memmem(b, n, "\r\n\r\n", 4);
    if (!fin || n < 12 || memcmp(b, "HTTP/", 5) || strncmp((char *)b + 8, " 200", 4)) { fprintf(stderr, "bopkg: reponse HTTP refusee pour %s : %.40s\n", url, b); free(b); return -1; }
    size_t ent = (uint8_t *)fin + 4 - b;
    t->n = n - ent; t->d = malloc(t->n + 1); memcpy(t->d, b + ent, t->n); t->d[t->n] = 0; free(b);
    return 0;
}

/* ---- gzip multi-segments : rend le contenu et les bornes des segments ---- */
typedef struct { size_t debut, fin; } segment;
static int gunzip_multi(const uint8_t *in, size_t n, tampon *out, segment *seg, int *nseg) {
    size_t cap = n * 4 + 65536; out->d = malloc(cap); out->n = 0; *nseg = 0;
    size_t pos = 0;
    while (pos < n) {
        z_stream z = {0};
        if (inflateInit2(&z, 31) != Z_OK) return -1;
        z.next_in = (Bytef *)in + pos; z.avail_in = n - pos;
        int rc;
        do {
            if (out->n == cap) { cap *= 2; out->d = realloc(out->d, cap); }
            z.next_out = out->d + out->n; z.avail_out = cap - out->n;
            rc = inflate(&z, Z_NO_FLUSH);
            out->n = cap - z.avail_out;
        } while (rc == Z_OK);
        if (rc != Z_STREAM_END) { inflateEnd(&z); return -1; }
        size_t pris = z.total_in; inflateEnd(&z);
        if (*nseg < 8) { seg[*nseg].debut = pos; seg[*nseg].fin = pos + pris; (*nseg)++; }
        pos += pris;
    }
    return 0;
}

/* ---- tar ---- */
static uint64_t octal(const char *p, int n) { uint64_t v = 0; for (int i = 0; i < n && p[i] >= '0' && p[i] <= '7'; i++) v = v * 8 + (p[i] - '0'); return v; }

typedef struct { char nom[256]; char version[64]; char depend[2048]; char fournit[1024]; } info_t;

static void lit_pkginfo(const char *txt, info_t *i) {
    memset(i, 0, sizeof *i);
    for (const char *l = txt; *l;) {
        const char *e = strchr(l, '\n'); size_t len = e ? (size_t)(e - l) : strlen(l);
        char ligne[512]; snprintf(ligne, sizeof ligne, "%.*s", (int)(len < 511 ? len : 511), l);
        if (!strncmp(ligne, "pkgname = ", 10)) snprintf(i->nom, sizeof i->nom, "%s", ligne + 10);
        else if (!strncmp(ligne, "pkgver = ", 9)) snprintf(i->version, sizeof i->version, "%s", ligne + 9);
        else if (!strncmp(ligne, "depend = ", 9)) { strncat(i->depend, ligne + 9, sizeof i->depend - strlen(i->depend) - 2); strcat(i->depend, " "); }
        l = e ? e + 1 : l + len;
    }
}

static int chemin_sur(const char *c) { return c[0] && c[0] != '/' && !strstr(c, "../") && strncmp(c, "..", 2); }

/* Installe depuis un .apk en memoire. */
static int installe_apk(const char *fichier, const tampon *brut, const char *somme_attendue) {
    segment seg[8]; int ns = 0; tampon tar;
    if (gunzip_multi(brut->d, brut->n, &tar, seg, &ns) || ns < 2) { fprintf(stderr, "bopkg: archive illisible\n"); return -1; }
    if (somme_attendue && *somme_attendue) {
        sha1_t s; uint8_t h[20]; char b[64];
        sha1_init(&s); sha1_add(&s, brut->d + seg[1].debut, seg[1].fin - seg[1].debut); sha1_fin(&s, h);
        b64(h, 20, b);
        char voulu[64]; snprintf(voulu, sizeof voulu, "%s", somme_attendue + 2);
        if (strncmp(somme_attendue, "Q1", 2) || strcmp(b, voulu)) { fprintf(stderr, "bopkg: SOMME_INCORRECTE %s\n", fichier); return -1; }
    }
    info_t info = {0}; char manif[1024], infop[1024];
    FILE *mf = NULL;
    size_t o = 0; int ok = 1, nfic = 0;
    struct { char dest[1400], cible[400], nom[512]; } *liens = calloc(256, sizeof *liens); int nl = 0;
    while (o + 512 <= tar.n) {
        const char *h = (const char *)tar.d + o;
        if (!h[0]) break;
        char nom[512]; size_t pl = strnlen(h + 345, 155);
        if (pl) snprintf(nom, sizeof nom, "%.*s/%.100s", (int)pl, h + 345, h); else snprintf(nom, sizeof nom, "%.100s", h);
        uint64_t taille = octal(h + 124, 12); mode_t mode = octal(h + 100, 8) & 07777; char type = h[156];
        const uint8_t *data = tar.d + o + 512;
        o += 512 + ((taille + 511) & ~511ULL);
        if (type == 'x' || type == 'g') continue;
        if (!strcmp(nom, ".PKGINFO")) {
            char *t = malloc(taille + 1); memcpy(t, data, taille); t[taille] = 0; lit_pkginfo(t, &info); free(t);
            if (!info.nom[0]) { fprintf(stderr, "bopkg: .PKGINFO sans nom\n"); return -1; }
            mkdirs(etat, 0755);
            snprintf(manif, sizeof manif, "%s/%s.files", etat, info.nom);
            snprintf(infop, sizeof infop, "%s/%s.info", etat, info.nom);
            mf = fopen(manif, "w");
            continue;
        }
        if (nom[0] == '.') continue;                  /* .SIGN.*, .post-install... */
        if (!mf) { fprintf(stderr, "bopkg: donnees avant .PKGINFO\n"); return -1; }
        size_t ln = strlen(nom); while (ln && nom[ln - 1] == '/') nom[--ln] = 0;
        if (!chemin_sur(nom)) { fprintf(stderr, "bopkg: chemin refuse %s\n", nom); ok = 0; continue; }
        char dest[1400]; snprintf(dest, sizeof dest, "%s/%s", racine, nom);
        if (type == '5') { mkdirs(dest, mode ? mode : 0755); continue; }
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
            char cible[1400]; snprintf(cible, sizeof cible, "%s/%.100s", racine, h + 157);
            tampon c; if (lit_fichier(cible, &c) == 0) { ecrit_fichier(dest, c.d, c.n, mode ? mode : 0644); free(c.d); fprintf(mf, "%s\n", nom); nfic++; }
            continue;
        }
        if (type == '0' || type == 0) {
            if (ecrit_fichier(dest, data, taille, mode ? mode : 0644)) { fprintf(stderr, "bopkg: ecriture %s : %s\n", dest, strerror(errno)); ok = 0; continue; }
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
                ecrit_fichier(liens[k].dest, c.d, c.n, st.st_mode & 07777 ? st.st_mode & 07777 : 0644); free(c.d);
                if (mf) { fprintf(mf, "%s\n", liens[k].nom); nfic++; }
                liens[k].dest[0] = 0;
            }
        }
    for (int k = 0; k < nl; k++) if (liens[k].dest[0]) { fprintf(stderr, "bopkg: lien sans cible %s -> %s\n", liens[k].nom, liens[k].cible); }
    free(liens);
    if (mf) fclose(mf);
    if (!info.nom[0]) { fprintf(stderr, "bopkg: pas de .PKGINFO\n"); return -1; }
    FILE *fi = fopen(infop, "w"); if (fi) { fprintf(fi, "version=%s\ndepend=%s\n", info.version, info.depend); fclose(fi); }
    printf("BOPKG_INSTALLE %s %s fichiers=%d%s\n", info.nom, info.version, nfic, ok ? "" : " AVEC_ERREURS");
    free(tar.d);
    return ok ? 0 : -1;
}

/* ---- index ---- */
typedef struct { char *nom, *ver, *somme, *depend, *fournit; int depot; } entree;
static entree *idx; static int nidx;

static int charge_index(void) {
    idx = calloc(MAXPAQ, sizeof *idx); nidx = 0;
    for (int r = 0; r < nmiroirs; r++) {
        char chemin[1024]; snprintf(chemin, sizeof chemin, "%s/APKINDEX.%d", etat, r);
        tampon t; if (lit_fichier(chemin, &t)) { fprintf(stderr, "bopkg: index absent, lancer `bopkg update`\n"); return -1; }
        entree cur; memset(&cur, 0, sizeof cur); cur.depot = r;
        for (char *l = (char *)t.d; *l;) {
            char *e = strchr(l, '\n'); if (e) *e = 0;
            if (!*l) { if (cur.nom && nidx < MAXPAQ) idx[nidx++] = cur; memset(&cur, 0, sizeof cur); cur.depot = r; }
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
        tampon tar; segment seg[8]; int ns;
        if (gunzip_multi(t.d, t.n, &tar, seg, &ns)) { fprintf(stderr, "bopkg: index illisible\n"); return 1; }
        int trouve_ = 0;
        for (size_t o = 0; o + 512 <= tar.n;) {
            const char *h = (const char *)tar.d + o; if (!h[0]) break;
            uint64_t taille = octal(h + 124, 12);
            if (!strcmp(h, "APKINDEX")) { mkdirs(etat, 0755); char c[1024]; snprintf(c, sizeof c, "%s/APKINDEX.%d", etat, r); ecrit_fichier(c, tar.d + o + 512, taille, 0644); printf("BOPKG_INDEX depot=%d octets=%lu\n", r, (unsigned long)taille); trouve_ = 1; break; }
            o += 512 + ((taille + 511) & ~511ULL);
        }
        free(t.d); free(tar.d);
        if (!trouve_) { fprintf(stderr, "bopkg: APKINDEX absent de l'archive\n"); return 1; }
    }
    return 0;
}

static int telecharge(const entree *e) {
    char fic[1024]; chemin_apk(e, fic, sizeof fic);
    if (access(fic, F_OK) == 0) return 0;
    char url[1400]; snprintf(url, sizeof url, "%s/%s-%s.apk", miroirs[e->depot], e->nom, e->ver);
    tampon t; if (http_get(url, &t)) return -1;
    { char dd[1100]; snprintf(dd, sizeof dd, "%s/dependances", telechargements); mkdirs(dd, 0755); }
    if (ecrit_fichier(fic, t.d, t.n, 0644)) return -1;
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

static int cmd_get_ou_install(const char *nom, int installer) {
    if (charge_index()) return 1;
    int i = trouve(nom); if (i < 0) { fprintf(stderr, "bopkg: paquet inconnu %s\n", nom); return 1; }
    principal = idx[i].nom;
    nordre = 0; memset(vu, 0, sizeof vu);
    if (resout(i)) return 1;
    for (int k = 0; k < nordre; k++) {
        entree *e = &idx[ordre[k]];
        if (installer && installe_deja(e->nom)) continue;
        if (telecharge(e)) return 1;
    }
    if (!installer) return 0;
    for (int k = 0; k < nordre; k++) {
        entree *e = &idx[ordre[k]];
        if (installe_deja(e->nom)) continue;
        char fic[1024]; chemin_apk(e, fic, sizeof fic);
        tampon t; if (lit_fichier(fic, &t)) return 1;
        if (installe_apk(fic, &t, e->somme ? e->somme : "")) return 1;
        free(t.d);
    }
    declencheur_polices();
    return 0;
}

static int cmd_remove(const char *nom) {
    char man[1024]; snprintf(man, sizeof man, "%s/%s.files", etat, nom);
    FILE *f = fopen(man, "r"); if (!f) { fprintf(stderr, "bopkg: %s n'est pas installe\n", nom); return 1; }
    char (*l)[512] = malloc(65536 * sizeof *l); int n = 0;
    while (n < 65536 && fgets(l[n], 512, f)) { l[n][strcspn(l[n], "\n")] = 0; n++; }
    fclose(f);
    int ret = 0, sup = 0;
    for (int i = n - 1; i >= 0; i--) {
        char c[1400]; snprintf(c, sizeof c, "%s/%s", racine, l[i]);
        if (unlink(c) == 0) sup++; else if (errno != ENOENT) ret = 1;
    }
    for (int i = n - 1; i >= 0; i--) {              /* dossiers devenus vides, du plus profond */
        char c[1400]; snprintf(c, sizeof c, "%s/%s", racine, l[i]);
        for (char *s = strrchr(c, '/'); s && s > c + strlen(racine); s = strrchr(c, '/')) { *s = 0; if (rmdir(c)) break; }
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

int main(int argc, char **argv) {
    racine = getenv("BOPKG_RACINE") ? getenv("BOPKG_RACINE") : "";
    etat = getenv("BOPKG_ETAT") ? getenv("BOPKG_ETAT") : "/var/lib/bopkg";
    telechargements = getenv("BOPKG_TELECHARGEMENTS") ? getenv("BOPKG_TELECHARGEMENTS") : (access("/persist", W_OK) == 0 ? "/persist/Downloads" : "/Downloads");
    char *m = strdup(getenv("BOPKG_MIROIR") ? getenv("BOPKG_MIROIR") :
        "http://dl-cdn.alpinelinux.org/alpine/v3.20/main/x86_64 http://dl-cdn.alpinelinux.org/alpine/v3.20/community/x86_64");
    for (char *t = strtok(m, " "); t && nmiroirs < 8; t = strtok(NULL, " ")) miroirs[nmiroirs++] = t;
    if (argc < 2) { fprintf(stderr, "usage: bopkg update|get|install|install-file|remove|list|files\n"); return 2; }
    if (!strcmp(argv[1], "update")) return cmd_update();
    if (!strcmp(argv[1], "get") && argc > 2) return cmd_get_ou_install(argv[2], 0);
    if (!strcmp(argv[1], "install") && argc > 2) return cmd_get_ou_install(argv[2], 1);
    if (!strcmp(argv[1], "install-file") && argc > 2) { tampon t; if (lit_fichier(argv[2], &t)) { perror(argv[2]); return 1; } return installe_apk(argv[2], &t, NULL) ? 1 : 0; }
    if (!strcmp(argv[1], "remove") && argc > 2) return cmd_remove(argv[2]);
    if (!strcmp(argv[1], "list")) return cmd_list();
    if (!strcmp(argv[1], "files") && argc > 2) { char c[1024]; snprintf(c, sizeof c, "%s/%s.files", etat, argv[2]); tampon t; if (lit_fichier(c, &t)) return 1; fwrite(t.d, 1, t.n, stdout); return 0; }
    fprintf(stderr, "bopkg: commande inconnue\n"); return 2;
}
