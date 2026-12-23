/*
 * MONITEUR-GUI -- Moniteur systeme de Bouchaud OS (ring 3).
 *
 * Le systeme vu d'en haut : charge de chaque cœur logique, memoire, stockage,
 * reseau, GPU, avec un historique de deux minutes. Les processus et la fermeture
 * d'applications sont l'affaire du Gestionnaire de taches, une autre application.
 *
 * Sources, toutes fournies par le noyau (aucune metrique nouvelle) :
 *   /proc/stat                 cpu, cpuN  -> charge globale et par cœur
 *   /proc/bouchaud/metrics     SYSTEM_/DISK_/GPU_/NET_METRICS
 *
 * Ce que le noyau ne mesure pas est dit « N/A » avec sa raison, jamais remplace
 * par un zero : frequence effective (APERF/MPERF non lus), temperatures (aucun
 * capteur lu), utilisation GPU (aucun compteur materiel).
 */
#include "client_gui.h"
#include "mesures.h"

#define ENCRE AT_ENCRE
#define DOUCE AT_DOUCE
#define OR AT_ALERTE
#define CYAN AT_CYAN
#define VERT AT_SUCCES
#define VIOLET AT_VIOLET

static struct mes_cpu cpu_global, cpu_global_av, coeurs[MES_MAX_COEURS], coeurs_av[MES_MAX_COEURS];
static size_t n_coeurs;
static int charge_globale = -1, charge_coeur[MES_MAX_COEURS];
static struct mes_histo h_cpu, h_ram, h_disque, h_reseau;
static uint64_t ram_utilisee, ram_totale;
static int ram_ok, disque_ok, reseau_ok;
static uint64_t ata_s, nvme_r_s, nvme_w_s, persist_s, rx_s, tx_s, rx_total, tx_total;
static int ata_ok, nvme_r_ok, nvme_w_ok, persist_ok, rx_ok, tx_ok, rx_tot_ok, tx_tot_ok, nic_present;
static char backend[48] = "N/A";
static uint64_t virgl_trames;
static int virgl_ok, gpu_ligne;
static uint64_t dernier_ns;
static uint64_t pic_disque = 1, pic_reseau = 1;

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

static uint64_t somme(uint64_t a, int ok_a, uint64_t b, int ok_b, int *ok)
{
    *ok = ok_a || ok_b;
    return (ok_a ? a : 0) + (ok_b ? b : 0);
}

static void releve(void)
{
    static char tampon[8192];
    if (lis("/proc/stat", tampon, sizeof tampon) > 0) {
        cpu_global_av = cpu_global;
        memcpy(coeurs_av, coeurs, sizeof coeurs);
        n_coeurs = mes_parse_stat(tampon, &cpu_global, coeurs, MES_MAX_COEURS);
        charge_globale = mes_charge_pm(&cpu_global_av, &cpu_global);
        for (size_t i = 0; i < n_coeurs; i++) charge_coeur[i] = mes_charge_pm(&coeurs_av[i], &coeurs[i]);
        mes_histo_pousse(&h_cpu, charge_globale);
    }
    char ligne[1024];
    int ok;
    if (lis("/proc/bouchaud/metrics", tampon, sizeof tampon) <= 0) {
        ram_ok = disque_ok = reseau_ok = 0;
        return;
    }
    if (mes_ligne(tampon, "SYSTEM_METRICS ", ligne, sizeof ligne) == 0) {
        ram_utilisee = mes_valeur(ligne, "ram_used_bytes", &ok);
        ram_ok = ok;
        ram_totale = mes_valeur(ligne, "ram_total_bytes", &ok);
        ram_ok = ram_ok && ok && ram_totale;
        mes_histo_pousse(&h_ram, ram_ok ? (int)(ram_utilisee * 1000 / ram_totale) : -1);
    }
    if (mes_ligne(tampon, "DISK_METRICS ", ligne, sizeof ligne) == 0) {
        ata_s = mes_valeur(ligne, "ata_backing_read_bytes_per_sec", &ata_ok);
        nvme_r_s = mes_valeur(ligne, "nvme_read_bytes_per_sec", &nvme_r_ok);
        nvme_w_s = mes_valeur(ligne, "nvme_write_bytes_per_sec", &nvme_w_ok);
        persist_s = mes_valeur(ligne, "persist_payload_bytes_per_sec", &persist_ok);
        uint64_t t = somme(ata_s, ata_ok, nvme_r_s, nvme_r_ok, &disque_ok);
        t = somme(t, disque_ok, nvme_w_s, nvme_w_ok, &disque_ok);
        if (disque_ok && t > pic_disque) pic_disque = t;
        mes_histo_pousse(&h_disque, disque_ok ? (int)(t * 1000 / pic_disque) : -1);
    }
    if (mes_ligne(tampon, "NET_METRICS ", ligne, sizeof ligne) == 0) {
        nic_present = (int)mes_valeur(ligne, "nic_present", &ok) && ok;
        rx_s = mes_valeur(ligne, "rx_bytes_per_sec", &rx_ok);
        tx_s = mes_valeur(ligne, "tx_bytes_per_sec", &tx_ok);
        rx_total = mes_valeur(ligne, "rx_bytes", &rx_tot_ok);
        tx_total = mes_valeur(ligne, "tx_bytes", &tx_tot_ok);
        uint64_t t = somme(rx_s, rx_ok, tx_s, tx_ok, &reseau_ok);
        if (reseau_ok && t > pic_reseau) pic_reseau = t;
        mes_histo_pousse(&h_reseau, reseau_ok ? (int)(t * 1000 / pic_reseau) : -1);
    }
    if (mes_ligne(tampon, "GPU_METRICS ", ligne, sizeof ligne) == 0) {
        const char *b = strstr(ligne, " desktop_backend=");
        if (b) { b += 17; snprintf(backend, sizeof backend, "%.*s", (int)strcspn(b, " "), b); }
        virgl_trames = mes_valeur(ligne, "virgl_frames", &virgl_ok);
        gpu_ligne = 1;
    }
}

/* --- dessin ---------------------------------------------------------------- */

static void carte(int x, int y, int l, int h, const char *titre)
{
    at_carte(cg_toile(), x, y, l, h);
    cg_texte(&cg_p13, x + 12, y + 9, titre, ENCRE, 1, x + l - 10);
}

/* Courbe de l'historique, 1 point par seconde ; les trous (-1) restent des trous. */
static void courbe(int x, int y, int l, int h, const struct mes_histo *hi, uint32_t couleur)
{
    const struct at_toile *t = cg_toile();
    at_pave(t, x, y, l, h, 6, AT_VOILE, 14);
    for (int g = 1; g < 4; g++) at_pave(t, x, y + h * g / 4, l, 1, 0, AT_VOILE, 14);
    int avant = -1, x_avant = 0;
    for (unsigned i = 0; i < hi->n; i++) {
        int v = mes_histo_point(hi, i);
        if (v < 0) { avant = -1; continue; }
        int px = x + (int)((int64_t)i * (l - 1) / (MES_HISTO - 1)) + (int)((MES_HISTO - hi->n) * (int64_t)(l - 1) / (MES_HISTO - 1));
        int hauteur = (int)((int64_t)(h - 2) * (v > 1000 ? 1000 : v) / 1000);
        /* L'aire sous la courbe en transparence, puis son trait. */
        if (avant < 0) { avant = hauteur; x_avant = px; }
        for (int c = x_avant; c <= px; c++) {
            int k = px > x_avant ? avant + (hauteur - avant) * (c - x_avant) / (px - x_avant) : hauteur;
            if (c > x_avant || c == px) at_pave(t, c, y + h - 1 - k, 1, k + 1, 0, couleur, 46);
            at_pave(t, c, y + h - 2 - k, 1, 2, 0, couleur, 235);
        }
        avant = hauteur; x_avant = px;
    }
}

static void debit(char *s, size_t n, uint64_t v, int ok)
{
    if (!ok) { snprintf(s, n, "N/A"); return; }
    char o[24];
    mes_octets(o, sizeof o, v);
    snprintf(s, n, "%s/s", o);
}

static void ligne_kv(int x, int y, int xd, const char *k, const char *v, uint32_t c)
{
    cg_texte(&cg_p12, x, y, k, DOUCE, 0, xd);
    cg_texte_droite(&cg_p12, xd, y, v, c, 0);
}

static void dessine(uint32_t l, uint32_t h)
{
    int W = (int)l, H = (int)h;
    cg_boite(0, 0, W, H, AT_CONTENU);
    at_barre(cg_toile(), 0, 40, 0);
    cg_texte(&cg_p14, 14, 11, "Activité", ENCRE, 1, W);
    char s[96], p[16], a[32], b[32];
    mes_pm(p, sizeof p, charge_globale);
    snprintf(s, sizeof s, "CPU %s · %zu cœurs logiques", p, n_coeurs);
    cg_texte_droite(&cg_p13, W - 14, 13, s, DOUCE, 0);

    int m = 10, y = 50;
    int colw = (W - 3 * m) / 2;
    int x2 = m + colw + m;

    /* CPU : charge globale, courbe, puis un cœur par ligne. */
    int cpu_h = H - y - m - 6;
    if (cpu_h < 140) cpu_h = 140;
    carte(m, y, colw, cpu_h, "Processeur");
    courbe(m + 10, y + 32, colw - 20, 56, &h_cpu, CYAN);
    int cy = y + 98;
    cg_texte(&cg_p12, m + 10, cy, "Fréquence effective", DOUCE, 0, m + colw - 10);
    cg_texte_droite(&cg_p12, m + colw - 10, cy, "N/A (APERF/MPERF non lus)", DOUCE, 0);
    cy += 18;
    cg_texte(&cg_p12, m + 10, cy, "Température", DOUCE, 0, m + colw - 10);
    cg_texte_droite(&cg_p12, m + colw - 10, cy, "N/A (aucun capteur lu)", DOUCE, 0);
    cy += 24;
    int cols = n_coeurs > 8 && colw > 380 ? 2 : 1;
    int cell = (colw - 20) / cols;
    for (size_t i = 0; i < n_coeurs; i++) {
        int cx = m + 10 + (int)(i % cols) * cell, ly = cy + (int)(i / cols) * 20;
        if (ly + 16 > y + cpu_h - 6) break;
        snprintf(s, sizeof s, "CPU %zu", i);
        cg_texte(&cg_p12, cx, ly, s, DOUCE, 0, cx + 50);
        int pm = coeurs[i].present ? charge_coeur[i] : -1;
        at_jauge(cg_toile(), cx + 52, ly + 5, cell - 52 - 64, 6, pm, pm > 850 ? OR : AT_ACCENT);
        mes_pm(p, sizeof p, pm);
        cg_texte_droite(&cg_p12, cx + cell - 8, ly, p, ENCRE, 0);
    }

    /* Memoire. */
    int h1 = 110;
    carte(x2, y, colw, h1, "Mémoire");
    courbe(x2 + 10, y + 32, colw - 20, 40, &h_ram, VIOLET);
    if (ram_ok) {
        mes_octets(a, sizeof a, ram_utilisee);
        mes_octets(b, sizeof b, ram_totale - ram_utilisee);
        snprintf(s, sizeof s, "%s utilisés · %s disponibles", a, b);
    } else snprintf(s, sizeof s, "N/A");
    cg_texte(&cg_p12, x2 + 10, y + 82, s, ENCRE, 0, x2 + colw - 10);

    /* Stockage. */
    int y2 = y + h1 + m, h2 = 130;
    carte(x2, y2, colw, h2, "Stockage");
    courbe(x2 + 10, y2 + 32, colw - 20, 40, &h_disque, VERT);
    debit(a, sizeof a, nvme_r_s, nvme_r_ok);
    debit(b, sizeof b, nvme_w_s, nvme_w_ok);
    snprintf(s, sizeof s, "NVMe  lecture %s · écriture %s", a, b);
    cg_texte(&cg_p12, x2 + 10, y2 + 80, s, ENCRE, 0, x2 + colw - 10);
    debit(a, sizeof a, ata_s, ata_ok);
    debit(b, sizeof b, persist_s, persist_ok);
    snprintf(s, sizeof s, "ATA  lecture %s · persistance %s", a, b);
    cg_texte(&cg_p12, x2 + 10, y2 + 100, s, ENCRE, 0, x2 + colw - 10);

    /* Reseau. */
    int y3 = y2 + h2 + m, h3 = 110;
    carte(x2, y3, colw, h3, "Réseau");
    if (!nic_present) {
        cg_texte(&cg_p12, x2 + 10, y3 + 36, "Aucune carte réseau initialisée (N/A)", DOUCE, 0, x2 + colw - 10);
    } else {
        courbe(x2 + 10, y3 + 32, colw - 20, 40, &h_reseau, OR);
        debit(a, sizeof a, rx_s, rx_ok);
        debit(b, sizeof b, tx_s, tx_ok);
        snprintf(s, sizeof s, "Reçu %s · émis %s", a, b);
        cg_texte(&cg_p12, x2 + 10, y3 + 80, s, ENCRE, 0, x2 + colw - 10);
    }

    /* GPU. */
    int y4 = y3 + h3 + m, h4 = y + cpu_h - y4;
    if (h4 >= 60) {
        carte(x2, y4, colw, h4, "Graphique");
        ligne_kv(x2 + 10, y4 + 32, x2 + colw - 10, "Affichage", gpu_ligne ? backend : "N/A", ENCRE);
        if (virgl_ok) {
            snprintf(s, sizeof s, "%llu", (unsigned long long)virgl_trames);
            ligne_kv(x2 + 10, y4 + 50, x2 + colw - 10, "Trames VirGL", s, ENCRE);
        }
        if (h4 >= 90) ligne_kv(x2 + 10, y4 + 68, x2 + colw - 10, "Utilisation GPU", "N/A (aucun compteur matériel)", DOUCE);
    }
}

static void dessine_avec_releve(uint32_t l, uint32_t h)
{
    uint64_t t = maintenant_ns();
    if (!dernier_ns || t - dernier_ns >= 900000000ull) { releve(); dernier_ns = t; }
    dessine(l, h);
}

int main(void)
{
    releve();
    struct cg_app app = {
        .titre = "Moniteur système", .largeur = 760, .hauteur = 480, .periode_ms = 1000,
        .dessine = dessine_avec_releve,
    };
    return cg_lance(&app);
}
