/*
 * assistant-gui -- BOUCHAUD_ASSISTANT_V1 : la conversation avec le modele qui
 * tourne sur CETTE machine.
 *
 * Trois programmes, chacun son role : cette fenetre ; `bo-ota --recupere`, qui
 * telecharge le modele une seule fois et le verifie contre l'empreinte livree
 * dans l'image signee ; `assistant-moteur`, qui n'ouvre aucune connexion et ne
 * parle que par ses deux tubes. Fermer la fenetre rend toute la memoire.
 */
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/wait.h>

#include "client_gui.h"
#include "dialogue.h"

#include "../notes/edition.h"

#define PARTAGE "/usr/share/assistant/"
#define MOTEUR "/bin/assistant-moteur"
#define DOSSIER "/home/atelier/.assistant"
#define MODELE DOSSIER "/luth-2-2b-q4km.gguf"
#define PARTIEL MODELE ".partiel"
/* Deux : la memoire limite, pas le calcul. Mesure sur le Trigkey : 6 fils
 * ecrivent a peine plus vite et font tomber le bureau de 100 a 77 images/s. */
#define FILS "2"
#define BAS 74
#define HAUT 56

enum etape { ABSENT, TELECHARGE, REVEIL, PRET, REPOND, GESTE, PANNE };
static enum etape etape;
static char panne[160];

struct message { int moi; enum { MODELE_DIT, FICHE, FICHE_SEULE, RELEVE, FAIT } d_ou; struct texte t; };
/* La derniere fiche montree : le modele n'etait pas la, il faut le lui dire. */
static struct texte fiche_vue;
static struct message msgs[400];
static int n_msgs, defile, suit = 1, a_suite, relance;
static int entree = -1, sortie = -1; /* tubes vers et depuis le fils */
static pid_t fils = -1;
static unsigned long long fait, total = 1274397920ull;
static char *consigne, *fiches;
static char ligne_buf[256]; static size_t ligne_n;

static char champ_t[4001];
static struct ed_historique champ_h;
static struct ed_texte champ = { .t = champ_t, .max = 4000, .h = &champ_h };

static const char *const idees[] = {
    "Pourquoi mon ordinateur chauffe ?",
    "Écris un mail poli pour décaler un rendez-vous",
    "Comment empêcher une application d'aller sur Internet ?",
    "J'ai cliqué sur un lien bizarre, que faire ?",
    "Passe le bureau en mode sombre",
};
#define N_IDEES ((int)(sizeof idees / sizeof *idees))

struct zone { int x, y, l, h, quoi; };
enum { Z_ENVOI = 100, Z_ARRET, Z_NEUF, Z_INSTALLE, Z_COPIE, Z_MODELE, Z_OUVRE /* + rang dans dg_apps */ };
static const char *copie_dite;
static int gestes_dits;
static struct zone zones[16];
static int n_zones;
static void zone(int x, int y, int l, int h, int quoi) { if (n_zones < 16) zones[n_zones++] = (struct zone){ x, y, l, h, quoi }; }

static char *fichier(const char *chemin)
{
    struct texte x = {0};
    char b[4096]; ssize_t n;
    int f = open(chemin, O_RDONLY | O_CLOEXEC);
    tx_ajoute(&x, "", 0);
    if (f < 0) return x.t;
    while ((n = read(f, b, sizeof b)) > 0) tx_ajoute(&x, b, (size_t)n);
    close(f);
    return x.t;
}

/* --- le fils -------------------------------------------------------------------- */

static int lance(char *const argv[])
{
    int e[2], s[2];
    if (pipe2(e, O_CLOEXEC)) return 0;
    if (pipe2(s, O_CLOEXEC)) { close(e[0]); close(e[1]); return 0; }
    fils = fork();
    if (fils == 0) {
        dup2(e[0], 0); dup2(s[1], 1);
        signal(SIGPIPE, SIG_DFL);
        /* Le bureau et les autres applications passent devant. */
        setpriority(PRIO_PROCESS, 0, 10);
        execv(argv[0], argv);
        _exit(127);
    }
    close(e[0]); close(s[1]);
    if (fils < 0) { close(e[1]); close(s[0]); return 0; }
    entree = e[1]; sortie = s[0];
    fcntl(sortie, F_SETFL, O_NONBLOCK);
    return 1;
}

static int fin_du_fils(void)
{
    int st = 0;
    if (entree >= 0) close(entree);
    if (sortie >= 0) close(sortie);
    entree = sortie = -1;
    if (fils > 0) waitpid(fils, &st, 0);
    fils = -1;
    return WIFEXITED(st) ? WEXITSTATUS(st) : 128;
}

static void en_panne(const char *s) { etape = PANNE; snprintf(panne, sizeof panne, "%s", s); fprintf(stderr, "ASSISTANT_PANNE %s\n", s); }

static void reveille(void)
{
    static char *const argv[] = { MOTEUR, MODELE, FILS, 0 };
    a_suite = 0;
    if (lance(argv)) { etape = REVEIL; fprintf(stderr, "ASSISTANT_REVEIL pid=%d\n", (int)fils); }
    else en_panne("Le moteur n'a pas pu démarrer.");
}

static void telecharge(void)
{
    static char *const argv[] = { "/bin/bo-ota", "--recupere", PARTAGE "assistant.liste", DOSSIER, 0 };
    ligne_n = 0;
    if (lance(argv)) { etape = TELECHARGE; fprintf(stderr, "ASSISTANT_TELECHARGE\n"); }
    else en_panne("Le téléchargement n'a pas pu démarrer.");
}

static int ecris(const char *s, size_t n)
{
    while (n) {
        ssize_t r = write(entree, s, n);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return 0;
        s += r; n -= (size_t)r;
    }
    return 1;
}

/* --- la conversation -------------------------------------------------------------- */

static struct message *ajoute(int moi, const char *s)
{
    if (n_msgs == 400) {
        free(msgs[0].t.t); free(msgs[1].t.t);
        memmove(msgs, msgs + 2, sizeof *msgs * 398);
        n_msgs = 398;
    }
    struct message *m = &msgs[n_msgs++];
    memset(m, 0, sizeof *m);
    m->moi = moi;
    tx_mot(&m->t, s);
    suit = 1;
    return m;
}

static int en_terminal;
static int eveille(void);

/* Envoie la question deja dans `msgs[n_msgs - 2]`. */
static void envoie(void)
{
    if (en_terminal && entree < 0 && !eveille()) return;
    const char *q = msgs[n_msgs - 2].t.t;
    struct texte infos = {0}, t = {0};
    char tete[32];
    tx_ajoute(&infos, "", 0);
    int machine = dg_parle_de_la_machine(q);
    if (machine) { char *e = fichier("/proc/bouchaud/diagnostic"); tx_mot(&infos, e); free(e); }
    int seule, nf = dg_fiches(fiches, q, &infos, &seule);
    int jointe = !nf && fiche_vue.n && !dg_tache(q);
    if (jointe) tx_ajoute(&infos, fiche_vue.t, fiche_vue.n);
    tx_vide(&fiche_vue);
    if (!a_suite) {
        tx_mot(&t, "<|im_start|>system\n"); tx_mot(&t, consigne); tx_mot(&t, "<|im_end|>\n");
        /* La memoire du moteur etait pleine : lui redonner le dernier echange. */
        if (relance && n_msgs >= 4) {
            struct texte *av = &msgs[n_msgs - 4].t, *re = &msgs[n_msgs - 3].t;
            if (av->n + re->n < 6000) { dg_tour(&t, av->t, NULL, 0); tx_propre(&t, re->t); tx_mot(&t, "<|im_end|>\n"); }
        }
    }
    dg_tour(&t, q, infos.t, a_suite);
    snprintf(tete, sizeof tete, "T%zu\n", t.n);
    if (ecris(tete, strlen(tete)) && ecris(t.t, t.n)) { etape = REPOND; a_suite = 1; }
    else { fin_du_fils(); en_panne("Le moteur s'est arrêté."); }
    fprintf(stderr, "ASSISTANT_QUESTION octets=%zu machine=%d fiches=%d jointe=%d\n", t.n, machine, nf, jointe);
    free(infos.t); free(t.t);
}

/* BOUCHAUD_ASSISTANT_AGIT_V1 : la phrase va d'abord au bureau. Si elle demande
 * un geste, il pose lui-meme la question et l'execute ; sinon il rend la main.
 * Le modele, lui, ne declenche rien : ce qu'il ecrit n'est jamais transmis. */
#define BO_GUI_DEMANDE_GESTE 20
#define BO_GUI_REPONSE_GESTE 0x10D
static char *phrase;
static void repond(const char *q);

static void demande(const char *q)
{
    gestes_dits = 0;
    if (etape != PRET) return;
    while (*q == ' ' || *q == '\n') q++;
    if (!*q) return;
    copie_dite = NULL;
    if (en_terminal || !(phrase = strdup(q))) { repond(q); return; }
    etape = GESTE;
    cg__envoie(BO_GUI_DEMANDE_GESTE, phrase, (uint32_t)strlen(phrase));
}

static void message(uint16_t genre, const uint8_t *c, uint32_t n)
{
    if (genre != BO_GUI_REPONSE_GESTE || !n || etape != GESTE) return;
    fprintf(stderr, "ASSISTANT_GESTE_SUITE code=%d\n", c[0]);
    if (c[0] == 0) {
        char *q = phrase;
        phrase = NULL; etape = PRET;
        if (q) repond(q);
        free(q);
        return;
    }
    if (phrase) { ajoute(1, phrase); ajoute(0, ""); free(phrase); phrase = NULL; }
    struct message *m = &msgs[n_msgs - 1];
    tx_vide(&m->t);
    if (c[0] == 1) { tx_mot(&m->t, "Bouchaud OS vous demande votre accord."); return; }
    if (c[0] == 2) m->d_ou = FAIT;
    if (c[0] == 4) tx_mot(&m->t, "D'accord, rien n'a changé.");
    else if (n > 1) tx_ajoute(&m->t, (const char *)c + 1, n - 1);
    else tx_mot(&m->t, c[0] == 2 ? "C'est fait." : "Cela n'a pas pu être fait.");
    etape = PRET;
}

static void repond(const char *q)
{
    ajoute(1, q);
    struct texte f = {0};
    int seule = 0;
    if (dg_effort(q)) {
        char *e = fichier("/proc/bouchaud/diagnostic");
        dg_releve(e, &f);
        free(e);
    }
    int mesure = f.n != 0;
    if (mesure || dg_fiches(fiches, q, &f, &seule)) {
        while (f.n && f.t[f.n - 1] == '\n') f.t[--f.n] = 0;
        ajoute(0, f.t)->d_ou = mesure ? RELEVE : seule ? FICHE_SEULE : FICHE;
        tx_vide(&fiche_vue);
        tx_mot(&fiche_vue, "Juste avant, à la question « "); tx_mot(&fiche_vue, q); tx_mot(&fiche_vue, " », la fiche suivante a été montrée : ");
        tx_mot(&fiche_vue, f.t); tx_mot(&fiche_vue, "\n");
        fprintf(stderr, "ASSISTANT_FICHE octets=%zu seule=%d mesure=%d\n", f.n, seule, mesure);
    } else {
        ajoute(0, "");
        relance = 0;
        envoie();
    }
    free(f.t);
}

/* La fiche ne suffit pas : la meme question, au modele cette fois. */
static void demande_au_modele(void)
{
    if (etape != PRET || n_msgs < 2 || (msgs[n_msgs - 1].d_ou != FICHE && msgs[n_msgs - 1].d_ou != RELEVE)) return;
    char *q = strdup(msgs[n_msgs - 2].t.t);
    if (!q) return;
    copie_dite = NULL;
    ajoute(1, q);
    free(q);
    ajoute(0, "");
    relance = 0;
    envoie();
}

static void vide_champ(void) { ed_va(&champ, 0, 0); ed_va(&champ, champ.n, 1); ed_insere(&champ, "", 0); }

static void nouvelle(void)
{
    if (etape != PRET) return;
    for (int i = 0; i < n_msgs; i++) free(msgs[i].t.t);
    n_msgs = defile = a_suite = 0;
    tx_vide(&fiche_vue);
    copie_dite = NULL;
    if (!ecris("N\n", 2)) { fin_du_fils(); en_panne("Le moteur s'est arrêté."); }
}

/* --- ce que dit le fils ------------------------------------------------------------- */

static void ligne_de_progres(void)
{
    unsigned long long a, b;
    ligne_buf[ligne_n] = 0; ligne_n = 0;
    if (sscanf(ligne_buf, "RECUPERE octets=%llu total=%llu", &a, &b) == 2 && b) { fait = a; total = b; }
    else fprintf(stderr, "ASSISTANT_%s\n", ligne_buf);
    if (strstr(ligne_buf, "empreinte_differente")) snprintf(panne, sizeof panne, "Le fichier reçu n'est pas le bon : il a été refusé et effacé.");
}

static int autre_fd(void) { return sortie; }

static void autre_lit(void)
{
    char b[4096];
    ssize_t n;
    while ((n = read(sortie, b, sizeof b)) > 0) {
        if (etape == TELECHARGE) {
            for (ssize_t i = 0; i < n; i++) {
                if (b[i] == '\n') ligne_de_progres();
                else if (ligne_n < sizeof ligne_buf - 1) ligne_buf[ligne_n++] = b[i];
            }
            continue;
        }
        static struct texte perdu;
        struct texte *r = n_msgs && !msgs[n_msgs - 1].moi ? &msgs[n_msgs - 1].t : &perdu;
        switch (dg_flux(b, (size_t)n, r)) {
        case DG_PRET: etape = PRET; fprintf(stderr, "ASSISTANT_PRET\n"); break;
        case DG_FINI:
            etape = PRET;
            fprintf(stderr, "ASSISTANT_REPONSE octets=%zu\n", r->n);
            if (!r->n) tx_mot(r, "(pas de réponse)");
            break;
        case DG_PLEIN:
            /* Une seule relance : une question plus longue que la memoire n'y tiendra jamais. */
            if (relance) { etape = PRET; tx_mot(r, "Ce message est trop long pour moi."); a_suite = 0; (void)!ecris("N\n", 2); break; }
            relance = 1; a_suite = 0;
            if (ecris("N\n", 2)) envoie();
            break;
        case DG_ERREUR: fin_du_fils(); en_panne("Le moteur n'a pas pu lire le modèle."); return;
        }
    }
    if (n < 0 && (errno == EAGAIN || errno == EINTR)) return;
    int code = fin_du_fils();
    if (etape == TELECHARGE) {
        if (code == 0) reveille();
        else en_panne(panne[0] ? panne : "Le téléchargement s'est interrompu. Il reprendra où il en était.");
    } else en_panne("Le moteur s'est arrêté. Il manque peut-être de la mémoire.");
}

/* --- dans Bouchaud Commande --------------------------------------------------------- */

/* `--terminal` : une question par ligne sur l'entree, la reponse sur la sortie,
 * puis l'octet 04. L'octet 02 en tete de ligne : une precision, pas la reponse.
 * Memes fiches, meme modele, memes permissions que la fenetre. */
#define REPOS_MS 240000

static void attend(enum etape tant_que, size_t *dit)
{
    while (etape == tant_que) {
        struct pollfd p = { sortie, POLLIN, 0 };
        if (poll(&p, 1, -1) < 0 && errno != EINTR) break;
        autre_lit();
        if (!dit) continue;
        const struct texte *r = &msgs[n_msgs - 1].t;
        /* « ** » est retire quand sa seconde etoile arrive : la premiere attend. */
        size_t n = r->n && r->t[r->n - 1] == '*' && etape == tant_que ? r->n - 1 : r->n;
        if (n > *dit) { fwrite(r->t + *dit, 1, n - *dit, stdout); fflush(stdout); *dit = n; }
    }
}

static int eveille(void)
{
    if (access(MOTEUR, X_OK) != 0) { en_panne("Cette version du système a été construite sans le moteur de l'Assistant."); return 0; }
    if (access(MODELE, R_OK) != 0) { en_panne("Le modèle n'est pas encore installé : tapez « ouvre assistant », il se télécharge une seule fois (1,3 Go)."); return 0; }
    reveille();
    attend(REVEIL, NULL);
    return etape == PRET;
}

static int terminal(void)
{
    static char q[4096];
    int nul = open("/dev/null", O_WRONLY);
    if (nul >= 0) dup2(nul, 2); /* le journal n'est pas la reponse */
    en_terminal = 1;
    for (;;) {
        /* Sans question depuis quatre minutes : rendre le gigaoctet du modele. */
        struct pollfd p = { 0, POLLIN, 0 };
        if (poll(&p, 1, REPOS_MS) <= 0) return 0;
        size_t n = 0, dit = 0;
        char c;
        for (;;) {
            if (read(0, &c, 1) <= 0) return 0;
            if (c == '\n') break;
            if (n < sizeof q - 1) q[n++] = c;
        }
        q[n] = 0;
        etape = PRET;
        demande(q);
        const struct message *m = n_msgs ? &msgs[n_msgs - 1] : NULL;
        if (m && !m->moi && m->d_ou) {
            printf("\2%s\n%s\n", m->d_ou == RELEVE ? "Mesuré à l'instant sur cet ordinateur" : "Fiche vérifiée de Bouchaud OS", m->t.t);
        } else {
            attend(REPOND, &dit);
            if (dit) putchar('\n');
        }
        if (etape == PANNE) { printf("\2%s\n", panne); a_suite = 0; }
        putchar(4);
        fflush(stdout);
    }
}

/* --- presse-papiers ----------------------------------------------------------------------- */

static char *colle_t;
static size_t colle_n;

static void presse_papiers(const char *s, size_t n)
{
    free(colle_t);
    colle_t = malloc(n + 1); colle_n = 0;
    if (!colle_t) return;
    /* Le champ tient sur une ligne. */
    for (size_t i = 0; i < n; i++) if (s[i] && s[i] != '\r') colle_t[colle_n++] = s[i] == '\n' || s[i] == '\t' ? ' ' : s[i];
}

static void colle(void)
{
    size_t n = colle_n, place = champ.max - (champ.n - (ed_fin(&champ) - ed_debut(&champ)));
    if (n > place) { n = place; while (n && ((unsigned char)colle_t[n] & 0xc0) == 0x80) n--; }
    if (n) { ed_ferme(&champ); ed_insere(&champ, colle_t, n); ed_ferme(&champ); }
}

static void copie_reponse(void)
{
    if (!n_msgs) return;
    const struct texte *r = &msgs[n_msgs - 1].t;
    size_t n = r->n;
    if (n > CG_CHARGE_MAX) { n = CG_CHARGE_MAX; while (n && ((unsigned char)r->t[n] & 0xc0) == 0x80) n--; }
    cg__envoie(CG_COPIE, r->t, (uint32_t)n);
    copie_dite = n < r->n ? "Début copié" : "Copié";
}

/* --- dessin ---------------------------------------------------------------------------- */

static int mesure14(const char *s, size_t n) { return atelier_largeur_n(&cg_p14, s, n); }

/* Un paragraphe ; rend sa hauteur. `y` hors de l'ecran : mesure seule. */
static int paragraphe(const char *s, int x, int y, int l, uint32_t c, int *large)
{
    int h = 0;
    *large = 0;
    while (*s) {
        size_t suite, n = dg_ligne(s, l, mesure14, &suite);
        int w = mesure14(s, n);
        if (w > *large) *large = w;
        if (y + h > HAUT - 24 && y + h < (int)cg_h - BAS)
            atelier_texte_n(&cg_p14, cg_surf, cg_pas, cg_l, cg_h, x, y + h, s, n, c, 0, x + l + 8);
        h += 21;
        s += suite;
    }
    return h;
}

static void centre(const struct atelier_police *p, int y, const char *s, uint32_t c, int gras)
{ cg_texte(p, ((int)cg_l - atelier_largeur(p, s)) / 2, y, s, c, gras, (int)cg_l); }

static void dessine_accueil(int W, int H)
{
    char s[160];
    int y = H / 2 - 130;
    centre(&cg_p16, y, "Un assistant qui reste chez vous", AT_ENCRE, 1);
    centre(&cg_p14, y + 34, "Il explique, rédige, traduit et résume. Il tourne entièrement sur cet ordinateur :", AT_DOUCE, 0);
    centre(&cg_p14, y + 56, "ni compte, ni abonnement, et rien de ce que vous lui écrivez ne sort d'ici.", AT_DOUCE, 0);
    if (etape == ABSENT || etape == PANNE) {
        struct stat st;
        int reprise = stat(PARTIEL, &st) == 0, l = 260;
        if (etape == PANNE) centre(&cg_p14, y + 96, panne, AT_DANGER, 0);
        if (access(MOTEUR, X_OK) != 0) return;
        at_bouton(cg_toile(), &cg_p14, (W - l) / 2, y + 128, l, 40,
                  access(MODELE, R_OK) == 0 ? "Réessayer" : reprise ? "Reprendre le téléchargement" : "Installer (1,3 Go)", AT_PRINCIPAL);
        zone((W - l) / 2, y + 128, l, 40, Z_INSTALLE);
        if (etape == ABSENT) centre(&cg_p12, y + 184, "Une seule fois, depuis huggingface.co. Modèle Luth-2-2B, libre (Apache 2.0), vérifié avant usage.", AT_TENUE, 0);
    } else if (etape == TELECHARGE) {
        int l = 420;
        at_jauge(cg_toile(), (W - l) / 2, y + 128, l, 10, (int)(fait * 1000 / total), AT_ACCENT);
        snprintf(s, sizeof s, "%llu Mo sur %llu. Vous pouvez continuer à travailler.", fait / 1000000, total / 1000000);
        centre(&cg_p13, y + 150, s, AT_DOUCE, 0);
    } else centre(&cg_p14, y + 128, "Je me réveille...", AT_ACCENT, 0);
}

static void dessine_dialogue(int W, int H)
{
    int l = W - 48 < 760 ? W - 48 : 760, x = (W - l) / 2, dispo = H - HAUT - BAS, large;
    if (!n_msgs) {
        int y = HAUT + 40;
        centre(&cg_p16, y, "Que puis-je faire pour vous ?", AT_ENCRE, 1);
        for (int i = 0; i < N_IDEES; i++) {
            int bx = x + (l - 460) / 2, by = y + 48 + i * 48;
            at_bouton(cg_toile(), &cg_p14, bx, by, 460, 38, idees[i], AT_NORMAL);
            zone(bx, by, 460, 38, i);
        }
        return;
    }
    /* Hauteur d'abord, pour rester colle au dernier mot. */
    int h = 16;
    for (int i = 0; i < n_msgs; i++) h += paragraphe(msgs[i].t.t, 0, 1 << 20, msgs[i].moi ? l * 3 / 4 - 28 : l - 28, 0, &large) + 34 + (msgs[i].d_ou ? 24 : 0);
    int gestes = etape == PRET && n_msgs >= 2 && !msgs[n_msgs - 1].moi && msgs[n_msgs - 1].d_ou != FAIT;
    if (gestes) h += 30;
    int trop = h > dispo ? h - dispo : 0;
    if (suit || defile > trop) defile = trop;
    if (defile == trop) suit = 1;
    int y = HAUT + 16 - defile;
    for (int i = 0; i < n_msgs; i++) {
        const struct message *m = &msgs[i];
        int lp = m->moi ? l * 3 / 4 - 28 : l - 28;
        int hp = paragraphe(m->t.t, 0, 1 << 20, lp, 0, &large);
        if (m->moi) {
            int bx = x + l - large - 28;
            if (y + hp > 0 && y < H) at_pave(cg_toile(), bx, y - 8, large + 28, hp + 14, 12, AT_ACCENT, 255);
            paragraphe(m->t.t, bx + 14, y, lp, AT_SUR_ACCENT, &large);
        } else if (m->t.n) {
            if (m->d_ou) {
                if (y > HAUT - 20 && y < H - BAS) cg_texte(&cg_p12, x, y, m->d_ou == RELEVE ? "Mesuré à l'instant sur cet ordinateur" : m->d_ou == FAIT ? "Fait par Bouchaud OS, pas par le modèle" : "Fiche vérifiée de Bouchaud OS", AT_SUCCES, 0, W);
                y += 24;
            }
            paragraphe(m->t.t, x, y, lp, AT_ENCRE, &large);
        }
        else if (etape == REPOND) { cg_texte(&cg_p14, x, y, "Je réfléchis...", AT_DOUCE, 0, W); hp = 21; }
        y += hp + 34;
    }
    if (!gestes) return;
    /* Rien ne s'ouvre sans ce clic. */
    int choix[3], n = dg_propose(msgs[n_msgs - 2].t.t, msgs[n_msgs - 1].t.t, choix), bx = x, by = y - 16;
    if (by < HAUT - 8 || by + 30 > H - BAS) return;
    for (int i = -1; i < n; i++) {
        char s[64];
        if (i < 0) snprintf(s, sizeof s, "%s", copie_dite ? copie_dite : "Copier");
        else snprintf(s, sizeof s, "Ouvrir %s", dg_apps[choix[i]]);
        int bl = atelier_largeur(&cg_p13, s) + 28;
        if (bx + bl > x + l) break;
        at_bouton(cg_toile(), &cg_p13, bx, by, bl, 30, s, AT_NORMAL);
        zone(bx, by, bl, 30, i < 0 ? Z_COPIE : Z_OUVRE + choix[i]);
        /* Une fois par reponse : ou cliquer, pour le banc. */
        if (gestes_dits != n_msgs) fprintf(stderr, "ASSISTANT_GESTE x=%d y=%d nom=%s\n", bx + bl / 2, by + 15, s);
        bx += bl + 8;
    }
    if (msgs[n_msgs - 1].d_ou == FICHE || msgs[n_msgs - 1].d_ou == RELEVE) {
        int bl = atelier_largeur(&cg_p13, "Demander au modèle") + 28;
        if (bx + bl <= x + l) { at_bouton(cg_toile(), &cg_p13, bx, by, bl, 30, "Demander au modèle", AT_NORMAL); zone(bx, by, bl, 30, Z_MODELE); }
        if (gestes_dits != n_msgs) fprintf(stderr, "ASSISTANT_GESTE x=%d y=%d nom=Demander au modèle\n", bx + bl / 2, by + 15);
    }
    gestes_dits = n_msgs;
}

static void dessine(uint32_t lu, uint32_t hu)
{
    int W = (int)lu, H = (int)hu;
    n_zones = 0;
    cg_boite(0, 0, W, H, AT_CONTENU);
    int parle = etape == PRET || etape == REPOND || etape == GESTE || (etape == PANNE && n_msgs);
    if (parle) dessine_dialogue(W, H); else dessine_accueil(W, H);
    cg_boite(0, 0, W, HAUT - 8, AT_CONTENU);
    cg_texte(&cg_p16, 20, 14, "Assistant", AT_ENCRE, 1, W);
    at_etat(cg_toile(), &cg_p12, 118, 14, "Tout reste sur cet ordinateur", AT_SUCCES);
    if (!parle) return;
    if (n_msgs) {
        at_bouton(cg_toile(), &cg_p13, W - 190, 12, 172, 28, "Nouvelle conversation", etape == PRET ? AT_NORMAL : AT_INACTIF);
        zone(W - 190, 12, 172, 28, Z_NEUF);
    }
    /* Le champ : une ligne, qui defile avec le curseur. */
    cg_boite(0, H - BAS, W, BAS, AT_CONTENU);
    int x = 20, y = H - BAS + 12, l = W - 40 - 108, lc = l - 28;
    at_champ(cg_toile(), x, y, l, 40, 1);
    static size_t premier;
    if (premier > champ.c || premier > champ.n) premier = champ.c;
    while (premier < champ.c && mesure14(champ.t + premier, champ.c - premier) > lc - 4) premier = ed_suiv(&champ, premier);
    size_t vu = premier;
    while (vu < champ.n) { size_t k = ed_suiv(&champ, vu); if (mesure14(champ.t + premier, k - premier) > lc) break; vu = k; }
    if (!champ.n) cg_texte(&cg_p14, x + 14, y + 11, etape == PANNE ? panne : "Écrivez votre question", etape == PANNE ? AT_DANGER : AT_TENUE, 0, x + l - 8);
    if (ed_choisi(&champ)) {
        size_t d = ed_debut(&champ), f = ed_fin(&champ);
        if (d < premier) d = premier;
        if (f > vu) f = vu;
        if (f > d) at_pave(cg_toile(), x + 14 + mesure14(champ.t + premier, d - premier), y + 8, mesure14(champ.t + d, f - d), 24, 3, AT_ACCENT, 90);
    }
    atelier_texte_n(&cg_p14, cg_surf, cg_pas, cg_l, cg_h, x + 14, y + 11, champ.t + premier, vu - premier, AT_ENCRE, 0, x + l - 6);
    cg_boite(x + 14 + mesure14(champ.t + premier, champ.c - premier), y + 10, 2, 20, AT_ACCENT);
    int bx = W - 20 - 96;
    if (etape == REPOND) { at_bouton(cg_toile(), &cg_p14, bx, y, 96, 40, "Arrêter", AT_NORMAL); zone(bx, y, 96, 40, Z_ARRET); }
    else if (etape == PANNE) { at_bouton(cg_toile(), &cg_p14, bx, y, 96, 40, "Relancer", AT_PRINCIPAL); zone(bx, y, 96, 40, Z_INSTALLE); }
    else { at_bouton(cg_toile(), &cg_p14, bx, y, 96, 40, "Envoyer", champ.n && etape == PRET ? AT_PRINCIPAL : AT_INACTIF); zone(bx, y, 96, 40, Z_ENVOI); }
}

/* --- entrees ---------------------------------------------------------------------------- */

static void envoi(void)
{
    if (etape != PRET || !champ.n) return;
    demande(champ.t);
    vide_champ();
}

static void arrete(void) { if (etape == REPOND) (void)!ecris("S\n", 2); }

static void clic(int x, int y)
{
    for (int i = n_zones - 1; i >= 0; i--) {
        const struct zone *z = &zones[i];
        if (x < z->x || x >= z->x + z->l || y < z->y || y >= z->y + z->h) continue;
        if (z->quoi < N_IDEES) demande(idees[z->quoi]);
        else if (z->quoi == Z_ENVOI) envoi();
        else if (z->quoi == Z_ARRET) arrete();
        else if (z->quoi == Z_NEUF) nouvelle();
        else if (z->quoi == Z_COPIE) copie_reponse();
        else if (z->quoi == Z_MODELE) { gestes_dits = 0; demande_au_modele(); }
        else if (z->quoi >= Z_OUVRE && z->quoi < Z_OUVRE + DG_APPS) cg__envoie(14, dg_apps[z->quoi - Z_OUVRE], (uint32_t)strlen(dg_apps[z->quoi - Z_OUVRE]));
        else if (z->quoi == Z_INSTALLE) { panne[0] = 0; if (access(MODELE, R_OK) == 0) reveille(); else telecharge(); }
        return;
    }
}

static void touche(uint32_t code, uint32_t u, uint32_t mods)
{
    if (code == CG_T_ENTREE) envoi();
    else if (code == CG_T_ECHAP) arrete();
    else if (code == CG_T_HAUT || code == CG_T_PAGE_HAUT) { defile -= code == CG_T_HAUT ? 42 : 300; if (defile < 0) defile = 0; suit = 0; }
    else if (code == CG_T_BAS || code == CG_T_PAGE_BAS) { defile += code == CG_T_BAS ? 42 : 300; suit = 0; }
    else if (code == CG_T_CAR && (mods & M_CTRL) && !(mods & M_ALTGR) && (u | 32) == 'v') colle();
    else if (code == CG_T_CAR && (mods & M_CTRL) && !(mods & M_ALTGR) && (u | 32) == 'a') { ed_va(&champ, 0, 0); ed_va(&champ, champ.n, 1); }
    else ed_touche(&champ, code, u, mods);
}

static void molette(int d, int x, int y) { (void)x; (void)y; defile -= d * 60; if (defile < 0) defile = 0; suit = 0; }

int main(int argc, char **argv)
{
    signal(SIGPIPE, SIG_IGN);
    consigne = fichier(PARTAGE "consigne.txt");
    fiches = fichier(PARTAGE "fiches.txt");
    for (size_t n = strlen(consigne); n && consigne[n - 1] == '\n';) consigne[--n] = 0;
    if (argc > 1 && !strcmp(argv[1], "--terminal")) return terminal();
    if (access(MOTEUR, X_OK) != 0) en_panne("Cette version du système a été construite sans l'Assistant.");
    else if (access(MODELE, R_OK) == 0) reveille();
    static const struct cg_app a = { .titre = "Assistant", .largeur = 900, .hauteur = 680, .periode_ms = -1,
        .dessine = dessine, .clic = clic, .touche = touche, .molette = molette, .autre_fd = autre_fd, .autre_lit = autre_lit, .presse_papiers = presse_papiers, .message = message };
    return cg_lance(&a);
}
