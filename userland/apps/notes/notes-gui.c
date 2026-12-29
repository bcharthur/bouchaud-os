/*
 * NOTES-GUI -- le bloc-notes de Bouchaud OS, application ring 3
 * (BOUCHAUD_NOTES_RING3_V1).
 *
 * L'ecran est celui du Bloc-notes de Windows : une barre de menus, la page, une
 * barre d'etat (ligne, colonne, caracteres, zoom, fins de ligne, codage).
 * L'edition elle-meme -- curseur, selection, annulation, recherche -- vit dans
 * `edition.h`, sans ecran, et s'exerce sur l'hote.
 *
 * Client du protocole GUI : surface partagee + canal. La page est peinte dans
 * un tampon prive puis recopiee : le bureau ne voit jamais une image a moitie.
 *
 * Fichier : $BO_NOTES_FICHIER (ouvert depuis Fichiers), sinon
 * /persist/bouchaud-notes.txt si la zone persistante existe, sinon
 * ./bouchaud-notes.txt. Enregistrer = ecrire puis `fsync` : pour un fichier de
 * /persist, c'est la transaction disque. Ce qui n'est pas enregistre est garde
 * dans un brouillon voisin (`.NOM.brouillon`) et rendu a la prochaine ouverture.
 *
 * Journal (sortie d'erreur, lue par les bancs ; jamais le texte tape) :
 *   NOTES_GUI_PRETE pid= fichier= durable= octets= police=
 *   NOTES_GUI_SAUVE fichier= octets= durable= fsync=
 *   NOTES_GUI_RECHARGE octets=
 *   NOTES_GUI_FERMEE sale=
 *   NOTES_GUI_ESSAI statut= octets=   (programme .rs execute par /bin/essai-rust)
 */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include "composants.h"
#include "edition.h"

#define BO_MAGIC 0x55474F42u
#define BO_VERSION 1u
enum { G_HELLO = 1, G_TITRE = 3, G_TRAME = 6, G_COPIE = 7,
       G_CONFIGURE = 0x101, G_FOCUS = 0x102, G_TOUCHE = 0x103, G_POINTEUR = 0x104,
       G_MOLETTE = 0x105, G_FERME = 0x106, G_COLLE = 0x107 };
#define CHARGE_MAX 4096u

#define LIMITE (2u * 1024 * 1024)
#define MENU_H 34
#define ETAT_H 28
#define CHERCHE_H 44
#define MARGE 14
#define ASCENSEUR 12

static int gui_fd = -1;
static uint32_t seq = 1;
static uint8_t *surf;
static uint32_t *fond;
static uint32_t aw, ah, stride;
static int vw, vh;
static struct atelier_police p12, p13, polices[5];
static const int tailles[5] = { 12, 13, 14, 16, 24 };
static int zoom = 2;
#define POL (&polices[zoom])

static char chemin[512];
static int durable, crlf, lecture_seule, police_ok;
static struct ed_historique histo;
static struct ed_texte doc;
static unsigned long version_sure, version_brouillon;
static char message[256];
static int renvoi = 1, barre_etat = 1;

static struct rang { size_t d, f; } *rangs;
static size_t nrangs, prangs;
static size_t haut;
static int gauche, voulu = -1;

static int foyer = 1, curseur_visible = 1;
static uint64_t derniere_entree, derniere_edition;

/* Recherche, dialogue de fichier et question : un seul est actif. */
static char tq[256], tr[256], tnom[256];
static struct ed_texte quoi = { .t = tq, .max = 255 }, par = { .t = tr, .max = 255 }, nom = { .t = tnom, .max = 255 };
static struct ed_texte *champ = &doc;
static int cherche_ouvert, remplace_ouvert;
enum dialogue { D_AUCUN, D_OUVRIR, D_SOUS, D_PERDRE };
static enum dialogue dialogue;
enum action { A_RIEN, A_NOUVEAU, A_OUVRIR, A_RECHARGER, A_ENREGISTRER, A_SOUS, A_QUITTER, A_ANNULER, A_RETABLIR,
              A_COUPER, A_COPIER, A_COLLER, A_SUPPRIMER, A_CHERCHER, A_SUIVANT, A_PRECEDENT, A_REMPLACER,
              A_TOUT, A_DATE, A_PLUS, A_MOINS, A_NEUTRE, A_ETAT, A_RENVOI, A_EXECUTER };
static enum action apres;               /* ce que la question a interrompu */
static void agit(enum action a);

static uint64_t ms(void)
{ struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (uint64_t)t.tv_sec * 1000 + (uint64_t)t.tv_nsec / 1000000; }
static void put16(uint8_t *p, uint16_t n) { p[0] = (uint8_t)n; p[1] = (uint8_t)(n >> 8); }
static void put32(uint8_t *p, uint32_t n) { p[0] = (uint8_t)n; p[1] = (uint8_t)(n >> 8); p[2] = (uint8_t)(n >> 16); p[3] = (uint8_t)(n >> 24); }
static uint32_t get32(const uint8_t *p) { return p[0] | (p[1] << 8) | (p[2] << 16) | ((uint32_t)p[3] << 24); }
static uint32_t env(const char *s) { const char *v = getenv(s); return v ? (uint32_t)strtoul(v, 0, 10) : 0; }

static void envoie(uint16_t genre, const void *charge, uint32_t n)
{
    static uint8_t d[16 + CHARGE_MAX];
    if (n > CHARGE_MAX) n = CHARGE_MAX;
    put32(d, BO_MAGIC); put16(d + 4, BO_VERSION); put16(d + 6, genre);
    put32(d + 8, n); put32(d + 12, seq++);
    memcpy(d + 16, charge, n);
    (void)!write(gui_fd, d, 16 + n);
}

static int sale(void) { return doc.version != version_sure; }

/* --- fichier ------------------------------------------------------------------ */

static const char *nom_fichier(void) { const char *n = strrchr(chemin, '/'); return n ? n + 1 : chemin; }

static void titre(void)
{
    static char dernier[600];
    char t[600];
    snprintf(t, sizeof t, "%s%s \xe2\x80\x94 Notes", sale() ? "*" : "", nom_fichier());
    if (!strcmp(t, dernier)) return;
    strcpy(dernier, t);
    envoie(G_TITRE, t, (uint32_t)strlen(t));
}

static void choisit_chemin(const char *c)
{
    snprintf(chemin, sizeof chemin, "%s", c);
    durable = strncmp(chemin, "/persist/", 9) == 0;
}

static void chemin_initial(void)
{
    const char *f = getenv("BO_NOTES_FICHIER");
    struct stat st;
    if (f && f[0] == '/') choisit_chemin(f);
    else if (stat("/persist", &st) == 0 && S_ISDIR(st.st_mode)) choisit_chemin("/persist/bouchaud-notes.txt");
    else choisit_chemin("bouchaud-notes.txt");
}

static void chemin_brouillon(char *s, size_t n)
{ snprintf(s, n, "%.*s.%.200s.brouillon", (int)(nom_fichier() - chemin), chemin, nom_fichier()); }

/* Lit `c` dans le document. -1 : illisible. */
static int lit(const char *c)
{
    int fd = open(c, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return -1;
    size_t n = 0;
    ssize_t r;
    while (n < LIMITE && (r = read(fd, doc.t + n, LIMITE - n)) > 0) n += (size_t)r;
    char un;
    /* Ce qui n'a pas ete lu, ou un octet nul, serait perdu en enregistrant. */
    lecture_seule = (n == LIMITE && read(fd, &un, 1) > 0) || memchr(doc.t, 0, n) != NULL;
    close(fd);
    crlf = 0;
    size_t o = 0;
    for (size_t i = 0; i < n; i++) {
        char k = doc.t[i];
        if (k == '\r' && i + 1 < n && doc.t[i + 1] == '\n') { crlf = 1; continue; }
        doc.t[o++] = k ? k : ' ';
    }
    doc.t[o] = 0;
    doc.n = o;
    doc.version++;
    return 0;
}

static void vide(void)
{
    ed_oublie_depuis(&histo, 0);
    doc.t[0] = 0;
    doc.n = doc.c = doc.a = haut = 0;
    gauche = crlf = lecture_seule = 0;
    voulu = -1;
    doc.version++;
}

static void charge(int avec_brouillon)
{
    char b[800];
    struct stat st;
    vide();
    int neuf = lit(chemin) != 0;
    version_sure = version_brouillon = doc.version;
    chemin_brouillon(b, sizeof b);
    message[0] = 0;
    if (avec_brouillon && !lecture_seule && stat(b, &st) == 0 && lit(b) == 0)
        snprintf(message, sizeof message, "Modifications non enregistr\xc3\xa9""es retrouv\xc3\xa9""es");
    else if (lecture_seule)
        snprintf(message, sizeof message, "Lecture seule : fichier trop grand ou binaire");
    else if (neuf)
        snprintf(message, sizeof message, "Nouveau fichier");
    fprintf(stderr, "NOTES_GUI_RECHARGE octets=%zu\n", doc.n);
}

/* Ecrit le document dans `c`. Rend fsync, ou -2 si l'ecriture echoue. */
static int ecrit_dans(const char *c, mode_t droits)
{
    int fd = open(c, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, droits);
    if (fd < 0) return -2;
    int rate = 0;
    size_t i = 0;
    static char bloc[8192];
    while (i < doc.n && !rate) {
        size_t n = 0;
        while (i < doc.n && n + 2 <= sizeof bloc) {
            if (crlf && doc.t[i] == '\n') bloc[n++] = '\r';
            bloc[n++] = doc.t[i++];
        }
        for (size_t o = 0; o < n && !rate;) {
            ssize_t w = write(fd, bloc + o, n - o);
            if (w <= 0) rate = 1; else o += (size_t)w;
        }
    }
    int f = fsync(fd), e = errno;
    if (close(fd) != 0 || rate) { errno = e; return -2; }
    return f;
}

static int enregistre(void)
{
    if (lecture_seule) { snprintf(message, sizeof message, "Lecture seule : utilisez Enregistrer sous"); return 0; }
    int f = ecrit_dans(chemin, 0644);
    if (f == -2) {
        snprintf(message, sizeof message, "Enregistrement impossible : %s", strerror(errno));
        return 0;
    }
    fprintf(stderr, "NOTES_GUI_SAUVE fichier=%s octets=%zu durable=%d fsync=%d\n", chemin, doc.n, durable, f);
    /* Un fichier persistant n'est sauf qu'une fois la transaction confirmee. */
    if (durable && f != 0) { snprintf(message, sizeof message, "\xc3\x89""crit en m\xc3\xa9moire, disque NON confirm\xc3\xa9"); return 0; }
    snprintf(message, sizeof message, durable ? "Enregistr\xc3\xa9" : "Enregistr\xc3\xa9 en m\xc3\xa9moire, perdu au red\xc3\xa9marrage");
    version_sure = version_brouillon = doc.version;
    char b[800];
    chemin_brouillon(b, sizeof b);
    unlink(b);
    return 1;
}

static void brouillon(void)
{
    char b[800];
    if (doc.version == version_brouillon || lecture_seule) return;
    chemin_brouillon(b, sizeof b);
    if (!sale()) unlink(b); else (void)ecrit_dans(b, 0600);
    version_brouillon = doc.version;
}

static volatile sig_atomic_t finir;
static void sur_sigterm(int s) { (void)s; finir = 1; }
static void ferme_sortie(void);
static void quitte(void)
{
    ferme_sortie();
    brouillon();
    fprintf(stderr, "NOTES_GUI_FERMEE sale=%d\n", sale());
    exit(0);
}

/* --- executer un programme .rs ----------------------------------------------------- */

/* Le programme tourne dans un autre processus (/bin/essai-rust) : s'il plante ou
 * ne finit pas, le texte ouvert ici ne risque rien. Fermer le panneau l'arrete. */
#define SORTIE_MAX 65536
static char sortie[SORTIE_MAX];
static size_t sortie_n;
static int sortie_ouverte, sortie_haut, sortie_fd = -1, sortie_statut;
static pid_t essai;

static int executable(void) { size_t n = strlen(chemin); return n > 3 && !strcmp(chemin + n - 3, ".rs"); }

static void finit_essai(int arrete)
{
    int st = 0;
    if (sortie_fd < 0) return;
    if (arrete) kill(essai, SIGKILL);
    close(sortie_fd); sortie_fd = -1;
    while (waitpid(essai, &st, 0) < 0 && errno == EINTR) ;
    sortie_statut = WIFEXITED(st) ? WEXITSTATUS(st) : 128 + WTERMSIG(st);
    fprintf(stderr, "NOTES_GUI_ESSAI statut=%d octets=%zu\n", sortie_statut, sortie_n);
}

static void ferme_sortie(void) { finit_essai(1); sortie_ouverte = 0; }

static void execute(void)
{
    int p[2];
    if (sale() && !enregistre()) return;
    ferme_sortie();
    if (pipe2(p, O_CLOEXEC) != 0) { snprintf(message, sizeof message, "Ex\xc3\xa9""cution impossible : %s", strerror(errno)); return; }
    essai = fork();
    if (essai == 0) {
        dup2(p[1], 1); dup2(p[1], 2);
        execl("/bin/essai-rust", "essai-rust", chemin, (char *)NULL);
        dprintf(1, "Ex\xc3\xa9""cution impossible : %s\n", strerror(errno));
        _exit(127);
    }
    close(p[1]);
    if (essai < 0) { close(p[0]); snprintf(message, sizeof message, "Ex\xc3\xa9""cution impossible : %s", strerror(errno)); return; }
    sortie_fd = p[0]; sortie_n = 0; sortie_haut = 0; sortie_statut = 0; sortie_ouverte = 1;
}

static void lit_sortie(void)
{
    ssize_t n = read(sortie_fd, sortie + sortie_n, sizeof sortie - sortie_n);
    if (n > 0) sortie_n += (size_t)n;
    if (n <= 0 || sortie_n == sizeof sortie) finit_essai(n > 0);
}

/* --- mise en page ---------------------------------------------------------------- */

static int page_y(void) { return MENU_H + (cherche_ouvert ? CHERCHE_H * (remplace_ouvert ? 2 : 1) : 0); }
static int sortie_h(void) { return sortie_ouverte ? vh * 2 / 5 : 0; }
static int sortie_y(void) { return vh - (barre_etat ? ETAT_H : 0) - sortie_h(); }
static int page_h(void) { int h = sortie_y() - page_y() - 8; return h > 0 ? h : 0; }
static int ligne_h(void) { return tailles[zoom] * 10 / 7; }
static size_t visibles(void) { int n = page_h() / ligne_h(); return n > 1 ? (size_t)n : 1; }
static int page_l(void) { int l = vw - 2 * MARGE - ASCENSEUR; return l > 20 ? l : 20; }

static uint32_t lit_car(size_t *i) { const char *s = doc.t + *i; uint32_t c = atelier_utf8(&s); *i = (size_t)(s - doc.t); return c; }
static int avance(uint32_t c, int x)
{
    const struct atelier_glyphe *g = atelier_glyphe(POL, c == '\t' ? ' ' : c);
    int l = g ? g->avance : 7;
    if (c != '\t') return l;
    int pas = l * 8 > 8 ? l * 8 : 32;
    return pas - x % pas;
}
static int abscisse(size_t d, size_t i) { int x = 0; while (d < i) x += avance(lit_car(&d), x); return x; }
static size_t sous(const struct rang *r, int x)
{
    int g = 0;
    size_t i = r->d;
    while (i < r->f) {
        size_t s = i;
        int l = avance(lit_car(&s), g);
        if (x < g + l / 2) break;
        g += l; i = s;
    }
    return i;
}

static void ajoute_rang(size_t d, size_t f)
{
    if (nrangs == prangs) {
        size_t n = prangs ? prangs * 2 : 1024;
        struct rang *r = realloc(rangs, n * sizeof *r);
        if (!r) return;
        rangs = r; prangs = n;
    }
    rangs[nrangs++] = (struct rang){ d, f };
}

static void met_en_page(void)
{
    static unsigned long v; static int l, z, w;
    if (nrangs && v == doc.version && l == page_l() && z == zoom && w == renvoi) return;
    v = doc.version; l = page_l(); z = zoom; w = renvoi;
    nrangs = 0;
    size_t d = 0, i = 0, espace = 0;
    int x = 0;
    while (i < doc.n) {
        if (doc.t[i] == '\n') { ajoute_rang(d, i); d = ++i; x = 0; espace = 0; continue; }
        size_t s = i;
        uint32_t c = lit_car(&s);
        int a = avance(c, x);
        if (renvoi && x + a > l && i > d) {
            size_t coupe = espace > d ? espace : i;
            ajoute_rang(d, coupe);
            d = i = coupe; x = 0; espace = 0;
            continue;
        }
        x += a; i = s;
        if (c == ' ' || c == '\t') espace = i;
    }
    ajoute_rang(d, doc.n);
}

static size_t rang_de(size_t i)
{
    size_t a = 0, b = nrangs;
    while (b - a > 1) { size_t m = (a + b) / 2; if (rangs[m].d <= i) a = m; else b = m; }
    return a;
}
static size_t haut_max(void) { return nrangs > visibles() ? nrangs - visibles() : 0; }

static void suit(void)
{
    met_en_page();
    size_t r = rang_de(doc.c), n = visibles();
    if (r < haut) haut = r;
    if (r >= haut + n) haut = r - n + 1;
    if (haut > haut_max()) haut = haut_max();
    int x = abscisse(rangs[r].d, doc.c), l = page_l();
    if (renvoi) gauche = 0;
    else if (x < gauche) gauche = x > 60 ? x - 60 : 0;
    else if (x > gauche + l - 4) gauche = x - l + 60;
}

static void vertical(long de, int etend)
{
    met_en_page();
    size_t r = rang_de(doc.c);
    if (voulu < 0) voulu = abscisse(rangs[r].d, doc.c);
    ed_ferme(&doc);
    if (de < 0 && !r) ed_va(&doc, 0, etend);
    else if (de > 0 && r + 1 >= nrangs) ed_va(&doc, doc.n, etend);
    else {
        long c = (long)r + de;
        const struct rang *q = &rangs[c < 0 ? 0 : (size_t)c >= nrangs ? nrangs - 1 : (size_t)c];
        size_t i = sous(q, voulu);
        /* La fin d'un rang replie est deja le debut du suivant. */
        if (i == q->f && q + 1 < rangs + nrangs && q[1].d == i && i > q->d) i = ed_prec(&doc, i);
        ed_va(&doc, i, etend);
    }
}

/* --- presse-papiers --------------------------------------------------------------- */

static char *copie_locale;
static size_t copie_n;
static int recue;                       /* le contenu vient du bureau */

static void garde_copie(const char *s, size_t n) { free(copie_locale); copie_locale = ed_copie(s, n); copie_n = copie_locale ? n : 0; }

static void copie(struct ed_texte *e)
{
    if (!ed_choisi(e)) return;
    size_t n = ed_fin(e) - ed_debut(e);
    garde_copie(e->t + ed_debut(e), n);
    recue = 0;
    /* Le bureau ne porte que CHARGE_MAX octets ; Notes garde la copie entiere. */
    size_t m = n > CHARGE_MAX ? CHARGE_MAX : n;
    while (m && m < n && ((unsigned char)copie_locale[m] & 0xc0) == 0x80) m--;
    envoie(G_COPIE, copie_locale, (uint32_t)m);
    if (m < n) snprintf(message, sizeof message, "Copie enti\xc3\xa8re dans Notes, coup\xc3\xa9""e \xc3\xa0 4 Kio ailleurs");
}

static void recoit_copie(const uint8_t *c, uint32_t n)
{
    if (!recue && copie_locale && n <= copie_n && copie_n > CHARGE_MAX && n + 4 >= CHARGE_MAX && !memcmp(copie_locale, c, n)) return;
    garde_copie((const char *)c, n);
    recue = 1;
}

static void colle(struct ed_texte *e)
{
    if (!copie_locale) return;
    char *s = malloc(copie_n + 1);
    if (!s) return;
    size_t n = 0;
    for (size_t i = 0; i < copie_n; i++) {
        char k = copie_locale[i];
        if (k == '\r' || k == 0) continue;
        if (e != &doc && (k == '\n' || k == '\t')) k = ' ';
        s[n++] = k;
    }
    ed_ferme(e);
    if (!ed_insere(e, s, n)) snprintf(message, sizeof message, "Texte trop long");
    ed_ferme(e);
    free(s);
}

/* --- dessin ------------------------------------------------------------------------ */

static struct at_toile toile(void) { return (struct at_toile){ fond, aw * 4, vw, vh }; }

static void boite(int x, int y, int l, int h, uint32_t c)
{
    int x1 = x + l > vw ? vw : x + l, y1 = y + h > vh ? vh : y + h;
    if (x < 0) x = 0;
    if (y < 0) y = 0;
    for (int j = y; j < y1; j++) for (int i = x; i < x1; i++) fond[(size_t)j * aw + (size_t)i] = c;
}
static void mot(const struct atelier_police *p, int x, int y, const char *s, uint32_t c)
{ struct at_toile t = toile(); at_ecrit(&t, p, x, y, s, c, 0, vw); }

static const uint32_t choix_sombre = 0x264f78, choix_clair = 0xadd6ff;

struct entree { const char *texte, *touches; enum action action; };
#define TRAIT { 0, 0, A_RIEN }
#define FIN { 0, 0, A_NOUVEAU }
#define FICHIER_DEBUT \
    { "Nouveau", "Ctrl+N", A_NOUVEAU }, { "Ouvrir...", "Ctrl+O", A_OUVRIR }, { "Recharger du disque", "Ctrl+R", A_RECHARGER }, TRAIT, \
    { "Enregistrer", "Ctrl+S", A_ENREGISTRER }, { "Enregistrer sous...", "Ctrl+Maj+S", A_SOUS }, TRAIT
#define FICHIER_FIN { "Quitter", "Ctrl+Q", A_QUITTER }, FIN
static const struct entree m_fichier[] = { FICHIER_DEBUT, FICHIER_FIN };
static const struct entree m_fichier_rs[] = { FICHIER_DEBUT, { "Ex\xc3\xa9""cuter le programme", "F9", A_EXECUTER }, TRAIT, FICHIER_FIN };
static const struct entree m_modifier[] = {
    { "Annuler", "Ctrl+Z", A_ANNULER }, { "R\xc3\xa9tablir", "Ctrl+Y", A_RETABLIR }, TRAIT,
    { "Couper", "Ctrl+X", A_COUPER }, { "Copier", "Ctrl+C", A_COPIER }, { "Coller", "Ctrl+V", A_COLLER },
    { "Supprimer", "Suppr", A_SUPPRIMER }, TRAIT,
    { "Rechercher...", "Ctrl+F", A_CHERCHER }, { "Suivant", "F3", A_SUIVANT }, { "Pr\xc3\xa9""c\xc3\xa9""dent", "Maj+F3", A_PRECEDENT },
    { "Remplacer...", "Ctrl+H", A_REMPLACER }, TRAIT,
    { "S\xc3\xa9lectionner tout", "Ctrl+A", A_TOUT }, { "Heure et date", "F5", A_DATE }, FIN };
static const struct entree m_affichage[] = {
    { "Zoom avant", "Ctrl++", A_PLUS }, { "Zoom arri\xc3\xa8re", "Ctrl+-", A_MOINS }, { "Zoom normal", "Ctrl+0", A_NEUTRE }, TRAIT,
    { "Retour \xc3\xa0 la ligne", "", A_RENVOI }, { "Barre d'\xc3\xa9tat", "", A_ETAT }, FIN };
static const struct entree m_contexte[] = {
    { "Annuler", "Ctrl+Z", A_ANNULER }, TRAIT, { "Couper", "Ctrl+X", A_COUPER }, { "Copier", "Ctrl+C", A_COPIER },
    { "Coller", "Ctrl+V", A_COLLER }, { "Supprimer", "Suppr", A_SUPPRIMER }, TRAIT,
    { "S\xc3\xa9lectionner tout", "Ctrl+A", A_TOUT }, FIN };
static const struct { const char *nom; const struct entree *m; } menus[3] = {
    { "Fichier", m_fichier }, { "Modifier", m_modifier }, { "Affichage", m_affichage } };
static int menu = -1, menu_x, menu_y, menu_survol = -1;  /* 0..2 : la barre, 3 : contexte */
static int sx, sy;

static const struct entree *menu_ouvert(void) { return menu == 3 ? m_contexte : menu == 0 && executable() ? m_fichier_rs : menu >= 0 ? menus[menu].m : NULL; }
static int fin_menu(const struct entree *e) { return !e->texte && e->action == A_NOUVEAU; }
static int menu_l(void) { return 260; }
static int menu_h(const struct entree *e) { int h = 12; for (; !fin_menu(e); e++) h += e->texte ? 30 : 9; return h; }
static int onglet_x(int i) { int x = 6; for (int k = 0; k < i; k++) x += atelier_largeur(&p13, menus[k].nom) + 22; return x; }
static int sur_onglet(int x, int y)
{ if (y >= 0 && y < MENU_H) for (int i = 0; i < 3; i++) if (x >= onglet_x(i) && x < onglet_x(i + 1 > 2 ? 2 : i + 1) + (i == 2 ? atelier_largeur(&p13, menus[2].nom) + 22 : 0)) return i; return -1; }

static int possible(enum action a)
{
    switch (a) {
    case A_ANNULER: return champ == &doc && histo.courant > 0;
    case A_RETABLIR: return champ == &doc && histo.courant < histo.n;
    case A_COUPER: case A_COPIER: case A_SUPPRIMER: return ed_choisi(champ);
    case A_COLLER: return copie_locale != NULL;
    case A_SUIVANT: case A_PRECEDENT: return quoi.n > 0;
    case A_PLUS: return zoom < 4;
    case A_MOINS: return zoom > 0;
    case A_EXECUTER: return executable();
    default: return 1;
    }
}

static int menu_sous(int x, int y)
{
    const struct entree *e = menu_ouvert();
    if (!e || x < menu_x || x >= menu_x + menu_l()) return -1;
    int h = menu_y + 6;
    for (int i = 0; !fin_menu(e + i); i++) {
        int n = e[i].texte ? 30 : 9;
        if (y >= h && y < h + n) return e[i].texte ? i : -1;
        h += n;
    }
    return -1;
}

static void ouvre_menu(int m, int x, int y)
{
    menu = m; menu_survol = -1;
    int h = menu_h(menu_ouvert());
    menu_x = x + menu_l() > vw - 4 ? vw - 4 - menu_l() : x;
    menu_y = y + h > vh - 4 ? vh - 4 - h : y;
    if (menu_x < 0) menu_x = 0;
    if (menu_y < 0) menu_y = 0;
}

static void carte(int x, int y, int l, int h)
{
    struct at_toile t = toile();
    at_pave(&t, x - 3, y - 1, l + 6, h + 7, 11, 0, 40);
    at_pave(&t, x, y, l, h, 8, AT_CARTE, 255);
    at_contour(&t, x, y, l, h, 8, AT_VOILE, 40);
}

static void dessine_menu(void)
{
    struct at_toile t = toile();
    const struct entree *e = menu_ouvert();
    if (!e) return;
    carte(menu_x, menu_y, menu_l(), menu_h(e));
    int y = menu_y + 6;
    for (int i = 0; !fin_menu(e + i); i++) {
        if (!e[i].texte) { at_pave(&t, menu_x + 8, y + 4, menu_l() - 16, 1, 0, AT_VOILE, 34); y += 9; continue; }
        int ok = possible(e[i].action);
        if (i == menu_survol && ok) at_pave(&t, menu_x + 5, y, menu_l() - 10, 30, 5, AT_VOILE, 28);
        uint32_t c = ok ? AT_ENCRE : AT_TENUE;
        int coche = (e[i].action == A_RENVOI && renvoi) || (e[i].action == A_ETAT && barre_etat);
        if (coche) at_pave(&t, menu_x + 14, y + 11, 8, 8, 4, AT_ACCENT, 255);
        mot(&p13, menu_x + 30, y + 7, e[i].texte, c);
        mot(&p12, menu_x + menu_l() - 14 - atelier_largeur(&p12, e[i].touches), y + 8, e[i].touches, AT_TENUE);
        y += 30;
    }
}

/* Un champ d'une ligne : la meme edition que la page. */
static void dessine_champ(struct ed_texte *e, int x, int y, int l, const char *invite)
{
    struct at_toile t = toile();
    int actif = champ == e;
    at_champ(&t, x, y, l, 30, actif);
    /* Le defilement garde le curseur dans le champ. */
    size_t d = 0;
    while (d < e->c && atelier_largeur_n(&p13, e->t + d, e->c - d) > l - 24) d = ed_suiv(e, d);
    if (actif && ed_choisi(e)) {
        size_t de = ed_debut(e) < d ? d : ed_debut(e);
        int a = atelier_largeur_n(&p13, e->t + d, de - d), b = atelier_largeur_n(&p13, e->t + d, ed_fin(e) - d);
        if (b > l - 20) b = l - 20;
        boite(x + 10 + a, y + 5, b - a, 20, at__claire ? choix_clair : choix_sombre);
    }
    if (e->n) at_ecrit(&t, &p13, x + 10, y + 7, e->t + d, AT_ENCRE, 0, x + l - 8);
    else at_ecrit(&t, &p13, x + 10, y + 7, invite, AT_TENUE, 0, x + l - 8);
    if (actif && !ed_choisi(e) && curseur_visible) boite(x + 10 + atelier_largeur_n(&p13, e->t + d, e->c - d), y + 6, 1, 18, AT_ENCRE);
}
static size_t champ_sous(const struct ed_texte *e, int x)
{
    size_t i = 0;
    while (i < e->n) { size_t s = ed_suiv(e, i); if (atelier_largeur_n(&p13, e->t, i) + atelier_largeur_n(&p13, e->t + i, s - i) / 2 > x) break; i = s; }
    return i;
}

static int champ_l(void) { int l = vw - 330; return l > 340 ? 340 : l < 100 ? 100 : l; }

static void dessine_recherche(void)
{
    struct at_toile t = toile();
    int h = CHERCHE_H * (remplace_ouvert ? 2 : 1), x = 12 + champ_l() + 8, y = MENU_H;
    boite(0, y, vw, h, AT_LATERAL);
    at_pave(&t, 0, y + h - 1, vw, 1, 0, AT_VOILE, 28);
    dessine_champ(&quoi, 12, y + 7, champ_l(), "Rechercher");
    size_t rang, n = ed_compte(&doc, &quoi, &rang);
    char s[48];
    at_bouton(&t, &p12, x, y + 7, 34, 30, "<", quoi.n ? AT_NORMAL : AT_INACTIF);
    at_bouton(&t, &p12, x + 38, y + 7, 34, 30, ">", quoi.n ? AT_NORMAL : AT_INACTIF);
    if (!quoi.n) s[0] = 0;
    else if (!n) snprintf(s, sizeof s, "Aucun r\xc3\xa9sultat");
    else if (rang) snprintf(s, sizeof s, "%zu sur %zu", rang, n);
    else snprintf(s, sizeof s, "%zu r\xc3\xa9sultat%s", n, n > 1 ? "s" : "");
    mot(&p12, x + 84, y + 15, s, quoi.n && !n ? AT_DANGER : AT_DOUCE);
    at_bouton(&t, &p13, vw - 44, y + 7, 32, 30, "\xc3\x97", AT_NORMAL);
    if (!remplace_ouvert) return;
    y += CHERCHE_H;
    dessine_champ(&par, 12, y + 3, champ_l(), "Remplacer par");
    at_bouton(&t, &p12, x, y + 3, 90, 30, "Remplacer", n ? AT_NORMAL : AT_INACTIF);
    at_bouton(&t, &p12, x + 96, y + 3, 110, 30, "Tout remplacer", n ? AT_NORMAL : AT_INACTIF);
}

/* --- dialogue de fichier ---------------------------------------------------------- */

struct fiche { char nom[256]; int dossier; };
static struct fiche fiches[512];
static int nfiches, fiche_haut, fiche_choisie = -1;
static char dossier[512];

static int ordre(const void *a, const void *b)
{
    const struct fiche *x = a, *y = b;
    if (x->dossier != y->dossier) return y->dossier - x->dossier;
    return strcasecmp(x->nom, y->nom);
}
static void lit_dossier(void)
{
    nfiches = 0; fiche_haut = 0; fiche_choisie = -1;
    DIR *d = opendir(dossier);
    if (!d) { snprintf(message, sizeof message, "Dossier illisible : %s", strerror(errno)); return; }
    struct dirent *e;
    while ((e = readdir(d)) && nfiches < 512) {
        if (e->d_name[0] == '.') continue;
        char c[800];
        struct stat st;
        snprintf(c, sizeof c, "%s/%s", dossier, e->d_name);
        if (stat(c, &st) != 0) continue;
        struct fiche *f = &fiches[nfiches++];
        snprintf(f->nom, sizeof f->nom, "%s", e->d_name);
        f->dossier = S_ISDIR(st.st_mode);
    }
    closedir(d);
    qsort(fiches, (size_t)nfiches, sizeof *fiches, ordre);
}
static void va_dossier(const char *n)
{
    char c[800];
    if (!strcmp(n, "..")) { char *s = strrchr(dossier, '/'); if (s) { if (s == dossier) s++; *s = 0; } }
    else {
        snprintf(c, sizeof c, "%s%s%s", dossier, strcmp(dossier, "/") ? "/" : "", n);
        snprintf(dossier, sizeof dossier, "%.500s", c);
    }
    lit_dossier();
}
static void ouvre_dialogue(enum dialogue d)
{
    dialogue = d;
    char reel[512];
    int n = (int)(nom_fichier() - chemin);
    snprintf(dossier, sizeof dossier, "%.*s", n > 1 ? n - 1 : 1, n ? chemin : ".");
    if (dossier[0] != '/' && getcwd(reel, sizeof reel)) snprintf(dossier, sizeof dossier, "%s", reel);
    lit_dossier();
    snprintf(nom.t, nom.max, "%s", d == D_SOUS ? nom_fichier() : "");
    nom.n = strlen(nom.t);
    /* Le nom sans son extension est choisi : on tape par-dessus. */
    char *p = strrchr(nom.t, '.');
    nom.a = 0; nom.c = p && p > nom.t ? (size_t)(p - nom.t) : nom.n;
    champ = &nom;
}
static void ferme_dialogue(void) { dialogue = D_AUCUN; champ = &doc; }

static void boite_dialogue(int *x, int *y, int *l, int *h)
{
    *l = vw - 40 < 560 ? vw - 40 : 560; *h = vh - 40 < 420 ? vh - 40 : 420;
    if (dialogue == D_PERDRE) { *l = vw - 40 < 440 ? vw - 40 : 440; *h = 150; }
    *x = (vw - *l) / 2; *y = (vh - *h) / 2;
}
static int fiches_visibles(int h) { int n = (h - 148) / 28; return n > 1 ? n : 1; }

static void valide_dialogue(void)
{
    char c[800];
    struct stat st;
    if (!nom.n) return;
    if (nom.t[0] == '/') snprintf(c, sizeof c, "%s", nom.t);
    else snprintf(c, sizeof c, "%s%s%s", dossier, strcmp(dossier, "/") ? "/" : "", nom.t);
    if (stat(c, &st) == 0 && S_ISDIR(st.st_mode)) { snprintf(dossier, sizeof dossier, "%.500s", c); lit_dossier(); nom.t[0] = 0; nom.n = nom.c = nom.a = 0; return; }
    if (strlen(c) >= sizeof chemin) { snprintf(message, sizeof message, "Nom trop long"); return; }
    if (dialogue == D_OUVRIR) {
        if (access(c, R_OK) != 0) { snprintf(message, sizeof message, "Ouverture impossible : %s", strerror(errno)); return; }
        choisit_chemin(c);
        ferme_dialogue();
        charge(1);
        return;
    }
    char ancien[512], b[800];
    int seule = lecture_seule, existe = stat(c, &st) == 0;
    /* Remplacer un autre fichier se confirme en validant deux fois. */
    static char confirme[800];
    if (existe && strcmp(c, chemin) && strcmp(c, confirme)) {
        snprintf(confirme, sizeof confirme, "%s", c);
        snprintf(message, sizeof message, "Ce fichier existe : validez encore pour le remplacer");
        return;
    }
    confirme[0] = 0;
    if (seule) { snprintf(message, sizeof message, "Le document n'est pas complet : enregistrement refus\xc3\xa9"); return; }
    chemin_brouillon(b, sizeof b);
    snprintf(ancien, sizeof ancien, "%s", chemin);
    choisit_chemin(c);
    if (enregistre()) { unlink(b); ferme_dialogue(); if (apres != A_RIEN) { enum action a = apres; apres = A_RIEN; agit(a); } }
    else choisit_chemin(ancien);
}

static void dessine_dialogue(void)
{
    struct at_toile t = toile();
    int x, y, l, h;
    boite_dialogue(&x, &y, &l, &h);
    at_pave(&t, 0, 0, vw, vh, 0, 0, 90);
    at__nombre = 0;                     /* les boutons du dessous sont morts */
    at__dessus = -1;
    carte(x, y, l, h);
    if (dialogue == D_PERDRE) {
        char s[600];
        mot(&p13, x + 20, y + 20, "Notes", AT_DOUCE);
        snprintf(s, sizeof s, "Enregistrer les modifications de %s ?", nom_fichier());
        at_ecrit_court(&t, &polices[2], x + 20, y + 48, s, AT_ENCRE, 0, x + l - 20);
        at_bouton(&t, &p13, x + 20, y + h - 46, 110, 32, "Enregistrer", AT_PRINCIPAL);
        at_bouton(&t, &p13, x + 138, y + h - 46, 150, 32, "Ne pas enregistrer", AT_NORMAL);
        at_bouton(&t, &p13, x + l - 110, y + h - 46, 90, 32, "Annuler", AT_NORMAL);
        return;
    }
    mot(&polices[2], x + 20, y + 16, dialogue == D_OUVRIR ? "Ouvrir" : "Enregistrer sous", AT_ENCRE);
    at_bouton(&t, &p13, x + 20, y + 44, 90, 28, "Remonter", AT_NORMAL);
    at_ecrit_court(&t, &p13, x + 122, y + 50, dossier, AT_DOUCE, 0, x + l - 20);
    int n = fiches_visibles(h), ly = y + 82;
    boite(x + 20, ly, l - 40, n * 28, AT_CONTENU);
    for (int i = 0; i < n && fiche_haut + i < nfiches; i++) {
        const struct fiche *f = &fiches[fiche_haut + i];
        int fy = ly + i * 28;
        if (fiche_haut + i == fiche_choisie) at_pave(&t, x + 22, fy + 1, l - 44, 26, 5, AT_ACCENT, 90);
        at_pave(&t, x + 32, fy + (f->dossier ? 9 : 7), f->dossier ? 14 : 11, f->dossier ? 11 : 14, 2, f->dossier ? 0xffb340 : AT_TENUE, 255);
        at_ecrit_court(&t, &p13, x + 56, fy + 6, f->nom, AT_ENCRE, 0, x + l - 30);
    }
    dessine_champ(&nom, x + 20, y + h - 46, l - 40 - 240, "Nom du fichier");
    at_bouton(&t, &p13, x + l - 232, y + h - 46, 110, 30, dialogue == D_OUVRIR ? "Ouvrir" : "Enregistrer", nom.n ? AT_PRINCIPAL : AT_INACTIF);
    at_bouton(&t, &p13, x + l - 114, y + h - 46, 94, 30, "Annuler", AT_NORMAL);
}

/* --- la page ----------------------------------------------------------------------- */

static int cx, cy, ch;                  /* le curseur dessine */

static void dessine_page(void)
{
    struct at_toile t = toile();
    int y = page_y() + 6, h = ligne_h();
    uint32_t choix = at__claire ? choix_clair : choix_sombre;
    size_t de = ed_debut(&doc), a = ed_fin(&doc), n = visibles();
    met_en_page();
    if (haut > haut_max()) haut = haut_max();
    cx = -1;
    for (size_t r = haut; r < nrangs && r < haut + n; r++, y += h) {
        const struct rang *q = &rangs[r];
        int x0 = MARGE - gauche;
        if (a > de && de <= q->f && a > q->d) {
            int g = de > q->d ? abscisse(q->d, de) : 0;
            int d = abscisse(q->d, a < q->f ? a : q->f);
            if (a > q->f && doc.t[q->f] == '\n') d += 6;    /* le saut de ligne choisi se voit */
            boite(x0 + g < 0 ? 0 : x0 + g, y, d - g + (x0 + g < 0 ? x0 + g : 0), h, choix);
        }
        size_t i = q->d;
        int x = 0;
        while (i < q->f) {                                  /* morceaux entre tabulations */
            size_t s = i;
            while (s < q->f && doc.t[s] != '\t') s++;
            atelier_texte_n(POL, fond, aw * 4, (uint32_t)vw, (uint32_t)vh, x0 + x, y + (h - tailles[zoom]) / 2 - 2,
                            doc.t + i, s - i, AT_ENCRE, 0, vw - ASCENSEUR);
            x += abscisse(i, s);
            if (s < q->f) x += avance('\t', x), s++;
            i = s;
        }
    }
    size_t r = rang_de(doc.c);
    if (r >= haut && r < haut + n) {
        cx = MARGE - gauche + abscisse(rangs[r].d, doc.c);
        cy = page_y() + 6 + (int)(r - haut) * h; ch = h;
        if (champ == &doc && curseur_visible && cx < vw - ASCENSEUR) boite(cx, cy, 1, ch, AT_ENCRE);
    }
    if (nrangs > n) {
        int hp = page_h(), t0 = page_y() + 4, hb = (int)((size_t)hp * n / nrangs);
        if (hb < 28) hb = 28;
        int by = t0 + (int)((size_t)(hp - hb) * haut / haut_max());
        int vif = sx >= vw - ASCENSEUR - 4 && sy > page_y();
        at_pave(&t, vw - (vif ? 10 : 7), by, vif ? 8 : 4, hb, 4, AT_VOILE, 110);
    }
}

static size_t car_doc(void)
{
    static unsigned long v; static size_t n;
    if (v != doc.version) { v = doc.version; n = 0; for (size_t i = 0; i < doc.n; i++) n += !ed_suite(&doc, i); }
    return n;
}

static void dessine_etat(void)
{
    struct at_toile t = toile();
    int y = vh - ETAT_H;
    char s[160];
    boite(0, y, vw, ETAT_H, AT_LATERAL);
    at_pave(&t, 0, y, vw, 1, 0, AT_VOILE, 28);
    size_t l = 1, col = 1, d = ed_debut_ligne(&doc, doc.c), choisis = 0;
    for (size_t i = 0; i < d; i++) l += doc.t[i] == '\n';
    for (size_t i = d; i < doc.c; i++) col += !ed_suite(&doc, i);
    for (size_t i = ed_debut(&doc); i < ed_fin(&doc); i++) choisis += !ed_suite(&doc, i);
    snprintf(s, sizeof s, "Ln %zu, Col %zu", l, col);
    mot(&p12, 14, y + 7, s, AT_DOUCE);
    if (choisis) snprintf(s, sizeof s, "%zu sur %zu caract\xc3\xa8res", choisis, car_doc());
    else snprintf(s, sizeof s, "%zu caract\xc3\xa8re%s", car_doc(), car_doc() > 1 ? "s" : "");
    at_pave(&t, 128, y + 7, 1, 14, 0, AT_VOILE, 40);
    mot(&p12, 140, y + 7, s, AT_DOUCE);
    int x = 156 + atelier_largeur(&p12, s);
    int larges = vw > 640;
    if (message[0]) at_ecrit_court(&t, &p12, x + 12, y + 7, message, AT_ACCENT, 0, larges ? vw - 270 : vw - 8);
    if (!larges) return;
    snprintf(s, sizeof s, "%d %%", tailles[zoom] * 100 / 14);
    at_pave(&t, vw - 262, y + 7, 1, 14, 0, AT_VOILE, 40);
    mot(&p12, vw - 250, y + 7, s, AT_DOUCE);
    at_pave(&t, vw - 196, y + 7, 1, 14, 0, AT_VOILE, 40);
    mot(&p12, vw - 184, y + 7, crlf ? "Windows (CRLF)" : "Unix (LF)", AT_DOUCE);
    at_pave(&t, vw - 72, y + 7, 1, 14, 0, AT_VOILE, 40);
    mot(&p12, vw - 60, y + 7, "UTF-8", AT_DOUCE);
}

static int sortie_rangs(void) { int n = (sortie_h() - 36) / 18; return n > 1 ? n : 1; }
static int sortie_max(void)
{
    int n = 0;
    for (size_t i = 0; i < sortie_n; i++) n += sortie[i] == '\n' || i + 1 == sortie_n;
    return n > sortie_rangs() ? n - sortie_rangs() : 0;
}

static void dessine_sortie(void)
{
    struct at_toile t = toile();
    int y = sortie_y(), fin = y + sortie_h(), rang = 0;
    char s[512];
    boite(0, y, vw, fin - y, AT_LATERAL);
    at_pave(&t, 0, y, vw, 1, 0, AT_VOILE, 28);
    if (sortie_fd >= 0) snprintf(s, sizeof s, "Programme en cours");
    else if (!sortie_statut) snprintf(s, sizeof s, "Programme termin\xc3\xa9");
    else if (sortie_statut < 128) snprintf(s, sizeof s, "Programme termin\xc3\xa9 avec une erreur");
    else snprintf(s, sizeof s, "Programme arr\xc3\xaat\xc3\xa9");
    mot(&p13, 14, y + 8, s, sortie_fd < 0 && sortie_statut ? AT_ACCENT : AT_ENCRE);
    const char *aide = "\xc3\x89""chap : fermer";
    mot(&p12, vw - 14 - atelier_largeur(&p12, aide), y + 9, aide, AT_TENUE);
    y += 30;
    if (sortie_fd < 0 && !sortie_n) mot(&p13, 14, y, "Rien n'a \xc3\xa9t\xc3\xa9 affich\xc3\xa9.", AT_DOUCE);
    for (size_t i = 0; i < sortie_n && y + 18 <= fin; rang++) {
        size_t d = i;
        while (i < sortie_n && sortie[i] != '\n') i++;
        if (rang >= sortie_haut) {
            snprintf(s, sizeof s, "%.*s", (int)(i - d), sortie + d);
            at_ecrit_court(&t, &p13, 14, y, s, AT_ENCRE, 0, vw - 14);
            y += 18;
        }
        i++;
    }
}

static void publie(int x, int y, int l, int h)
{
    if (x < 0) { l += x; x = 0; }
    if (y < 0) { h += y; y = 0; }
    if (x + l > vw) l = vw - x;
    if (y + h > vh) h = vh - y;
    if (l <= 0 || h <= 0) return;
    for (int j = y; j < y + h; j++)
        memcpy(surf + (size_t)j * stride + (size_t)x * 4, fond + (size_t)j * aw + (size_t)x, (size_t)l * 4);
    uint8_t f[24];
    put32(f, 1); put32(f + 4, 0); put32(f + 8, (uint32_t)x); put32(f + 12, (uint32_t)y);
    put32(f + 16, (uint32_t)l); put32(f + 20, (uint32_t)h);
    envoie(G_TRAME, f, 24);
}

static void dessine(int curseur_seul)
{
    if (vw < 60 || vh < 90) return;
    at_debut();
    boite(0, 0, vw, vh, AT_CONTENU);
    dessine_page();
    boite(0, 0, vw, MENU_H, AT_LATERAL);
    struct at_toile t = toile();
    for (int i = 0; i < 3; i++) {
        int l = atelier_largeur(&p13, menus[i].nom) + 18;
        if (menu == i || (menu < 0 && dialogue == D_AUCUN && sur_onglet(sx, sy) == i)) at_pave(&t, onglet_x(i), 4, l, MENU_H - 8, 5, AT_VOILE, 30);
        mot(&p13, onglet_x(i) + 9, 9, menus[i].nom, AT_ENCRE);
    }
    at_pave(&t, 0, MENU_H - 1, vw, 1, 0, AT_VOILE, 28);
    if (cherche_ouvert) dessine_recherche();
    if (sortie_ouverte) dessine_sortie();
    if (barre_etat) dessine_etat();
    dessine_menu();
    if (dialogue != D_AUCUN) dessine_dialogue();
    if (curseur_seul && champ == &doc && menu < 0) { if (cx >= 0) publie(cx - 1, cy, 3, ch); }
    else publie(0, 0, vw, vh);
    titre();
}

/* --- actions ------------------------------------------------------------------------ */

static void cherche(int arriere)
{
    long i = ed_cherche(&doc, &quoi, arriere ? (ed_debut(&doc) ? ed_debut(&doc) - 1 : doc.n) : ed_fin(&doc), arriere);
    if (i < 0) return;
    doc.a = (size_t)i; doc.c = (size_t)i + quoi.n;
    suit();
}

static void ouvre_recherche(int remplace)
{
    cherche_ouvert = 1; remplace_ouvert = remplace;
    size_t n = ed_fin(&doc) - ed_debut(&doc);
    if (n && n <= quoi.max && !memchr(doc.t + ed_debut(&doc), '\n', n)) { quoi.a = 0; quoi.c = quoi.n; ed_insere(&quoi, doc.t + ed_debut(&doc), n); }
    champ = &quoi; quoi.a = 0; quoi.c = quoi.n;
}

static int garde(enum action a)
{
    if (!sale()) return 0;
    apres = a; dialogue = D_PERDRE;
    return 1;
}

static void agit(enum action a)
{
    menu = -1;
    if (!possible(a)) return;
    message[0] = 0;
    voulu = -1;
    int modifie = lecture_seule && champ == &doc;
    switch (a) {
    case A_NOUVEAU: {
        if (garde(a)) return;
        char c[600];
        struct stat st;
        /* Un nom libre a cote du document courant. */
        for (int i = 0; i < 1000; i++) {
            char n[40];
            if (i) snprintf(n, sizeof n, "Sans titre %d.txt", i + 1); else snprintf(n, sizeof n, "Sans titre.txt");
            snprintf(c, sizeof c, "%.*s%s", (int)(nom_fichier() - chemin), chemin, n);
            if (stat(c, &st) != 0) break;
        }
        if (strlen(c) < sizeof chemin) { choisit_chemin(c); charge(0); }
        break;
    }
    case A_OUVRIR: if (!garde(a)) ouvre_dialogue(D_OUVRIR); return;
    case A_RECHARGER: if (!garde(a)) charge(0); break;
    case A_ENREGISTRER: enregistre(); break;
    case A_SOUS: ouvre_dialogue(D_SOUS); return;
    case A_QUITTER: if (!garde(a)) quitte(); return;
    case A_ANNULER: ed_annule(&doc); break;
    case A_RETABLIR: ed_retablit(&doc); break;
    case A_COUPER: copie(champ); if (!modifie) { ed_ferme(champ); ed_insere(champ, "", 0); } break;
    case A_COPIER: copie(champ); return;
    case A_COLLER: if (!modifie) colle(champ); break;
    case A_SUPPRIMER: if (!modifie) ed_insere(champ, "", 0); break;
    case A_CHERCHER: ouvre_recherche(0); return;
    case A_REMPLACER: ouvre_recherche(1); return;
    case A_SUIVANT: cherche(0); return;
    case A_PRECEDENT: cherche(1); return;
    case A_TOUT: champ->a = 0; champ->c = champ->n; return;
    case A_DATE: {
        char s[40];
        time_t m = time(NULL);
        struct tm d;
        if (localtime_r(&m, &d) && !modifie) { ed_ferme(champ); ed_insere(champ, s, strftime(s, sizeof s, "%H:%M %d/%m/%Y", &d)); }
        break;
    }
    case A_PLUS: zoom++; break;
    case A_MOINS: zoom--; break;
    case A_NEUTRE: zoom = 2; break;
    case A_ETAT: barre_etat = !barre_etat; break;
    case A_RENVOI: renvoi = !renvoi; gauche = 0; break;
    case A_EXECUTER: execute(); break;
    default: return;
    }
    suit();
}

static void reponse_perdre(int r)               /* 0 enregistrer, 1 perdre, 2 annuler */
{
    enum action a = apres;
    ferme_dialogue();
    apres = A_RIEN;
    if (r == 2 || (r == 0 && !enregistre())) return;
    if (r == 1) {
        char b[800];
        chemin_brouillon(b, sizeof b);
        unlink(b);
        version_sure = version_brouillon = doc.version;
    }
    agit(a);
}

static void remplace(int tout)
{
    size_t rang, n;
    if (lecture_seule) return;
    if (tout) { n = ed_remplace_tout(&doc, &quoi, &par); snprintf(message, sizeof message, "%zu remplacement%s", n, n > 1 ? "s" : ""); }
    else { ed_compte(&doc, &quoi, &rang); if (rang) { ed_ferme(&doc); ed_insere(&doc, par.t, par.n); ed_ferme(&doc); } cherche(0); }
    suit();
}

static enum action raccourci(uint32_t code, uint32_t u, uint32_t m)
{
    if (code == T_FONCTION) {
        if (u == 2) return A_ENREGISTRER;
        if (u == 3) return !quoi.n ? A_CHERCHER : m & M_MAJ ? A_PRECEDENT : A_SUIVANT;
        if (u == 5) return A_DATE;
        if (u == 9) return A_EXECUTER;
    }
    if (code != T_CAR || !(m & M_CTRL) || (m & (M_ALT | M_ALTGR))) return A_RIEN;
    if (u >= 'A' && u <= 'Z') u += 32;
    switch (u) {
    case 'n': return A_NOUVEAU; case 'o': return A_OUVRIR; case 'r': return A_RECHARGER; case 'q': case 'w': return A_QUITTER;
    case 's': return m & M_MAJ ? A_SOUS : A_ENREGISTRER;
    case 'z': return m & M_MAJ ? A_RETABLIR : A_ANNULER; case 'y': return A_RETABLIR;
    case 'x': return A_COUPER; case 'c': return A_COPIER; case 'v': return A_COLLER; case 'a': return A_TOUT;
    case 'f': return A_CHERCHER; case 'h': return A_REMPLACER; case 'g': return A_SUIVANT;
    /* « 0 » demande Maj en AZERTY : la touche seule porte un « a » accent. */
    case '+': case '=': return A_PLUS; case '-': return A_MOINS; case '0': case 0xe0: return A_NEUTRE;
    }
    return A_RIEN;
}

static void touche_menu(uint32_t code)
{
    const struct entree *e = menu_ouvert();
    int n = 0;
    while (!fin_menu(e + n)) n++;
    if (code == T_ECHAP) { menu = -1; return; }
    if (code == T_ENTREE && menu_survol >= 0) { agit(e[menu_survol].action); return; }
    if (menu < 3 && (code == T_GAUCHE || code == T_DROITE)) {
        int m = (menu + (code == T_GAUCHE ? 2 : 1)) % 3;
        ouvre_menu(m, onglet_x(m), MENU_H);
        return;
    }
    if (code != T_HAUT && code != T_BAS) return;
    do menu_survol = code == T_BAS ? (menu_survol + 1) % n : (menu_survol <= 0 ? n : menu_survol) - 1;
    while (!e[menu_survol].texte);
}

static void touche(uint32_t code, uint32_t u, uint32_t mods)
{
    if (menu >= 0) { touche_menu(code); return; }
    if (dialogue == D_PERDRE) {
        if (code == T_ENTREE) reponse_perdre(0);
        else if (code == T_ECHAP) reponse_perdre(2);
        return;
    }
    enum action a = raccourci(code, u, mods);
    if (dialogue != D_AUCUN) {
        if (code == T_ECHAP) { ferme_dialogue(); apres = A_RIEN; }
        else if (code == T_ENTREE) valide_dialogue();
        else if ((code == T_HAUT || code == T_BAS) && nfiches) {
            int h, x;
            fiche_choisie += code == T_BAS ? 1 : -1;
            if (fiche_choisie < 0) fiche_choisie = 0;
            if (fiche_choisie >= nfiches) fiche_choisie = nfiches - 1;
            boite_dialogue(&x, &x, &x, &h);
            if (fiche_choisie < fiche_haut) fiche_haut = fiche_choisie;
            if (fiche_choisie >= fiche_haut + fiches_visibles(h)) fiche_haut = fiche_choisie - fiches_visibles(h) + 1;
            nom.a = 0; nom.c = nom.n;
            ed_insere(&nom, fiches[fiche_choisie].nom, strlen(fiches[fiche_choisie].nom));
        }
        else if (a == A_COUPER || a == A_COPIER || a == A_COLLER || a == A_TOUT) agit(a);
        else ed_touche(&nom, code, u, mods);
        return;
    }
    if (a != A_RIEN) { agit(a); return; }
    if (champ != &doc) {                        /* rechercher, remplacer */
        if (code == T_ECHAP) { cherche_ouvert = 0; champ = &doc; }
        else if (code == T_ENTREE) { if (champ == &par) remplace(0); else cherche(mods & M_MAJ); }
        else if (code == T_TAB) { if (remplace_ouvert) champ = champ == &quoi ? &par : &quoi; }
        else if (ed_touche(champ, code, u, mods) > 0 && champ == &quoi && quoi.n && (code == T_CAR || code == T_RETOUR || code == T_SUPPR)) {
            long i = ed_cherche(&doc, &quoi, ed_debut(&doc), 0);        /* au fil de la frappe */
            if (i >= 0) { doc.a = (size_t)i; doc.c = (size_t)i + quoi.n; suit(); }
        }
        return;
    }
    long page = (long)visibles() > 1 ? (long)visibles() - 1 : 1;
    int ecrit = code == T_CAR || code == T_ENTREE || code == T_TAB || code == T_RETOUR || code == T_SUPPR, r = 1;
    if (ecrit && lecture_seule) { snprintf(message, sizeof message, "Lecture seule"); return; }
    met_en_page();
    const struct rang *q = &rangs[rang_de(doc.c)];
    int garde_x = 0, etend = mods & M_MAJ;
    if (ecrit) message[0] = 0;
    switch (code) {
    case T_HAUT: vertical(-1, etend); garde_x = 1; break;
    case T_BAS: vertical(1, etend); garde_x = 1; break;
    case T_PAGE_HAUT: vertical(-page, etend); garde_x = 1; break;
    case T_PAGE_BAS: vertical(page, etend); garde_x = 1; break;
    case T_ENTREE: r = ed_insere(&doc, "\n", 1) ? 1 : -1; break;
    case T_TAB: r = ed_insere(&doc, "\t", 1) ? 1 : -1; break;
    case T_DEBUT: if (mods & M_CTRL) ed_touche(&doc, code, u, mods); else { ed_ferme(&doc); ed_va(&doc, q->d, etend); } break;
    case T_FIN:
        if (mods & M_CTRL) ed_touche(&doc, code, u, mods);
        else {
            int replie = q + 1 < rangs + nrangs && q[1].d == q->f && q->f > q->d;
            ed_ferme(&doc); ed_va(&doc, replie ? ed_prec(&doc, q->f) : q->f, etend);
        }
        break;
    case T_ECHAP: if (sortie_ouverte) ferme_sortie(); else if (cherche_ouvert) cherche_ouvert = 0; else ed_va(&doc, doc.c, 0); return;
    case T_MENU: ouvre_menu(3, cx > 0 ? cx : MARGE, cy + ch); return;
    default: r = ed_touche(&doc, code, u, mods); break;
    }
    if (r < 0) snprintf(message, sizeof message, "Document plein (2 Mio)");
    if (!garde_x) voulu = -1;
    suit();
}

/* --- souris --------------------------------------------------------------------------- */

enum { P_RIEN, P_TEXTE, P_MOTS, P_ASCENSEUR, P_CHAMP };
static int prise, prise_y, clics;
static size_t prise_haut, mot_a, mot_c;
static uint64_t clic_ms;
static int clic_x, clic_y;

static size_t position(int x, int y)
{
    met_en_page();
    long r = (long)haut + (y - page_y() - 6 < 0 ? -1 : (y - page_y() - 6) / ligne_h());
    if (r < 0) r = 0;
    if ((size_t)r >= nrangs) r = (long)nrangs - 1;
    return sous(&rangs[r], x - MARGE + gauche);
}

static int dans(int x, int y, int bx, int by, int l, int h) { return x >= bx && y >= by && x < bx + l && y < by + h; }

static void clic_dialogue(int x, int y, int deux)
{
    int bx, by, l, h;
    boite_dialogue(&bx, &by, &l, &h);
    if (dialogue == D_PERDRE) {
        if (dans(x, y, bx + 20, by + h - 46, 110, 32)) reponse_perdre(0);
        else if (dans(x, y, bx + 138, by + h - 46, 150, 32)) reponse_perdre(1);
        else if (dans(x, y, bx + l - 110, by + h - 46, 90, 32)) reponse_perdre(2);
        return;
    }
    if (dans(x, y, bx + 20, by + 44, 90, 28)) va_dossier("..");
    else if (dans(x, y, bx + l - 232, by + h - 46, 110, 30)) valide_dialogue();
    else if (dans(x, y, bx + l - 114, by + h - 46, 94, 30)) { ferme_dialogue(); apres = A_RIEN; }
    else if (dans(x, y, bx + 20, by + h - 46, l - 280, 30)) ed_va(&nom, champ_sous(&nom, x - bx - 30), 0);
    else if (dans(x, y, bx + 20, by + 82, l - 40, fiches_visibles(h) * 28)) {
        int i = fiche_haut + (y - by - 82) / 28;
        if (i >= nfiches) return;
        fiche_choisie = i;
        if (fiches[i].dossier) { if (deux) va_dossier(fiches[i].nom); return; }
        nom.a = 0; nom.c = nom.n;
        ed_insere(&nom, fiches[i].nom, strlen(fiches[i].nom));
        if (deux) valide_dialogue();
    }
}

static void clic(int x, int y, int droit)
{
    uint64_t t = ms();
    clics = t - clic_ms < 400 && abs(x - clic_x) < 5 && abs(y - clic_y) < 5 && !droit ? clics % 3 + 1 : 1;
    clic_ms = t; clic_x = x; clic_y = y;
    if (menu >= 0) {
        int i = menu_sous(x, y), o = sur_onglet(x, y);
        const struct entree *e = menu_ouvert();
        if (i >= 0) { agit(e[i].action); return; }
        if (dans(x, y, menu_x, menu_y, menu_l(), menu_h(e))) return;
        int avant = menu;
        menu = -1;
        if (o >= 0 && o != avant) ouvre_menu(o, onglet_x(o), MENU_H);
        return;
    }
    if (dialogue != D_AUCUN) { clic_dialogue(x, y, clics == 2); return; }
    int o = sur_onglet(x, y);
    if (o >= 0) { ouvre_menu(o, onglet_x(o), MENU_H); return; }
    if (y < MENU_H || y >= sortie_y()) return;
    if (y < page_y()) {
        int bx = 12 + champ_l() + 8, y0 = MENU_H;
        if (dans(x, y, 12, y0, champ_l(), CHERCHE_H)) { champ = &quoi; ed_va(champ, champ_sous(champ, x - 22), 0); if (clics == 2) { quoi.a = 0; quoi.c = quoi.n; } }
        else if (dans(x, y, bx, y0 + 7, 34, 30)) cherche(1);
        else if (dans(x, y, bx + 38, y0 + 7, 34, 30)) cherche(0);
        else if (dans(x, y, vw - 44, y0 + 7, 32, 30)) { cherche_ouvert = 0; champ = &doc; }
        else if (remplace_ouvert) {
            y0 += CHERCHE_H;
            if (dans(x, y, 12, y0, champ_l(), CHERCHE_H)) { champ = &par; ed_va(champ, champ_sous(champ, x - 22), 0); }
            else if (dans(x, y, bx, y0 + 3, 90, 30)) remplace(0);
            else if (dans(x, y, bx + 96, y0 + 3, 110, 30)) remplace(1);
        }
        return;
    }
    champ = &doc;
    voulu = -1;
    ed_ferme(&doc);
    if (droit) {
        size_t i = position(x, y);
        if (i < ed_debut(&doc) || i >= ed_fin(&doc)) ed_va(&doc, i, 0);
        ouvre_menu(3, x, y);
        return;
    }
    if (x >= vw - ASCENSEUR && nrangs > visibles()) { prise = P_ASCENSEUR; prise_y = y; prise_haut = haut; return; }
    size_t i = position(x, y);
    if (clics == 1) { ed_va(&doc, i, 0); prise = P_TEXTE; }
    else if (clics == 2) { ed_choisit_mot(&doc, i); mot_a = doc.a; mot_c = doc.c; prise = P_MOTS; }
    else { doc.a = ed_debut_ligne(&doc, i); doc.c = ed_fin_ligne(&doc, i); if (doc.c < doc.n) doc.c++; }
}

static void glisse(int x, int y)
{
    if (prise == P_ASCENSEUR) {
        long pas = (long)(y - prise_y) * (long)nrangs / (page_h() > 0 ? page_h() : 1), h = (long)prise_haut + pas;
        haut = h < 0 ? 0 : (size_t)h > haut_max() ? haut_max() : (size_t)h;
    } else if (prise == P_TEXTE) { ed_va(&doc, position(x, y), 1); suit(); }
    else if (prise == P_MOTS) {
        size_t i = position(x, y);
        ed_choisit_mot(&doc, i);
        size_t a = doc.a < mot_a ? doc.a : mot_a, c = doc.c > mot_c ? doc.c : mot_c;
        if (i < mot_a) { doc.a = c; doc.c = a; } else { doc.a = a; doc.c = c; }
        suit();
    }
}

static void molette(int delta)
{
    if (dialogue == D_OUVRIR || dialogue == D_SOUS) {
        int x, h, m;
        boite_dialogue(&x, &x, &x, &h);
        m = nfiches - fiches_visibles(h);
        fiche_haut -= delta * 3;
        if (fiche_haut > m) fiche_haut = m;
        if (fiche_haut < 0) fiche_haut = 0;
        return;
    }
    if (sy >= sortie_y() && sortie_ouverte) {
        sortie_haut -= delta * 3;
        if (sortie_haut > sortie_max()) sortie_haut = sortie_max();
        if (sortie_haut < 0) sortie_haut = 0;
        return;
    }
    met_en_page();
    long h = (long)haut - (long)delta * 3;
    haut = h < 0 ? 0 : (size_t)h > haut_max() ? haut_max() : (size_t)h;
}

/* --- canal ------------------------------------------------------------------------------ */

static int pointeur(int x, int y, uint32_t b)
{
    static uint32_t avant;
    uint32_t appuis = b & ~avant;
    int change = 0, onglet = sur_onglet(sx, sy), bord = sx >= vw - ASCENSEUR - 4;
    avant = b;
    change |= at_survol(x, y);
    sx = x; sy = y;
    if (appuis & 3) { clic(x, y, !(appuis & 1)); change = 1; }
    else if (prise && (b & 1)) { glisse(x, y); change = 1; }
    if (!(b & 1)) prise = P_RIEN;
    if (menu >= 0) {
        int i = menu_sous(x, y), o = sur_onglet(x, y);
        if (o >= 0 && menu < 3 && o != menu) { ouvre_menu(o, onglet_x(o), MENU_H); change = 1; }
        else if (i != menu_survol && (i >= 0 || !dans(x, y, menu_x, menu_y, menu_l(), 9999))) { menu_survol = i; change = 1; }
    }
    return change || onglet != sur_onglet(x, y) || bord != (x >= vw - ASCENSEUR - 4);
}

static int pompe(void)
{
    static uint8_t rx[16384];
    static size_t plein;
    int redessine = 0;
    ssize_t lu = read(gui_fd, rx + plein, sizeof rx - plein);
    if (lu < 0 && errno == EINTR) return 0;
    if (lu <= 0) quitte();
    plein += (size_t)lu;
    size_t o = 0;
    while (o + 16 <= plein) {
        uint32_t n = get32(rx + o + 8);
        uint16_t genre = (uint16_t)(rx[o + 6] | (rx[o + 7] << 8));
        const uint8_t *c = rx + o + 16;
        if (n > CHARGE_MAX) { plein = 0; return redessine; }
        if (o + 16 + n > plein) break;
        unsigned long v = doc.version;
        if (genre == G_FERME) quitte();
        else if (genre == G_TOUCHE && n >= 20 && get32(c + 16)) {
            touche(get32(c + 4), get32(c + 12), get32(c + 8));
            derniere_entree = ms(); curseur_visible = 1; redessine = 1;
        } else if (genre == G_POINTEUR && n >= 16) {
            if (pointeur((int32_t)get32(c + 4), (int32_t)get32(c + 8), get32(c + 12))) {
                derniere_entree = ms(); curseur_visible = 1; redessine = 1;
            }
        } else if (genre == G_MOLETTE && n >= 8) { molette((int32_t)get32(c + 4)); redessine = 1; }
        else if (genre == G_COLLE) recoit_copie(c, n);
        else if (genre == G_FOCUS && n >= 8) { foyer = get32(c + 4) != 0; curseur_visible = foyer; derniere_entree = ms(); redessine = 1; }
        else if (genre == G_CONFIGURE && n >= 16) {
            uint32_t w = get32(c + 4), h = get32(c + 8);
            if (w && h && w <= aw && h <= ah && ((int)w != vw || (int)h != vh)) { vw = (int)w; vh = (int)h; menu = -1; suit(); }
            redessine = 1;
        }
        if (v != doc.version) derniere_edition = ms();
        o += 16 + n;
    }
    memmove(rx, rx + o, plein - o);
    plein -= o;
    return redessine;
}

int main(void)
{
    gui_fd = (int)env("BO_GUI_FD");
    int sfd = (int)env("BO_SURFACE_FD");
    aw = env("BO_SURFACE_WIDTH"); ah = env("BO_SURFACE_HEIGHT"); stride = env("BO_SURFACE_STRIDE");
    if (!gui_fd || !aw || !ah || stride < aw * 4) { fprintf(stderr, "NOTES_GUI environnement absent\n"); return 1; }
    surf = mmap(0, (size_t)stride * ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (surf == MAP_FAILED) { perror("NOTES_GUI mmap"); return 1; }
    fond = calloc((size_t)aw * ah, 4);
    doc.t = malloc(LIMITE + 1);
    if (!fond || !doc.t) return 1;
    doc.max = LIMITE; doc.h = &histo;
    police_ok = atelier_police_charge(&p12, 12) == 0 && atelier_police_charge(&p13, 13) == 0;
    for (int i = 0; i < 5; i++) police_ok &= atelier_police_charge(&polices[i], tailles[i]) == 0;
    struct sigaction s = { .sa_handler = sur_sigterm };
    sigaction(SIGTERM, &s, NULL);
    vw = aw < 900 ? (int)aw : 900; vh = ah < 600 ? (int)ah : 600;
    chemin_initial();
    charge(1);
    uint8_t hello[8]; put32(hello, BO_VERSION); put32(hello + 4, (uint32_t)getpid());
    envoie(G_HELLO, hello, 8);
    struct pollfd f = { gui_fd, POLLIN, 0 };
    if (poll(&f, 1, 200) > 0) pompe();
    dessine(0);
    fprintf(stderr, "NOTES_GUI_PRETE pid=%d fichier=%s durable=%d octets=%zu police=%d\n",
            (int)getpid(), chemin, durable, doc.n, police_ok);
    for (;;) {
        /* Le curseur clignote vingt secondes apres la derniere entree, puis
         * reste fixe : une fenetre au repos ne reveille plus la machine. */
        uint64_t t = ms();
        int clignote = foyer && t - derniere_entree < 20000, a_garder = doc.version != version_brouillon;
        struct pollfd deux[2] = { { gui_fd, POLLIN, 0 }, { sortie_fd, POLLIN, 0 } };  /* -1 : ignore */
        int r = poll(deux, 2, clignote ? 530 : a_garder ? 1500 : -1);
        if (finir) quitte();
        if (r > 0 && deux[1].revents) { lit_sortie(); dessine(0); if (!deux[0].revents) continue; }
        if (a_garder && ms() - derniere_edition >= 1500) brouillon();
        if (r > 0) { if (pompe()) dessine(0); }
        else if (r == 0 && foyer) { curseur_visible = clignote ? !curseur_visible : 1; dessine(1); }
    }
}
