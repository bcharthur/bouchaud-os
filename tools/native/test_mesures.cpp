// Tests hote de userland/libs/mesures/mesures.h : l'analyse des releves du noyau
// et les calculs du Moniteur systeme et du Gestionnaire de taches.
#include "../../userland/libs/mesures/mesures.h"
#include <cassert>
#include <cstdio>
#include <cstring>

int main()
{
    // /proc/stat : global + deux coeurs, un trou (cpu1 absent) puis cpu2.
    const char *stat =
        "cpu  300 0 100 600 0 0 0 0 0 0\n"
        "cpu0 100 0 50 350 0 0 0 0 0 0\n"
        "cpu2 200 0 50 250 0 0 0 0 0 0\n"
        "intr 1\n";
    mes_cpu global, coeurs[MES_MAX_COEURS];
    size_t n = mes_parse_stat(stat, &global, coeurs, MES_MAX_COEURS);
    assert(n == 3);
    assert(global.present && global.user == 300 && global.system == 100 && global.idle == 600);
    assert(coeurs[0].present && !coeurs[1].present && coeurs[2].present);

    // Charge par coeur : 50 ticks occupes sur 100 -> 500 pour mille.
    mes_cpu apres = coeurs[0];
    apres.user += 30;
    apres.system += 20;
    apres.idle += 50;
    assert(mes_charge_pm(&coeurs[0], &apres) == 500);
    assert(mes_charge_pm(&coeurs[1], &apres) == -1);   // coeur absent : pas de zero invente
    assert(mes_charge_pm(&coeurs[0], &coeurs[0]) == -1); // aucun temps ecoule
    mes_cpu recul = coeurs[0];
    recul.idle -= 1;
    assert(mes_charge_pm(&coeurs[0], &recul) == -1);      // compteur qui recule

    // Le texte du noyau pour un processus (format de proc_stat_processus).
    const char *pid = "12 (notes-gui) S 1 0 0 0 0 0 0 0 0 0 250 50 0 0 0 0 3 0 0 8388608 400\n";
    mes_proc a, b;
    assert(mes_parse_pid_stat(pid, &a) == 0);
    assert(a.pid == 12 && a.ppid == 1 && a.etat == 'S' && a.fils == 3);
    assert(!strcmp(a.nom, "notes-gui") && a.user == 250 && a.system == 50);
    assert(a.vsize == 8388608 && a.rss_pages == 400);
    // Un nom avec des parentheses et un espace ne decale pas les champs.
    assert(mes_parse_pid_stat("7 (a (b) c) R 1 0 0 0 0 0 0 0 0 0 1 2 0 0 0 0 1 0 0 4096 2\n", &b) == 0);
    assert(b.pid == 7 && !strcmp(b.nom, "a (b) c") && b.user == 1 && b.rss_pages == 2);
    assert(mes_parse_pid_stat("7 (court) R 1 0 0\n", &b) == -1);
    assert(mes_parse_pid_stat("n'importe quoi", &b) == -1);

    // CPU d'un processus : 100 ticks (1 s) en 2 s sur 4 coeurs = 12,5 % -> 125.
    b = a;
    b.user += 80;
    b.system += 20;
    assert(mes_proc_pm(&a, &b, 2000000000ull, 4) == 125);
    assert(mes_proc_pm(&a, &b, 0, 4) == -1);
    assert(mes_proc_pm(&b, &a, 2000000000ull, 4) == -1); // recul : processus recycle
    b.user += 100000;
    assert(mes_proc_pm(&a, &b, 1000000000ull, 1) == 1000); // plafonne, jamais > 100 %

    // Fenetres : pid, fenetre integree, titre avec espaces et signes.
    mes_fenetre f;
    assert(mes_parse_fenetre("FENETRE id=3 pid=12 etat=ouverte titre=Bouchaud Notes - a=b\n", &f) == 0);
    assert(f.id == 3 && f.pid == 12 && !f.reduite && !strcmp(f.titre, "Bouchaud Notes - a=b"));
    assert(mes_parse_fenetre("FENETRE id=9 pid=- etat=reduite titre=Terminal", &f) == 0);
    assert(f.id == 9 && f.pid == 0 && f.reduite && !strcmp(f.titre, "Terminal"));
    assert(mes_parse_fenetre("FENETRE id=x", &f) == -1);
    assert(mes_parse_fenetre("autre chose", &f) == -1);

    // Metriques : N/A reste absent.
    const char *m =
        "SYSTEM_METRICS version=1 cpu_online=8 cpu_busy_pct=N/A ram_used_bytes=1048576 ram_total_bytes=4194304\n"
        "NET_METRICS monotonic_ns=5 nic_present=1 rx_bytes=2048 tx_bytes=1024 rx_bytes_per_sec=N/A tx_bytes_per_sec=512\n";
    char ligne[512];
    int ok;
    assert(mes_ligne(m, "SYSTEM_METRICS ", ligne, sizeof ligne) == 0);
    assert(mes_valeur(ligne, "ram_used_bytes", &ok) == 1048576 && ok);
    mes_valeur(ligne, "cpu_busy_pct", &ok);
    assert(!ok);
    mes_valeur(ligne, "inexistant", &ok);
    assert(!ok);
    assert(mes_ligne(m, "NET_METRICS ", ligne, sizeof ligne) == 0);
    mes_valeur(ligne, "rx_bytes_per_sec", &ok);
    assert(!ok);
    assert(mes_valeur(ligne, "tx_bytes_per_sec", &ok) == 512 && ok);
    assert(mes_valeur(ligne, "rx_bytes", &ok) == 2048 && ok); // « rx_bytes » n'est pas « rx_bytes_per_sec »
    assert(mes_ligne(m, "GPU_METRICS ", ligne, sizeof ligne) == -1);

    // Carte graphique : une absence reste une absence, et « clock_mhz » n'est
    // pas « memory_clock_mhz ».
    const char *carte = "GPU_DEVICE monotonic_ns=5 memory_clock_mhz=1600 clock_mhz=N/A temperature_c=62 name=AMD Radeon Graphics\n";
    assert(mes_ligne(carte, "GPU_DEVICE ", ligne, sizeof ligne) == 0);
    assert(mes_valeur(ligne, "memory_clock_mhz", &ok) == 1600 && ok);
    mes_valeur(ligne, "clock_mhz", &ok);
    assert(!ok);
    assert(strcmp(strstr(ligne, " name=") + 6, "AMD Radeon Graphics") == 0);

    // Historique : anneau, du plus ancien au plus recent.
    mes_histo h;
    memset(&h, 0, sizeof h);
    for (int i = 0; i < MES_HISTO + 5; i++)
        mes_histo_pousse(&h, i);
    assert(h.n == MES_HISTO);
    assert(mes_histo_point(&h, 0) == 5 && mes_histo_point(&h, MES_HISTO - 1) == MES_HISTO + 4);
    assert(mes_histo_point(&h, MES_HISTO) == -1);

    // Affichage.
    char s[32];
    mes_octets(s, sizeof s, 512);
    assert(!strcmp(s, "512 o"));
    mes_octets(s, sizeof s, 1536);
    assert(!strcmp(s, "1,5 Kio"));
    mes_octets(s, sizeof s, 3ull << 30);
    assert(!strcmp(s, "3,0 Gio"));
    mes_pm(s, sizeof s, 253);
    assert(!strcmp(s, "25,3 %"));
    mes_pm(s, sizeof s, -1);
    assert(!strcmp(s, "N/A"));

    std::puts("mesures : stat par coeur, processus, fenetres, metriques N/A, historique, affichage : ok");
}
