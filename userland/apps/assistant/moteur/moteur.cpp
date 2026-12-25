// BOUCHAUD_ASSISTANT_V1 : le moteur de l'Assistant, au-dessus de libllama.
//
// Un programme sans reseau ni fichier autre que le modele : il lit des ordres
// sur l'entree standard et ecrit le texte produit sur la sortie. La fenetre
// (`assistant-gui`) tient la conversation et la sert mot a mot.
//
//   N\n               oublie tout
//   T<octets>\n<texte>  ajoute ce texte (gabarit ChatML compris) et repond
//   S\n               pendant une reponse : arrete
//
// Sortie : du texte UTF-8, puis un octet de fin : 04 fini, 18 plus de place
// (rien n'a ete ajoute), 15 erreur. 06 au demarrage : modele pret.
#include "llama.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <poll.h>
#include <string>
#include <unistd.h>
#include <vector>

static const int CONTEXTE = 8192, LOT = 512, REPONSE_MAX = 1024;

static bool lis(char *b, size_t n)
{
    while (n) { ssize_t r = read(0, b, n); if (r <= 0) return false; b += r; n -= (size_t)r; }
    return true;
}
static bool ligne(std::string &s)
{
    s.clear();
    char c;
    while (lis(&c, 1)) { if (c == '\n') return true; if (s.size() > 32) return false; s += c; }
    return false;
}
static void dis(const char *b, size_t n)
{ while (n) { ssize_t r = write(1, b, n); if (r <= 0) _exit(0); b += r; n -= (size_t)r; } }
static void fin(char c) { dis(&c, 1); }

// Un arret demande, ou la fenetre fermee.
static bool interrompu()
{
    struct pollfd p = { 0, POLLIN, 0 };
    if (poll(&p, 1, 0) <= 0) return false;
    std::string s;
    if (!ligne(s)) _exit(0);
    return true;
}

int main(int argc, char **argv)
{
    if (argc != 3) { fprintf(stderr, "usage : %s MODELE FILS\n", argv[0]); return 2; }
    llama_backend_init();
    llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    llama_model *modele = llama_model_load_from_file(argv[1], mp);
    if (!modele) { fin(0x15); return 1; }
    const llama_vocab *vocab = llama_model_get_vocab(modele);
    llama_context_params cp = llama_context_default_params();
    cp.n_ctx = CONTEXTE; cp.n_batch = LOT; cp.n_ubatch = LOT;
    // Lire la question est du calcul, court : le double de fils. Ecrire attend
    // la memoire, longtemps, et la dispute au bureau.
    cp.n_threads = atoi(argv[2]) > 0 ? atoi(argv[2]) : 2;
    cp.n_threads_batch = cp.n_threads * 2;
    cp.no_perf = true;
    llama_context *ctx = llama_init_from_model(modele, cp);
    if (!ctx) { fin(0x15); return 1; }

    llama_sampler *choix = llama_sampler_chain_init(llama_sampler_chain_default_params());
    llama_sampler_chain_add(choix, llama_sampler_init_penalties(llama_vocab_n_tokens(vocab), 128, 1.05f, 0.0f, 0.0f));
    llama_sampler_chain_add(choix, llama_sampler_init_top_k(40));
    llama_sampler_chain_add(choix, llama_sampler_init_top_p(0.9f, 1));
    llama_sampler_chain_add(choix, llama_sampler_init_temp(0.3f));
    llama_sampler_chain_add(choix, llama_sampler_init_dist(LLAMA_DEFAULT_SEED));

    int place = 0;
    fin(0x06);
    std::string ordre;
    while (ligne(ordre)) {
        if (ordre == "N") { llama_memory_clear(llama_get_memory(ctx), true); llama_sampler_reset(choix); place = 0; continue; }
        if (ordre.empty() || ordre[0] != 'T') continue; // un arret arrive trop tard
        size_t n = strtoul(ordre.c_str() + 1, nullptr, 10);
        if (n == 0 || n > 1 << 20) { fin(0x15); return 1; }
        std::string texte(n, 0);
        if (!lis(&texte[0], n)) return 0;
        std::vector<llama_token> j(n + 8);
        int nj = llama_tokenize(vocab, texte.data(), (int)n, j.data(), (int)j.size(), false, true);
        if (nj <= 0) { fin(0x15); continue; }
        if (place + nj + 256 > CONTEXTE) { fin(0x18); continue; }
        bool arret = false, faux = false;
        for (int i = 0; i < nj && !faux; i += LOT) {
            int k = nj - i < LOT ? nj - i : LOT;
            faux = llama_decode(ctx, llama_batch_get_one(j.data() + i, k)) != 0;
            place += k;
        }
        for (int i = 0; i < REPONSE_MAX && place < CONTEXTE - 1 && !faux && !arret; i++) {
            llama_token t = llama_sampler_sample(choix, ctx, -1);
            if (llama_vocab_is_eog(vocab, t)) break;
            char b[256];
            int l = llama_token_to_piece(vocab, t, b, sizeof b, 0, false);
            if (l > 0) dis(b, (size_t)l);
            faux = llama_decode(ctx, llama_batch_get_one(&t, 1)) != 0;
            place++;
            arret = interrompu();
        }
        fin(faux ? 0x15 : 0x04);
    }
    return 0;
}
