// Banc hote de `Mp4Fragment.h`.
//   g++ -std=c++20 -O1 -g -fsanitize=address,undefined test_mp4_fragment.cpp -o t && ./t [init.mp4 segment.m4s]
// Avec deux fichiers : affiche le nombre de trames et la duree d'un vrai flux.
#include "Mp4Fragment.h"
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iterator>
#include <string>

using namespace bouchaud::mp4;
using Octets = std::vector<uint8_t>;

#define EXIGE(c)                                                 \
    do {                                                         \
        if (!(c)) {                                              \
            std::printf("ECHEC ligne %d : %s\n", __LINE__, #c); \
            std::exit(1);                                        \
        }                                                        \
    } while (0)

static Octets n(uint64_t v, int octets)
{
    Octets s;
    for (int i = octets - 1; i >= 0; --i)
        s.push_back(i < 8 ? uint8_t(v >> (8 * i)) : 0);
    return s;
}
static Octets operator+(Octets a, Octets const& b)
{
    a.insert(a.end(), b.begin(), b.end());
    return a;
}
static Octets boite(char const* t, Octets const& c)
{
    return n(c.size() + 8, 4) + Octets(t, t + 4) + c;
}

static Octets moov(char const* genre = "soun", char const* codec = "mp4a", int elst = 0)
{
    auto asc = Octets { 0x05, 0x80, 0x80, 0x80, 0x02, 0x12, 0x10 };
    auto dec = Octets { 0x04, uint8_t(13 + asc.size()), 0x40 } + Octets(12, 0) + asc;
    auto esds = boite("esds", n(0, 4) + Octets { 0x03, uint8_t(3 + dec.size()), 0, 1, 0 } + dec);
    auto mp4a = boite(codec, n(1, 8) + n(0, 8) + n(2, 2) + n(16, 2) + n(0, 4) + n(uint64_t(44100) << 16, 4) + esds);
    auto stbl = boite("stbl", boite("stsd", n(0, 4) + n(1, 4) + mp4a));
    auto mdia = boite("mdia", boite("mdhd", n(0, 12) + n(44100, 4) + n(0, 8)) + boite("hdlr", n(0, 8) + Octets(genre, genre + 4) + n(0, 13)) + boite("minf", stbl));
    auto edts = elst ? boite("edts", boite("elst", n(0, 4) + n(1, 4) + n(0, 4) + n(elst, 4) + n(0x10000, 4))) : Octets {};
    auto trak = boite("trak", boite("tkhd", n(0, 12) + n(7, 4) + n(0, 68)) + edts + mdia);
    return boite("mvhd", n(0, 100)) + trak + boite("mvex", boite("trex", n(0, 4) + n(7, 4) + n(1, 4) + n(1024, 4) + n(0, 4) + n(0, 4)));
}

// Trois trames de 5, 6 et 7 octets.
static Octets segment(size_t& mdat, uint32_t ajout = 0, uint32_t nombre = 3, uint32_t tfhd = 0x020000)
{
    auto fait = [&](uint32_t decalage) {
        auto traf = boite("traf", boite("tfhd", n(tfhd, 4) + n(7, 4)) + boite("tfdt", n(1, 1) + n(0, 3) + n(44100, 8))
            + boite("trun", n(0x201, 4) + n(nombre, 4) + n(decalage, 4) + n(5, 4) + n(6, 4) + n(7, 4)));
        return boite("moof", boite("mfhd", n(0, 8)) + traf);
    };
    mdat = fait(0).size() + 8;
    return fait(uint32_t(mdat) + ajout) + boite("mdat", Octets(18, 0xaa));
}

static Octets moov_image(int longueur = 3, int couleur = 1, char const* codec = "avc1")
{
    auto avcc = boite("avcC", Octets { 1, 100, 0, 31, uint8_t(0xfc | longueur), 0xe1, 0, 2, 0x67, 1, 1, 0, 1, 0x68, uint8_t(0xfc | couleur), 0xf8, 0xf8, 0 });
    auto avc1 = boite(codec, n(1, 8) + n(0, 16) + n(640, 2) + n(360, 2) + n(0, 50) + avcc + n(0, 4));
    auto mdia = boite("mdia", boite("mdhd", n(0, 12) + n(1000, 4) + n(0, 8)) + boite("hdlr", n(0, 8) + n(type("vide"), 4) + n(0, 13))
        + boite("minf", boite("stbl", boite("stsd", n(0, 4) + n(1, 4) + avc1))));
    auto edts = boite("edts", boite("elst", n(0, 4) + n(1, 4) + n(0, 4) + n(100, 4) + n(0x10000, 4)));
    auto trak = boite("trak", boite("tkhd", n(0, 12) + n(3, 4) + n(0, 68)) + edts + mdia);
    auto son = moov();
    auto place = std::search(son.begin(), son.end(), "trak", "trak" + 4) - son.begin() - 4;
    Octets piste_son(son.begin() + place, son.begin() + place + (son[place + 2] << 8 | son[place + 3]));
    return boite("mvhd", n(0, 12) + n(1000, 4) + n(0, 84)) + trak + piste_son
        + boite("mvex", boite("mehd", n(0, 4) + n(5000, 4)) + boite("trex", n(0, 4) + n(3, 4) + n(1, 4) + n(100, 4) + n(0, 4) + n(0x10000, 4)));
}

static Octets segment_image(size_t& mdat)
{
    auto fait = [&](uint32_t d) {
        auto image = boite("traf", boite("tfhd", n(0x020000, 4) + n(3, 4)) + boite("tfdt", n(0, 8))
            + boite("trun", n(0xa05, 4) + n(3, 4) + n(d, 4) + n(0x02000000, 4) + n(9, 4) + n(100, 4) + n(4, 4) + n(200, 4) + n(3, 4) + n(0, 4)));
        auto son = boite("traf", boite("tfhd", n(0x020000, 4) + n(7, 4)) + boite("tfdt", n(0, 8)) + boite("trun", n(0x201, 4) + n(1, 4) + n(d + 16, 4) + n(6, 4)));
        auto inconnue = boite("traf", boite("tfhd", n(0x020000, 4) + n(99, 4)) + boite("trun", n(0, 4)));
        return boite("moof", boite("mfhd", n(0, 8)) + image + inconnue + son);
    };
    mdat = fait(0).size() + 8;
    return fait(uint32_t(mdat)) + boite("mdat", Octets(22, 0xaa));
}

static Octets fichier(char const* chemin)
{
    std::ifstream f(chemin, std::ios::binary);
    return { std::istreambuf_iterator<char>(f), {} };
}

static int vrai_flux(char const* a, char const* b)
{
    std::optional<Film> film;
    size_t trames = 0, segments = 0;
    int64_t fin = 0, trou = 0;
    for (auto const& flux : { fichier(a), fichier(b) }) {
        for (size_t place = 0; place < flux.size();) {
            Entete e;
            if (lit_entete(flux.data() + place, flux.size() - place, e) != Lu::Oui || e.taille > flux.size() - place)
                break;
            if (e.type == type("moov"))
                film = lit_moov(flux.data() + place + e.entete, e.taille - e.entete);
            if (e.type == type("moof")) {
                Entete m;
                auto suivant = place + e.taille;
                if (lit_entete(flux.data() + suivant, flux.size() - suivant, m) != Lu::Oui || m.taille > flux.size() - suivant)
                    break;
                EXIGE(film.has_value() && m.type == type("mdat"));
                auto lues = lit_segment(*film, flux.data() + place, e.taille + m.taille, e.taille + m.entete);
                EXIGE(lues.has_value());
                for (auto const& t : *lues) {
                    if (trames++)
                        trou = std::max(trou, std::abs(t.instant_ns - fin));
                    fin = t.instant_ns + t.duree_ns;
                }
                ++segments;
            }
            place += e.taille;
        }
    }
    EXIGE(film.has_value());
    auto const* piste = &film->pistes[0];
    std::printf("pistes=%zu duree_ms=%lld image=%ux%u jeux=%zu ", film->pistes.size(), (long long)(film->duree_ns.value_or(0) / 1000000), piste->largeur, piste->hauteur, piste->jeux.size());
    std::printf("piste=%u echelle=%u frequence=%u canaux=%u config=%zu segments=%zu trames=%zu fin_ms=%lld plus_grand_trou_ns=%lld\n", piste->numero, piste->echelle,
        piste->frequence, piste->canaux, piste->configuration.size(), segments, trames, (long long)(fin / 1000000), (long long)trou);
    return 0;
}

int main(int argc, char** argv)
{
    if (argc == 3)
        return vrai_flux(argv[1], argv[2]);

    auto m = moov();
    auto film = lit_moov(m.data(), m.size());
    EXIGE(film.has_value() && film->pistes.size() == 1 && !film->duree_ns.has_value());
    auto const* piste = &film->pistes[0];
    EXIGE(piste->numero == 7 && piste->echelle == 44100 && piste->frequence == 44100 && piste->canaux == 2 && piste->duree == 1024);
    EXIGE((piste->configuration == Octets { 0x12, 0x10 }));

    auto refuse = [](Octets const& o) { return !lit_moov(o.data(), o.size()).has_value(); };
    EXIGE(refuse(moov("vide")));
    EXIGE(refuse(moov("soun", "enca")));
    EXIGE(refuse(moov("soun", "alac")));
    EXIGE(refuse(m + m)); // deux fois le meme numero

    size_t mdat;
    auto s = segment(mdat);
    auto trames = lit_segment(*film, s.data(), s.size(), mdat);
    EXIGE(trames.has_value() && trames->size() == 3);
    EXIGE((*trames)[0].debut == mdat && (*trames)[2].debut == mdat + 11 && (*trames)[2].taille == 7);
    EXIGE((*trames)[0].instant_ns == 1'000'000'000 && (*trames)[1].instant_ns == 1'023'219'954);

    auto d = moov("soun", "mp4a", 44100);
    auto decalee = lit_moov(d.data(), d.size());
    EXIGE(decalee.has_value());
    EXIGE((*lit_segment(*decalee, s.data(), s.size(), mdat))[0].instant_ns == 0);

    // Une trame hors du `mdat`, un nombre menteur, une adresse absolue.
    s = segment(mdat, 1);
    EXIGE(!lit_segment(*film, s.data(), s.size(), mdat));
    s = segment(mdat, 0, 0xffffffff);
    EXIGE(!lit_segment(*film, s.data(), s.size(), mdat));
    s = segment(mdat, 0, 3, 1);
    EXIGE(!lit_segment(*film, s.data(), s.size(), mdat));
    // hls.js n'ecrit pas `default-base-is-moof` : une seule piste, sans ambiguite.
    s = segment(mdat, 0, 3, 0);
    EXIGE(lit_segment(*film, s.data(), s.size(), mdat).has_value());

    // Image : ordre de decodage I P B, dates de presentation, image cle, SPS et PPS.
    auto mv = moov_image();
    auto image = lit_moov(mv.data(), mv.size());
    EXIGE(image.has_value() && image->pistes.size() == 2 && image->duree_ns == 5'000'000'000);
    EXIGE(image->pistes[0].genre == Genre::Image && image->pistes[0].largeur == 640 && image->pistes[0].hauteur == 360);
    EXIGE((image->pistes[0].jeux == Octets { 0, 0, 0, 2, 0x67, 1, 0, 0, 0, 1, 0x68 }));
    size_t mdat_image;
    auto si = segment_image(mdat_image);
    auto ti = lit_segment(*image, si.data(), si.size(), mdat_image);
    EXIGE(ti.has_value() && ti->size() == 4);
    EXIGE((*ti)[0].cle && !(*ti)[1].cle && !(*ti)[2].cle && (*ti)[3].cle && (*ti)[3].piste == 1);
    EXIGE((*ti)[0].instant_ns == 0 && (*ti)[1].instant_ns == 200'000'000 && (*ti)[2].instant_ns == 100'000'000);
    EXIGE((*ti)[0].decodage_ns == -100'000'000 && (*ti)[2].decodage_ns == 100'000'000);
    auto sans = moov_image(1, 1);
    EXIGE(refuse(sans));                  // longueurs sur deux octets
    EXIGE(refuse(moov_image(3, 0)));      // noir et blanc
    EXIGE(refuse(moov_image(3, 1, "encv")));

    Entete e;
    EXIGE(lit_entete(m.data(), 7, e) == Lu::Incomplet);
    auto nulle = n(0, 4) + n(type("mdat"), 4);
    EXIGE(lit_entete(nulle.data(), nulle.size(), e) == Lu::Invalide);

    // Coupures et octets abimes : jamais de lecture hors bornes (ASan), et toute
    // trame rendue reste dans le segment.
    s = segment(mdat);
    uint32_t g = 1;
    auto const son_m = m, son_s = s;
    auto const mdat_son = mdat;
    auto hasard = [&] { g ^= g << 13; g ^= g >> 17; g ^= g << 5; return g; };
    for (int tour = 0; tour < 200000; ++tour) {
        bool avec_image = tour & 1;
        auto a = avec_image ? mv : son_m, b = avec_image ? si : son_s;
        mdat = avec_image ? mdat_image : mdat_son;
        for (int i = hasard() % 4; i >= 0; --i) {
            a[hasard() % a.size()] = uint8_t(hasard());
            b[hasard() % b.size()] = hasard() % 3 ? uint8_t(hasard()) : 0xff;
        }
        if (hasard() % 4 == 0) {
            a.resize(hasard() % a.size());
            b.resize(hasard() % b.size());
        }
        // Copies ajustees : ASan voit le premier octet de trop.
        a.shrink_to_fit();
        b.shrink_to_fit();
        auto p = lit_moov(a.data(), a.size());
        auto t = lit_segment(p.has_value() ? *p : *film, b.data(), b.size(), mdat);
        if (t.has_value())
            for (auto const& x : *t)
                EXIGE(x.debut >= mdat && x.debut + x.taille <= b.size());
    }
    std::puts("mp4 fragmente : OK");
}
