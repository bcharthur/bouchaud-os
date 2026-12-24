/*
 * MONITEUR-GUI -- Moniteur systeme de Bouchaud OS (ring 3).
 *
 * Le systeme vu d'en haut : charge de chaque cœur logique, memoire, stockage,
 * reseau, GPU, avec un historique de deux minutes. Les processus et la fermeture
 * d'applications sont l'affaire du Gestionnaire de taches, une autre application.
 *
 * Sources, toutes fournies par le noyau :
 *   /proc/stat                 cpu, cpuN  -> charge globale et par cœur
 *   /proc/bouchaud/metrics     SYSTEM_/DISK_/GPU_/NET_METRICS,
 *                              GPU_DEVICE, CPU_DEVICE
 *
 * Ce que le noyau ne mesure pas est dit « N/A », jamais remplace par un zero.
 * Les memes chiffres, pour un programme : /proc/bouchaud/metrics.json.
 */
#include "client_gui.h"
#include "mesures.h"

#define ENCRE AT_ENCRE
#define DOUCE AT_DOUCE
#define OR AT_ALERTE
#define CYAN AT_CYAN
#define VERT AT_SUCCES
#define VIOLET AT_VIOLET
#define ORANGE 0xf08a5d

struct valeur { uint64_t v; int ok; };

static struct mes_cpu cpu_global, cpu_global_av, coeurs[MES_MAX_COEURS], coeurs_av[MES_MAX_COEURS];
static size_t n_coeurs;
static int charge_globale = -1, charge_coeur[MES_MAX_COEURS];
static struct mes_histo h_cpu, h_ram, h_disque, h_reseau;
static uint64_t ram_utilisee, ram_totale;
static int ram_ok, disque_ok, reseau_ok;
static uint64_t ata_s, nvme_r_s, nvme_w_s, persist_s, rx_s, tx_s, rx_total, tx_total;
static int ata_ok, nvme_r_ok, nvme_w_ok, persist_ok, rx_ok, tx_ok, rx_tot_ok, tx_tot_ok, nic_present;
static char backend[48] = "N/A";
static int gpu_ligne;
static struct mes_histo h_gpu, h_puissance;
static struct valeur cpu_mhz, cpu_moyenne, cpu_c;
static struct {
    char nom[64];
    struct valeur occupation, mhz, mem_mhz, temperature, puce, puissance, limite, bride, mem, mem_total,
                  programmes, travaux, fautes, hz, manques, images;
} gpu;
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

static struct valeur champ(const char *ligne, const char *nom)
{
    struct valeur v;
    v.v = mes_valeur(ligne, nom, &v.ok);
    return v;
}

static void releve_materiel(const char *tampon)
{
    char ligne[1024];
    memset(&gpu, 0, sizeof gpu);
    if (mes_ligne(tampon, "GPU_METRICS ", ligne, sizeof ligne) == 0) gpu.occupation = champ(ligne, "utilization_pct");
    if (mes_ligne(tampon, "GPU_DEVICE ", ligne, sizeof ligne) == 0) {
        gpu.mhz = champ(ligne, "clock_mhz");
        gpu.mem_mhz = champ(ligne, "memory_clock_mhz");
        gpu.temperature = champ(ligne, "temperature_c");
        gpu.puce = champ(ligne, "package_c");
        gpu.puissance = champ(ligne, "package_power_w");
        gpu.limite = champ(ligne, "power_limit_w");
        gpu.bride = champ(ligne, "throttle_bits");
        gpu.mem = champ(ligne, "memory_used_bytes");
        gpu.mem_total = champ(ligne, "memory_total_bytes");
        gpu.programmes = champ(ligne, "clients");
        gpu.travaux = champ(ligne, "jobs_per_sec");
        gpu.fautes = champ(ligne, "faults");
        gpu.hz = champ(ligne, "display_millihz");
        gpu.manques = champ(ligne, "display_missed");
        gpu.images = champ(ligne, "desktop_fps");
        /* Le nom finit la ligne : il contient des espaces. */
        const char *n = strstr(ligne, " name=");
        if (n) snprintf(gpu.nom, sizeof gpu.nom, "%s", n + 6);
    }
    cpu_mhz.ok = cpu_moyenne.ok = cpu_c.ok = 0;
    if (mes_ligne(tampon, "CPU_DEVICE ", ligne, sizeof ligne) == 0) {
        cpu_mhz = champ(ligne, "max_mhz");
        cpu_moyenne = champ(ligne, "mean_mhz");
        cpu_c = champ(ligne, "temperature_c");
    }
    mes_histo_pousse(&h_gpu, gpu.occupation.ok ? (int)gpu.occupation.v * 10 : -1);
    uint64_t plafond = gpu.limite.ok && gpu.limite.v ? gpu.limite.v : 65;
    mes_histo_pousse(&h_puissance, gpu.puissance.ok ? (int)(gpu.puissance.v * 1000 / plafond) : -1);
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
    releve_materiel(tampon);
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

/* Un chiffre mesure, ou « N/A » : jamais un zero a la place d'une absence. */
static const char *nombre(char *s, size_t n, struct valeur v, const char *unite)
{
    if (v.ok) snprintf(s, n, "%llu%s", (unsigned long long)v.v, unite);
    else snprintf(s, n, "N/A");
    return s;
}

/* Une tuile : le chiffre d'abord, sa courbe derriere. */
static void tuile(int x, int y, int l, int h, const char *nom, const char *valeur, const char *detail,
                  const struct mes_histo *hi, uint32_t couleur)
{
    at_carte(cg_toile(), x, y, l, h);
    if (hi) courbe(x + 8, y + h - 34, l - 16, 26, hi, couleur);
    cg_texte(&cg_p12, x + 12, y + 9, nom, DOUCE, 0, x + l - 8);
    cg_texte(&cg_p16, x + 12, y + 26, valeur, ENCRE, 1, x + l - 8);
    if (detail) cg_texte_droite(&cg_p12, x + l - 12, y + 30, detail, DOUCE, 0);
}

static const char *bride(void)
{
    if (!gpu.bride.ok) return "N/A";
    if (!gpu.bride.v) return "aucun";
    /* Bits de THROTTLER_STATUS (smu12_driver_if.h). */
    if (gpu.bride.v & (1u << 4 | 1u << 5 | 1u << 6 | 1u << 9 | 1u << 10)) return "chaleur";
    return "puissance";
}

static void carte_graphique(int x, int y, int l, int h)
{
    char s[96], a[32], b[32];
    carte(x, y, l, h, "Carte graphique");
    cg_texte_droite(&cg_p12, x + l - 12, y + 10, gpu.nom[0] ? gpu.nom : "N/A", DOUCE, 0);
    /* Six lignes de chiffres dessous ; la courbe prend le reste. */
    int g = h - 32 - 10 - 6 * 19 - 8;
    if (g < 44) g = 44;
    courbe(x + 10, y + 32, l - 20, g, &h_gpu, ORANGE);
    int xm = x + l / 2, ly = y + 32 + g + 10, d1 = xm - 12, d2 = x + l - 12;
    ligne_kv(x + 12, ly, d1, "Occupation", nombre(s, sizeof s, gpu.occupation, " %"), ENCRE);
    ligne_kv(xm + 4, ly, d2, "Fréquence", nombre(s, sizeof s, gpu.mhz, " MHz"), ENCRE);
    ly += 19;
    if (gpu.mem.ok && gpu.mem_total.ok) {
        mes_octets(a, sizeof a, gpu.mem.v); mes_octets(b, sizeof b, gpu.mem_total.v);
        snprintf(s, sizeof s, "%s / %s", a, b);
    } else snprintf(s, sizeof s, "N/A");
    ligne_kv(x + 12, ly, d1, "Mémoire", s, ENCRE);
    ligne_kv(xm + 4, ly, d2, "Fréq. mémoire", nombre(s, sizeof s, gpu.mem_mhz, " MHz"), ENCRE);
    ly += 19;
    ligne_kv(x + 12, ly, d1, "Température", nombre(s, sizeof s, gpu.temperature, " °C"), gpu.temperature.ok && gpu.temperature.v >= 90 ? OR : ENCRE);
    ligne_kv(xm + 4, ly, d2, "Bridage", bride(), gpu.bride.ok && gpu.bride.v ? OR : ENCRE);
    ly += 19;
    if (gpu.images.ok && gpu.hz.ok) snprintf(s, sizeof s, "%llu sur %llu", (unsigned long long)gpu.images.v, (unsigned long long)(gpu.hz.v + 500) / 1000);
    else nombre(s, sizeof s, gpu.images, "");
    ligne_kv(x + 12, ly, d1, "Images/s", s, ENCRE);
    ligne_kv(xm + 4, ly, d2, "Images manquées", nombre(s, sizeof s, gpu.manques, ""), ENCRE);
    ly += 19;
    if (ly + 14 > y + h) return;
    snprintf(s, sizeof s, "%s", nombre(a, sizeof a, gpu.programmes, ""));
    ligne_kv(x + 12, ly, d1, "Programmes 3D", s, ENCRE);
    ligne_kv(xm + 4, ly, d2, "Travaux/s", nombre(s, sizeof s, gpu.travaux, ""), ENCRE);
    ly += 19;
    if (ly + 14 > y + h) return;
    ligne_kv(x + 12, ly, d1, "Composition", gpu_ligne ? backend : "N/A", ENCRE);
    ligne_kv(xm + 4, ly, d2, "Pannes relevées", nombre(s, sizeof s, gpu.fautes, ""), gpu.fautes.ok && gpu.fautes.v ? OR : ENCRE);
}

static void dessine(uint32_t l, uint32_t h)
{
    int W = (int)l, H = (int)h;
    cg_boite(0, 0, W, H, AT_CONTENU);
    at_barre(cg_toile(), 0, 40, 0);
    cg_texte(&cg_p14, 14, 11, "Activité", ENCRE, 1, W);
    char s[96], p[16], a[32], b[32];
    snprintf(s, sizeof s, "%zu cœurs logiques", n_coeurs);
    cg_texte_droite(&cg_p13, W - 14, 13, s, DOUCE, 0);

    /* L'essentiel d'un coup d'œil. */
    int m = 10, y = 50, ht = 84, lt = (W - 5 * m) / 4;
    mes_pm(p, sizeof p, charge_globale);
    tuile(m, y, lt, ht, "Processeur", p, nombre(a, sizeof a, cpu_mhz, " MHz"), &h_cpu, CYAN);
    tuile(m + (lt + m), y, lt, ht, "Carte graphique", nombre(b, sizeof b, gpu.occupation, " %"), nombre(a, sizeof a, gpu.mhz, " MHz"), &h_gpu, ORANGE);
    if (ram_ok) snprintf(p, sizeof p, "%llu %%", (unsigned long long)(ram_utilisee * 100 / ram_totale)); else snprintf(p, sizeof p, "N/A");
    if (ram_ok) mes_octets(a, sizeof a, ram_utilisee); else snprintf(a, sizeof a, "N/A");
    tuile(m + 2 * (lt + m), y, lt, ht, "Mémoire", p, a, &h_ram, VIOLET);
    snprintf(s, sizeof s, "%s", nombre(a, sizeof a, gpu.puissance, " W"));
    tuile(m + 3 * (lt + m), y, lt, ht, "Puissance de la puce", s, nombre(b, sizeof b, gpu.puce, " °C"), &h_puissance, OR);
    y += ht + m;

    int colw = (W - 3 * m) / 2, x2 = m + colw + m;
    /* CPU : courbe, frequence, temperature, puis un cœur par ligne. */
    int cpu_h = H - y - m;
    if (cpu_h < 140) cpu_h = 140;
    carte(m, y, colw, cpu_h, "Processeur");
    int cols = n_coeurs > 8 && colw > 380 ? 2 : 1;
    int gc = cpu_h - 32 - 10 - 46 - 10 - (int)((n_coeurs + (size_t)cols - 1) / (size_t)cols) * 20;
    if (gc < 56) gc = 56;
    courbe(m + 10, y + 32, colw - 20, gc, &h_cpu, CYAN);
    int cy = y + 32 + gc + 10;
    if (cpu_mhz.ok && cpu_moyenne.ok) snprintf(s, sizeof s, "%llu MHz (moyenne %llu)", (unsigned long long)cpu_mhz.v, (unsigned long long)cpu_moyenne.v);
    else snprintf(s, sizeof s, "N/A");
    ligne_kv(m + 12, cy, m + colw - 12, "Fréquence la plus haute", s, ENCRE);
    ligne_kv(m + 12, cy + 19, m + colw - 12, "Cœur le plus chaud", nombre(s, sizeof s, cpu_c, " °C"), cpu_c.ok && cpu_c.v >= 90 ? OR : ENCRE);
    cy += 46;
    int cell = (colw - 20) / cols;
    for (size_t i = 0; i < n_coeurs; i++) {
        int cx = m + 12 + (int)(i % cols) * cell, ly = cy + (int)(i / cols) * 20;
        if (ly + 16 > y + cpu_h - 6) break;
        snprintf(s, sizeof s, "CPU %zu", i);
        cg_texte(&cg_p12, cx, ly, s, DOUCE, 0, cx + 50);
        int pm = coeurs[i].present ? charge_coeur[i] : -1;
        at_jauge(cg_toile(), cx + 52, ly + 5, cell - 52 - 64, 6, pm, pm > 850 ? OR : AT_ACCENT);
        mes_pm(p, sizeof p, pm);
        cg_texte_droite(&cg_p12, cx + cell - 12, ly, p, ENCRE, 0);
    }

    int bas = y + cpu_h, h_petite = 82, hg = cpu_h - 2 * (h_petite + m);
    if (hg < 160) hg = 160;
    carte_graphique(x2, y, colw, hg);

    int y2 = y + hg + m;
    if (y2 + h_petite <= bas) {
        carte(x2, y2, colw, h_petite, "Stockage");
        courbe(x2 + 10, y2 + 30, colw - 20, 22, &h_disque, VERT);
        if (nvme_r_ok || nvme_w_ok) { debit(a, sizeof a, nvme_r_s, nvme_r_ok); debit(b, sizeof b, nvme_w_s, nvme_w_ok); }
        else { debit(a, sizeof a, ata_s, ata_ok); debit(b, sizeof b, persist_s, persist_ok); }
        snprintf(s, sizeof s, "%s  lecture %s · écriture %s", nvme_r_ok || nvme_w_ok ? "NVMe" : "ATA", a, b);
        cg_texte(&cg_p12, x2 + 12, y2 + 58, s, ENCRE, 0, x2 + colw - 10);
    }
    int y3 = y2 + h_petite + m;
    if (y3 + h_petite <= bas) {
        carte(x2, y3, colw, h_petite, "Réseau");
        if (!nic_present) cg_texte(&cg_p12, x2 + 12, y3 + 36, "Aucune carte réseau initialisée (N/A)", DOUCE, 0, x2 + colw - 10);
        else {
            courbe(x2 + 10, y3 + 30, colw - 20, 22, &h_reseau, OR);
            debit(a, sizeof a, rx_s, rx_ok); debit(b, sizeof b, tx_s, tx_ok);
            snprintf(s, sizeof s, "Reçu %s · émis %s", a, b);
            cg_texte(&cg_p12, x2 + 12, y3 + 58, s, ENCRE, 0, x2 + colw - 10);
        }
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
        .titre = "Moniteur système", .largeur = 980, .hauteur = 660, .periode_ms = 1000,
        .dessine = dessine_avec_releve,
    };
    return cg_lance(&app);
}
