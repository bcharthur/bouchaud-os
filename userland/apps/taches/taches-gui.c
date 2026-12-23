/*
 * TACHES-GUI -- Gestionnaire de taches de Bouchaud OS (ring 3).
 *
 * Applications ouvertes et processus : PID, etat, part de CPU, memoire residente,
 * fils ; fermeture normale (SIGTERM) et arret force (SIGKILL, apres confirmation).
 * Le systeme dans son ensemble (cœurs, memoire, disque, reseau, GPU, historique)
 * est l'affaire du Moniteur systeme, une autre application.
 *
 * Sources, toutes fournies par le noyau, rien d'invente :
 *   /proc/stat, /proc/<pid>/stat    processus et CPU (userland/libs/mesures/mesures.h)
 *   /proc/bouchaud/fenetres         fenetres ouvertes, publiees par le bureau
 *
 * Une fenetre integree au bureau (ring 0) n'a pas de processus : elle se ferme par
 * sa barre de titre, pas d'ici. Le bureau ne reconnait pas encore de demande de
 * fermeture venant d'une autre application.
 *
 * Clavier : Tab change de vue, haut/bas/page/debut/fin, Suppr ferme,
 * Maj+Suppr force l'arret, Entree confirme, Echap annule.
 * Souris : onglets, en-tetes de colonnes (tri), lignes, boutons, molette.
 *
 * Journal (sortie d'erreur, lue par les bancs) :
 *   TACHES_RELEVE processus= fenetres= coeurs=
 *   TACHES_TOUCHE code= mods= vue= selection=
 *   TACHES_SELECTION vue= pid= nom=
 *   TACHES_ACTION kill pid= signal= resultat=
 */
#include <dirent.h>
#include <signal.h>
#include <sys/types.h>

#include "client_gui.h"
#include "mesures.h"

#define MAX_PROC 256
#define MAX_FEN 64
#define LIGNE_H 22
#define ENTETE_Y 50
#define LISTE_Y (ENTETE_Y + 24)

#define ENCRE AT_ENCRE
#define DOUCE AT_DOUCE
#define OR AT_ALERTE
#define CYAN AT_ACCENT
#define ROUGE AT_DANGER
/* Le selecteur de vue : meme place au dessin et au clic. */
#define ONGLETS_X 10
#define ONGLETS_L 286

enum { VUE_APPS, VUE_PROC };
enum { TRI_CPU, TRI_MEM, TRI_PID, TRI_NOM };

struct ligne {
    struct mes_proc p;
    int cpu_pm; /* -1 : pas encore deux releves */
    uint64_t rss_octets;
};

static struct ligne procs[MAX_PROC], precedent[MAX_PROC];
static int n_procs, n_prec;
static struct mes_fenetre fenetres[MAX_FEN];
static int n_fen;
static uint64_t t_precedent_ns;
static unsigned coeurs;

static int vue = VUE_APPS, tri = TRI_CPU;
static int selection = -1; /* indice dans la vue courante */
static int defilement;
static int confirme_pid; /* > 0 : confirmation d'arret force en attente */
static char confirme_nom[64];
static char statut[160] = "Prêt";
static int btn_fermer_x, btn_forcer_x;

static uint64_t maintenant_ns(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000ull + (uint64_t)t.tv_nsec;
}

static int lis(const char *chemin, char *tampon, size_t taille)
{
    FILE *f = fopen(chemin, "r");
    if (!f) return -1;
    size_t n = fread(tampon, 1, taille - 1, f);
    fclose(f);
    tampon[n] = 0;
    return (int)n;
}

static int cmp_proc(const void *a, const void *b)
{
    const struct ligne *x = a, *y = b;
    switch (tri) {
    case TRI_CPU: if (x->cpu_pm != y->cpu_pm) return y->cpu_pm - x->cpu_pm; break;
    case TRI_MEM: if (x->rss_octets != y->rss_octets) return x->rss_octets < y->rss_octets ? 1 : -1; break;
    case TRI_NOM: { int c = strcmp(x->p.nom, y->p.nom); if (c) return c; break; }
    default: break;
    }
    return x->p.pid - y->p.pid;
}

static const struct ligne *cherche(const struct ligne *t, int n, int pid)
{
    for (int i = 0; i < n; i++) if (t[i].p.pid == pid) return &t[i];
    return 0;
}

/* La selection suit son PID (ou l'identifiant de la fenetre), pas sa ligne :
 * le tri par CPU reordonne la liste a chaque releve, et la ligne choisie ne
 * doit pas sauter sous le curseur. */
static int cle_pid;
static uint64_t cle_fen;

static void memorise_selection(void)
{
    cle_pid = vue == VUE_PROC && selection >= 0 && selection < n_procs ? procs[selection].p.pid : 0;
    cle_fen = vue == VUE_APPS && selection >= 0 && selection < n_fen ? fenetres[selection].id : 0;
}

static void restaure_selection(void)
{
    if (cle_pid) {
        selection = -1;
        for (int i = 0; i < n_procs; i++) if (procs[i].p.pid == cle_pid) selection = i;
    } else if (cle_fen) {
        selection = -1;
        for (int i = 0; i < n_fen; i++) if (fenetres[i].id == cle_fen) selection = i;
    }
}

/* Un releve : processus, fenetres, nombre de coeurs. */
static void releve(void)
{
    memorise_selection();
    uint64_t t = maintenant_ns();
    uint64_t dt = t_precedent_ns ? t - t_precedent_ns : 0;
    memcpy(precedent, procs, sizeof procs);
    n_prec = n_procs;
    n_procs = 0;

    static char tampon[4096];
    if (lis("/proc/stat", tampon, sizeof tampon) > 0) {
        struct mes_cpu g, c[MES_MAX_COEURS];
        size_t n = mes_parse_stat(tampon, &g, c, MES_MAX_COEURS);
        if (n) coeurs = (unsigned)n;
    }
    DIR *d = opendir("/proc");
    if (d) {
        struct dirent *e;
        while ((e = readdir(d)) && n_procs < MAX_PROC) {
            if (e->d_name[0] < '0' || e->d_name[0] > '9') continue;
            char chemin[300];
            snprintf(chemin, sizeof chemin, "/proc/%s/stat", e->d_name);
            if (lis(chemin, tampon, sizeof tampon) <= 0) continue; /* mort entre-temps */
            struct ligne *l = &procs[n_procs];
            if (mes_parse_pid_stat(tampon, &l->p) != 0) continue;
            l->rss_octets = l->p.rss_pages * 4096;
            const struct ligne *avant = cherche(precedent, n_prec, l->p.pid);
            l->cpu_pm = avant ? mes_proc_pm(&avant->p, &l->p, dt, coeurs) : -1;
            n_procs++;
        }
        closedir(d);
    }
    qsort(procs, (size_t)n_procs, sizeof procs[0], cmp_proc);
    t_precedent_ns = t;

    static int dernier_p = -1, dernier_f = -1;
    n_fen = 0;
    static char fen[8192];
    if (lis("/proc/bouchaud/fenetres", fen, sizeof fen) >= 0) {
        for (char *s = fen; *s && n_fen < MAX_FEN;) {
            size_t l = strcspn(s, "\n");
            char ligne[256];
            size_t k = l < sizeof ligne - 1 ? l : sizeof ligne - 1;
            memcpy(ligne, s, k); ligne[k] = 0;
            if (mes_parse_fenetre(ligne, &fenetres[n_fen]) == 0) n_fen++;
            s += l + (s[l] == '\n');
        }
    }
    restaure_selection();
    if (n_procs != dernier_p || n_fen != dernier_f) {
        fprintf(stderr, "TACHES_RELEVE processus=%d fenetres=%d coeurs=%u\n", n_procs, n_fen, coeurs);
        dernier_p = n_procs; dernier_f = n_fen;
    }
}

static int nombre_lignes(void) { return vue == VUE_APPS ? n_fen : n_procs; }

static int pid_selectionne(const char **nom)
{
    if (selection < 0 || selection >= nombre_lignes()) return 0;
    if (vue == VUE_PROC) { *nom = procs[selection].p.nom; return procs[selection].p.pid; }
    *nom = fenetres[selection].titre;
    return fenetres[selection].pid;
}

static void envoie_signal(int pid, int signal, const char *nom)
{
    if (pid <= 1) { snprintf(statut, sizeof statut, "Processus %d protégé : arrêt refusé", pid); return; }
    if (pid == (int)getpid()) { snprintf(statut, sizeof statut, "Le Gestionnaire de tâches ne se ferme pas lui-même ici"); return; }
    int r = kill(pid, signal);
    fprintf(stderr, "TACHES_ACTION kill pid=%d signal=%d resultat=%d\n", pid, signal, r);
    if (r == 0)
        snprintf(statut, sizeof statut, signal == SIGKILL ? "Arrêt forcé envoyé à %s (PID %d)"
                 : "Demande de fermeture envoyée à %s (PID %d)", nom, pid);
    else
        snprintf(statut, sizeof statut, "Échec (erreur %d) pour %s (PID %d)", errno, nom, pid);
}

static void ferme(void)
{
    const char *nom = "";
    int pid = pid_selectionne(&nom);
    if (selection < 0) { snprintf(statut, sizeof statut, "Sélectionnez une ligne"); return; }
    if (!pid) {
        snprintf(statut, sizeof statut, "« %s » est intégrée au bureau : fermez-la par sa barre de titre", nom);
        return;
    }
    envoie_signal(pid, SIGTERM, nom);
}

static void demande_force(void)
{
    const char *nom = "";
    int pid = pid_selectionne(&nom);
    if (selection < 0) { snprintf(statut, sizeof statut, "Sélectionnez une ligne"); return; }
    if (!pid) {
        snprintf(statut, sizeof statut, "« %s » est intégrée au bureau : pas de processus à arrêter", nom);
        return;
    }
    confirme_pid = pid;
    snprintf(confirme_nom, sizeof confirme_nom, "%s", nom);
}

/* --- dessin ---------------------------------------------------------------- */

static void colonne(int x, const char *titre, int clef, int droite_x)
{
    uint32_t c = (vue == VUE_PROC && tri == clef) ? CYAN : DOUCE;
    if (droite_x) cg_texte_droite(&cg_p12, droite_x, ENTETE_Y + 5, titre, c, 1);
    else cg_texte(&cg_p12, x, ENTETE_Y + 5, titre, c, 1, x + 200);
}

static void dessine(uint32_t l, uint32_t h)
{
    int W = (int)l, H = (int)h;
    static const char *const vues[] = { "Applications", "Processus" };
    const struct at_toile *t = cg_toile();
    cg_boite(0, 0, W, H, AT_CONTENU);
    at_barre(t, 0, 46, 0);
    at_segments(t, &cg_p13, ONGLETS_X, 9, ONGLETS_L, 28, vues, 2, vue == VUE_PROC);
    char resume[96];
    snprintf(resume, sizeof resume, "%d fenêtres · %d processus · %u cœurs", n_fen, n_procs, coeurs);
    cg_texte_droite(&cg_p12, W - 12, 16, resume, DOUCE, 0);

    /* En-tetes. */
    at_pave(t, 0, ENTETE_Y + 21, W, 1, 0, AT_VOILE, 22);
    int x_cpu = W - 250, x_mem = W - 160, x_fils = W - 20;
    if (vue == VUE_PROC) {
        colonne(12, "PID", TRI_PID, 0);
        colonne(70, "Nom", TRI_NOM, 0);
        colonne(0, "CPU", TRI_CPU, x_cpu + 60);
        colonne(0, "Mémoire", TRI_MEM, x_mem + 70);
        colonne(0, "Fils", -1, x_fils);
        cg_texte(&cg_p12, x_cpu - 90, ENTETE_Y + 5, "État", DOUCE, 1, x_cpu - 10);
    } else {
        colonne(12, "Application", -1, 0);
        colonne(0, "PID", -1, x_cpu - 30);
        colonne(0, "CPU", -1, x_cpu + 60);
        colonne(0, "Mémoire", -1, x_mem + 70);
    }

    int bas = H - 84;
    int visibles = (bas - LISTE_Y) / LIGNE_H;
    int total = nombre_lignes();
    if (selection >= total) selection = total - 1;
    if (defilement > total - visibles) defilement = total - visibles;
    if (defilement < 0) defilement = 0;
    if (selection >= 0 && selection < defilement) defilement = selection;
    if (selection >= defilement + visibles) defilement = selection - visibles + 1;

    char s[48], m[32], p[16];
    for (int i = 0; i < visibles && defilement + i < total; i++) {
        int k = defilement + i, y = LISTE_Y + i * LIGNE_H;
        if (k == selection) at_choisie(t, 6, y, W - 12, LIGNE_H);
        else if (k & 1) at_pave(t, 6, y, W - 12, LIGNE_H, 6, AT_VOILE, 9);
        if (vue == VUE_PROC) {
            const struct ligne *r = &procs[k];
            snprintf(s, sizeof s, "%d", r->p.pid);
            cg_texte(&cg_p13, 12, y + 4, s, ENCRE, 0, 66);
            cg_texte(&cg_p13, 70, y + 4, r->p.nom, ENCRE, 0, x_cpu - 100);
            snprintf(s, sizeof s, "%c", r->p.etat);
            cg_texte(&cg_p13, x_cpu - 90, y + 4, s, DOUCE, 0, x_cpu - 10);
            mes_pm(p, sizeof p, r->cpu_pm);
            cg_texte_droite(&cg_p13, x_cpu + 60, y + 4, p, r->cpu_pm > 500 ? OR : ENCRE, 0);
            mes_octets(m, sizeof m, r->rss_octets);
            cg_texte_droite(&cg_p13, x_mem + 70, y + 4, m, ENCRE, 0);
            snprintf(s, sizeof s, "%d", r->p.fils);
            cg_texte_droite(&cg_p13, x_fils, y + 4, s, DOUCE, 0);
        } else {
            const struct mes_fenetre *f = &fenetres[k];
            char titre[128];
            snprintf(titre, sizeof titre, "%s%s", f->titre, f->reduite ? "  (réduite)" : "");
            cg_texte(&cg_p13, 12, y + 4, titre, ENCRE, 0, x_cpu - 110);
            if (f->pid) {
                snprintf(s, sizeof s, "%d", f->pid);
                cg_texte_droite(&cg_p13, x_cpu - 30, y + 4, s, ENCRE, 0);
                const struct ligne *r = cherche(procs, n_procs, f->pid);
                mes_pm(p, sizeof p, r ? r->cpu_pm : -1);
                cg_texte_droite(&cg_p13, x_cpu + 60, y + 4, p, ENCRE, 0);
                if (r) { mes_octets(m, sizeof m, r->rss_octets); }
                else snprintf(m, sizeof m, "N/A");
                cg_texte_droite(&cg_p13, x_mem + 70, y + 4, m, ENCRE, 0);
            } else {
                cg_texte_droite(&cg_p13, x_mem + 70, y + 4, "intégrée au bureau", DOUCE, 0);
            }
        }
    }
    if (!total) cg_texte(&cg_p13, 12, LISTE_Y + 8, vue == VUE_APPS ? "Aucune fenêtre ouverte." : "Aucun processus lisible.", DOUCE, 0, W);

    /* Barre d'actions et pied. */
    int by = H - 78;
    at_barre(t, by, 78, 1);
    btn_fermer_x = 10; btn_forcer_x = 150;
    at_bouton(t, &cg_p13, btn_fermer_x, by + 8, 130, 30, "Fermer", selection >= 0 ? AT_NORMAL : AT_INACTIF);
    at_bouton(t, &cg_p13, btn_forcer_x, by + 8, 190, 30, "Forcer l'arrêt", selection >= 0 ? AT_DESTRUCTIF : AT_INACTIF);
    cg_texte(&cg_p12, 12, by + 50, statut, DOUCE, 0, W - 14);

    if (confirme_pid) {
        int bw = W < 460 ? W - 20 : 440, bx = (W - bw) / 2, byy = H / 2 - 60;
        at_pave(t, 0, 0, W, H, 0, 0x000000, 110);
        at_carte(t, bx, byy, bw, 124);
        cg_texte(&cg_p14, bx + 16, byy + 14, "Forcer l'arrêt ?", ENCRE, 1, bx + bw - 10);
        char quoi[160];
        snprintf(quoi, sizeof quoi, "%s (PID %d)", confirme_nom, confirme_pid);
        cg_texte(&cg_p13, bx + 16, byy + 40, quoi, ENCRE, 0, bx + bw - 10);
        cg_texte(&cg_p12, bx + 16, byy + 60, "Le travail non enregistré sera perdu.", DOUCE, 0, bx + bw - 10);
        at_bouton(t, &cg_p13, bx + 16, byy + 82, 150, 28, "Forcer l'arrêt", AT_DESTRUCTIF);
        at_bouton(t, &cg_p13, bx + 180, byy + 82, 130, 28, "Annuler", AT_NORMAL);
    }
}

/* --- entrees ---------------------------------------------------------------- */

static void confirme_reponse(int oui)
{
    int pid = confirme_pid;
    confirme_pid = 0;
    if (oui) envoie_signal(pid, SIGKILL, confirme_nom);
    else snprintf(statut, sizeof statut, "Arrêt forcé annulé");
    releve();
}

static void clic(int x, int y)
{
    int W = (int)cg_l, H = (int)cg_h;
    if (confirme_pid) {
        int bw = W < 460 ? W - 20 : 440, bx = (W - bw) / 2, byy = H / 2 - 60;
        if (y >= byy + 82 && y < byy + 110) {
            if (x >= bx + 16 && x < bx + 166) confirme_reponse(1);
            else if (x >= bx + 180 && x < bx + 310) confirme_reponse(0);
        }
        return;
    }
    if (y < 46) {
        if (x < ONGLETS_X || x >= ONGLETS_X + ONGLETS_L) return;
        vue = x < ONGLETS_X + ONGLETS_L / 2 ? VUE_APPS : VUE_PROC;
        selection = -1; defilement = 0;
        return;
    }
    if (y >= ENTETE_Y && y < LISTE_Y) {
        if (vue != VUE_PROC) return;
        if (x < 66) tri = TRI_PID; else if (x < W - 340) tri = TRI_NOM;
        else if (x < W - 160) tri = TRI_CPU; else tri = TRI_MEM;
        memorise_selection();
        qsort(procs, (size_t)n_procs, sizeof procs[0], cmp_proc);
        restaure_selection();
        return;
    }
    int by = H - 78;
    if (y >= by + 8 && y < by + 38) {
        if (x >= btn_fermer_x && x < btn_fermer_x + 130) ferme();
        else if (x >= btn_forcer_x && x < btn_forcer_x + 190) demande_force();
        return;
    }
    if (y >= LISTE_Y && y < by) {
        int k = defilement + (y - LISTE_Y) / LIGNE_H;
        if (k < nombre_lignes()) selection = k;
    }
}

static void journal_selection(void)
{
    const char *nom = "";
    int pid = pid_selectionne(&nom);
    if (selection >= 0)
        fprintf(stderr, "TACHES_SELECTION vue=%d pid=%d nom=%s\n", vue, pid, nom);
}

static void touche(uint32_t code, uint32_t unicode, uint32_t mods)
{
    (void)unicode;
    fprintf(stderr, "TACHES_TOUCHE code=%u mods=%u vue=%d selection=%d\n", code, mods, vue, selection);
    if (confirme_pid) {
        if (code == CG_T_ENTREE) confirme_reponse(1);
        else if (code == CG_T_ECHAP) confirme_reponse(0);
        return;
    }
    int total = nombre_lignes(), page = ((int)cg_h - 84 - LISTE_Y) / LIGNE_H;
    switch (code) {
    case CG_T_TAB: vue = vue == VUE_APPS ? VUE_PROC : VUE_APPS; selection = -1; defilement = 0; break;
    case CG_T_HAUT: if (selection > 0) selection--; else if (selection < 0 && total) selection = 0; break;
    case CG_T_BAS: if (selection + 1 < total) selection++; break;
    case CG_T_PAGE_HAUT: selection = selection - page > 0 ? selection - page : (total ? 0 : -1); break;
    case CG_T_PAGE_BAS: selection = selection + page < total ? selection + page : total - 1; break;
    case CG_T_DEBUT: selection = total ? 0 : -1; break;
    case CG_T_FIN: selection = total - 1; break;
    case CG_T_SUPPR: if (mods & 1) demande_force(); else ferme(); break;
    default: break;
    }
    if (code == CG_T_TAB || code == CG_T_HAUT || code == CG_T_BAS || code == CG_T_PAGE_HAUT
        || code == CG_T_PAGE_BAS || code == CG_T_DEBUT || code == CG_T_FIN)
        journal_selection();
}

static void molette(int delta, int x, int y)
{
    (void)x; (void)y;
    defilement -= delta * 3;
    if (defilement < 0) defilement = 0;
}

/* Un releve par seconde, a chaque tic, avant le dessin. */
static void dessine_avec_releve(uint32_t l, uint32_t h)
{
    static uint64_t dernier;
    uint64_t t = maintenant_ns();
    if (!dernier || t - dernier >= 900000000ull) { releve(); dernier = t; }
    dessine(l, h);
}

int main(void)
{
    releve();
    struct cg_app app = {
        .titre = "Gestionnaire de tâches", .largeur = 760, .hauteur = 460, .periode_ms = 1000,
        .dessine = dessine_avec_releve, .clic = clic, .touche = touche, .molette = molette,
    };
    return cg_lance(&app);
}
