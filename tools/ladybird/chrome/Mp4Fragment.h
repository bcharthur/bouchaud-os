/*
 * Bouchaud OS -- l'image H.264 et le son AAC d'un flux MP4 fragmente (Media
 * Source Extensions).
 * BOUCHAUD_MSE_MP4_V1
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#pragma once

// Ladybird n'accepte que WebM dans `MediaSource`. YouTube ne propose le son de
// certaines videos qu'en MP4/AAC, et presque tous les autres sites (lecteurs HLS et
// DASH) n'envoient que du H.264 et de l'AAC. Les decodeurs sont deja la. Ici,
// seulement la lecture des boites.
//
// Donnees du reseau : chaque lecture est bornee. Sans dependance, pour etre
// exerce sur l'hote par `test_mp4_fragment.cpp`.
// https://w3c.github.io/mse-byte-stream-format-isobmff/

#include <cstddef>
#include <cstdint>
#include <optional>
#include <utility>
#include <vector>

namespace bouchaud::mp4 {

constexpr uint32_t type(char const (&t)[5])
{
    return uint32_t(uint8_t(t[0])) << 24 | uint32_t(uint8_t(t[1])) << 16 | uint32_t(uint8_t(t[2])) << 8 | uint8_t(t[3]);
}

/// Lecture bornee, gros-boutiste. Une lecture hors bornes rend zero et marque `casse`.
class Lecteur {
public:
    Lecteur(uint8_t const* donnees, size_t taille)
        : m_donnees(donnees)
        , m_taille(taille)
    {
    }

    bool casse() const { return m_casse; }
    size_t reste() const { return m_taille - m_place; }
    size_t place() const { return m_place; }
    uint8_t const* ici() const { return m_donnees + m_place; }

    uint64_t lit(size_t octets)
    {
        if (octets > reste()) {
            m_casse = true;
            m_place = m_taille;
            return 0;
        }
        uint64_t valeur = 0;
        for (size_t i = 0; i < octets; ++i)
            valeur = valeur << 8 | m_donnees[m_place++];
        return valeur;
    }
    uint8_t u8() { return static_cast<uint8_t>(lit(1)); }
    uint16_t u16() { return static_cast<uint16_t>(lit(2)); }
    uint32_t u32() { return static_cast<uint32_t>(lit(4)); }
    uint64_t u64() { return lit(8); }
    void saute(size_t octets)
    {
        if (octets > reste()) {
            m_casse = true;
            octets = reste();
        }
        m_place += octets;
    }
    Lecteur sous(size_t octets)
    {
        if (octets > reste()) {
            m_casse = true;
            octets = reste();
        }
        Lecteur partie { ici(), octets };
        m_place += octets;
        return partie;
    }

private:
    uint8_t const* m_donnees;
    size_t m_taille;
    size_t m_place { 0 };
    bool m_casse { false };
};

struct Entete {
    uint32_t type { 0 };
    uint64_t taille { 0 }; // en-tete compris
    size_t entete { 0 };
};

enum class Lu {
    Oui,
    Incomplet,
    Invalide,
};

/// Une boite du flux ne depasse jamais cette taille : au-dela, ce n'en est pas une.
constexpr uint64_t BOITE_MAX = 64 << 20;

/// L'en-tete d'une boite du flux ; seize octets suffisent toujours.
inline Lu lit_entete(uint8_t const* donnees, size_t taille, Entete& sortie)
{
    if (taille < 8)
        return Lu::Incomplet;
    Lecteur l { donnees, taille };
    sortie.taille = l.u32();
    sortie.type = l.u32();
    sortie.entete = 8;
    if (sortie.taille == 1) {
        if (taille < 16)
            return Lu::Incomplet;
        sortie.taille = l.u64();
        sortie.entete = 16;
    }
    // Taille nulle (« jusqu'a la fin du fichier ») : interdite dans un flux.
    if (sortie.taille < sortie.entete || sortie.taille > BOITE_MAX)
        return Lu::Invalide;
    return Lu::Oui;
}

/// Appelle `f(type, contenu)` pour chaque boite fille. Faux si l'une est mal formee
/// ou si `f` refuse.
template<typename F>
bool parcourt(Lecteur contenu, F f)
{
    while (contenu.reste() > 0) {
        Entete e;
        if (lit_entete(contenu.ici(), contenu.reste(), e) != Lu::Oui || e.taille > contenu.reste())
            return false;
        contenu.saute(e.entete);
        if (!f(e.type, contenu.sous(static_cast<size_t>(e.taille) - e.entete)))
            return false;
    }
    return true;
}

enum class Genre : uint8_t {
    Autre, // sous-titres, metadonnees : ignores
    Image,
    Son,
};

struct Piste {
    Genre genre { Genre::Autre };
    uint32_t numero { 0 };
    uint32_t echelle { 0 };
    uint32_t frequence { 0 };
    uint16_t canaux { 0 };
    int64_t decalage { 0 };             // debut de la presentation, unites de la piste
    uint16_t largeur { 0 };
    uint16_t hauteur { 0 };
    std::vector<uint8_t> configuration; // AudioSpecificConfig, ou contenu de `avcC`
    // SPS et PPS, chacun precede de sa longueur sur quatre octets. Places devant
    // chaque image cle, ils font suivre au decodeur un changement de qualite.
    std::vector<uint8_t> jeux;
    // `trex` : valeurs par defaut des echantillons.
    uint32_t duree { 0 };
    uint32_t taille { 0 };
    uint32_t drapeaux { 0 };
};

struct Film {
    std::vector<Piste> pistes; // image et son seulement
    std::optional<int64_t> duree_ns;
};

struct Trame {
    size_t debut { 0 }; // depuis le debut du `moof`
    size_t taille { 0 };
    int64_t instant_ns { 0 }; // presentation
    int64_t duree_ns { 0 };
    int64_t decodage_ns { 0 };
    size_t piste { 0 }; // rang dans `Film::pistes`
    bool cle { true };
};

namespace detail {

// Longueur d'un descripteur MPEG-4 : sept bits par octet, quatre octets au plus.
inline size_t longueur_descripteur(Lecteur& l)
{
    size_t longueur = 0;
    for (int i = 0; i < 4; ++i) {
        auto octet = l.u8();
        longueur = longueur << 7 | (octet & 0x7f);
        if (!(octet & 0x80))
            break;
    }
    return longueur;
}

inline bool lit_esds(Lecteur l, Piste& piste)
{
    l.saute(4);
    if (l.u8() != 0x03)
        return false;
    auto es = l.sous(longueur_descripteur(l));
    es.saute(2);
    auto drapeaux = es.u8();
    if (drapeaux & 0x80)
        es.saute(2);
    if (drapeaux & 0x40)
        es.saute(es.u8());
    if (drapeaux & 0x20)
        es.saute(2);
    if (es.u8() != 0x04)
        return false;
    auto decodeur = es.sous(longueur_descripteur(es));
    if (decodeur.u8() != 0x40) // AAC
        return false;
    decodeur.saute(12);
    if (decodeur.u8() != 0x05)
        return false;
    auto configuration = decodeur.sous(longueur_descripteur(decodeur));
    if (l.casse() || es.casse() || decodeur.casse() || configuration.reste() < 2 || configuration.reste() > 64)
        return false;
    piste.configuration.assign(configuration.ici(), configuration.ici() + configuration.reste());
    return true;
}

inline bool lit_avcc(Lecteur l, Piste& piste)
{
    if (l.reste() < 7 || l.reste() > 4096)
        return false;
    piste.configuration.assign(l.ici(), l.ici() + l.reste());
    if (l.u8() != 1)
        return false;
    auto profil = l.u8();
    l.saute(2);
    // Longueurs sur quatre octets : la seule forme en usage, et celle de `jeux`.
    if ((l.u8() & 3) != 3)
        return false;
    piste.jeux.clear();
    auto ajoute = [&](int nombre) {
        for (int i = 0; i < nombre; ++i) {
            auto taille = l.u16();
            auto jeu = l.sous(taille);
            if (l.casse() || taille == 0)
                return false;
            piste.jeux.insert(piste.jeux.end(), { 0, 0, uint8_t(taille >> 8), uint8_t(taille) });
            piste.jeux.insert(piste.jeux.end(), jeu.ici(), jeu.ici() + taille);
        }
        return true;
    };
    if (!ajoute(l.u8() & 31) || !ajoute(l.u8()) || l.casse())
        return false;
    // Profils hauts : la suite, facultative, dit la couleur. Noir et blanc refuse, le
    // decodeur ne sait pas le rendre.
    if ((profil == 100 || profil == 110 || profil == 122 || profil == 244) && l.reste() > 0 && (l.u8() & 3) == 0)
        return false;
    return true;
}

inline bool lit_stsd_image(Lecteur l, Piste& piste)
{
    l.saute(4);
    if (l.u32() != 1)
        return false;
    return parcourt(l, [&](uint32_t t, Lecteur b) {
        if (t != type("avc1") && t != type("avc3")) // `encv` : chiffre, refuse
            return false;
        b.saute(24);
        piste.largeur = b.u16();
        piste.hauteur = b.u16();
        b.saute(50);
        if (b.casse())
            return false;
        // Certains encodeurs finissent par quelques octets nuls.
        while (b.reste() >= 8) {
            Entete e;
            if (lit_entete(b.ici(), b.reste(), e) != Lu::Oui || e.taille > b.reste())
                return false;
            b.saute(e.entete);
            auto contenu = b.sous(static_cast<size_t>(e.taille) - e.entete);
            if (e.type == type("avcC") && !lit_avcc(contenu, piste))
                return false;
        }
        return true;
    });
}

inline bool lit_stsd(Lecteur l, Piste& piste)
{
    if (piste.genre == Genre::Autre)
        return true;
    if (piste.genre == Genre::Image)
        return lit_stsd_image(l, piste);
    l.saute(4);
    if (l.u32() != 1) // une seule description : `sample_description_index` vaut 1
        return false;
    return parcourt(l, [&](uint32_t t, Lecteur b) {
        if (t != type("mp4a")) // `enca` : chiffre, refuse
            return false;
        b.saute(8);
        if (b.u16() != 0) // version QuickTime
            return false;
        b.saute(6);
        piste.canaux = b.u16();
        b.saute(6);
        piste.frequence = b.u32() >> 16;
        if (b.casse())
            return false;
        return parcourt(b, [&](uint32_t t, Lecteur b) {
            return t != type("esds") || lit_esds(b, piste);
        });
    });
}

inline bool lit_mdia(Lecteur l, Piste& piste)
{
    return parcourt(l, [&](uint32_t t, Lecteur b) {
        if (t == type("mdhd")) {
            auto version = b.u8();
            b.saute(version == 1 ? 3 + 16 : 3 + 8);
            piste.echelle = b.u32();
            return !b.casse();
        }
        if (t == type("hdlr")) {
            b.saute(8);
            auto genre = b.u32();
            piste.genre = genre == type("soun") ? Genre::Son : genre == type("vide") ? Genre::Image : Genre::Autre;
            return !b.casse();
        }
        if (t == type("minf") || t == type("stbl")) {
            return parcourt(b, [&](uint32_t t, Lecteur b) {
                if (t == type("stbl"))
                    return parcourt(b, [&](uint32_t t, Lecteur b) { return t != type("stsd") || lit_stsd(b, piste); });
                return true;
            });
        }
        return true;
    });
}

inline bool lit_elst(Lecteur l, Piste& piste)
{
    auto version = l.u8();
    l.saute(3);
    auto entrees = l.u32();
    // La derniere entree positive porte le debut du son (amorcage de l'encodeur).
    for (uint32_t i = 0; i < entrees && !l.casse(); ++i) {
        l.saute(version == 1 ? 8 : 4);
        int64_t debut = version == 1 ? static_cast<int64_t>(l.u64()) : static_cast<int32_t>(l.u32());
        l.saute(4);
        if (debut > 0)
            piste.decalage = debut;
    }
    return !l.casse() && piste.decalage < (int64_t(1) << 48);
}

// a * 10^9 / echelle, sans debordement ; rien si le resultat ne tient pas.
inline std::optional<int64_t> en_ns(int64_t valeur, uint32_t echelle)
{
    auto ns = static_cast<__int128>(valeur) * 1'000'000'000 / echelle;
    if (ns > INT64_MAX / 2 || ns < INT64_MIN / 2)
        return {};
    return static_cast<int64_t>(ns);
}

}

/// Le contenu d'un `moov` fragmente : ses pistes H.264 et AAC, en clair. Rien si
/// l'une est chiffree ou d'un autre codage.
inline std::optional<Film> lit_moov(uint8_t const* donnees, size_t taille)
{
    using namespace detail;
    constexpr size_t PISTES_MAX = 16;
    struct Defaut {
        uint32_t piste, duree, taille, drapeaux;
    };
    std::vector<Piste> pistes;
    std::vector<Defaut> defauts;
    uint32_t echelle_film = 0;
    uint64_t duree_film = 0;
    bool fragmente = false;
    auto bon = parcourt({ donnees, taille }, [&](uint32_t t, Lecteur b) {
        if (t == type("mvhd")) {
            auto version = b.u8();
            b.saute(version == 1 ? 3 + 16 : 3 + 8);
            echelle_film = b.u32();
            auto duree = version == 1 ? b.u64() : b.u32();
            // Tous les bits a un : duree inconnue.
            if (duree != (version == 1 ? UINT64_MAX : UINT32_MAX))
                duree_film = duree;
            return !b.casse();
        }
        if (t == type("trak")) {
            if (pistes.size() >= PISTES_MAX)
                return false;
            auto& piste = pistes.emplace_back();
            return parcourt(b, [&](uint32_t t, Lecteur b) {
                if (t == type("tkhd")) {
                    auto version = b.u8();
                    b.saute(version == 1 ? 3 + 16 : 3 + 8);
                    piste.numero = b.u32();
                    return !b.casse();
                }
                if (t == type("edts"))
                    return parcourt(b, [&](uint32_t t, Lecteur b) { return t != type("elst") || lit_elst(b, piste); });
                return t != type("mdia") || lit_mdia(b, piste);
            });
        }
        if (t == type("mvex")) {
            fragmente = true;
            return parcourt(b, [&](uint32_t t, Lecteur b) {
                if (t == type("mehd")) {
                    auto version = b.u8();
                    b.saute(3);
                    duree_film = version == 1 ? b.u64() : b.u32();
                    return !b.casse();
                }
                if (t != type("trex"))
                    return true;
                if (defauts.size() >= PISTES_MAX)
                    return false;
                Defaut d {};
                b.saute(4);
                d.piste = b.u32();
                b.saute(4);
                d.duree = b.u32();
                d.taille = b.u32();
                d.drapeaux = b.u32();
                defauts.push_back(d);
                return !b.casse();
            });
        }
        return true;
    });
    if (!bon || !fragmente)
        return {};

    Film film;
    for (auto& piste : pistes) {
        if (piste.genre == Genre::Autre)
            continue;
        if (piste.numero == 0 || piste.echelle == 0 || piste.configuration.empty())
            return {};
        for (auto const& autre : film.pistes)
            if (autre.numero == piste.numero)
                return {};
        for (auto const& d : defauts) {
            if (d.piste != piste.numero)
                continue;
            piste.duree = d.duree;
            piste.taille = d.taille;
            piste.drapeaux = d.drapeaux;
        }
        film.pistes.push_back(std::move(piste));
    }
    if (film.pistes.empty())
        return {};
    if (echelle_film != 0 && duree_film != 0 && duree_film < (uint64_t(1) << 62))
        film.duree_ns = en_ns(static_cast<int64_t>(duree_film), echelle_film);
    return film;
}

/// Les trames d'un segment : `segment` va du `moof` a la fin du `mdat` qui le suit,
/// dont les octets utiles commencent a `mdat`. Rien si une trame en sort.
inline std::optional<std::vector<Trame>> lit_segment(Film const& film, uint8_t const* segment, size_t taille, size_t mdat)
{
    using namespace detail;
    constexpr uint32_t PAS_CLE = 0x10000; // `sample_is_non_sync_sample`
    Entete moof;
    if (lit_entete(segment, taille, moof) != Lu::Oui || moof.type != type("moof") || moof.taille > mdat || mdat > taille)
        return {};
    std::vector<Trame> trames;
    size_t trafs = 0;
    auto bon = parcourt({ segment + moof.entete, static_cast<size_t>(moof.taille) - moof.entete }, [&](uint32_t t, Lecteur b) {
        if (t != type("traf"))
            return true;
        ++trafs;
        Piste const* piste = nullptr;
        bool ignoree = false;
        uint32_t duree_defaut = 0, taille_defaut = 0, drapeaux_defaut = 0;
        std::optional<uint64_t> instant;
        uint64_t suite = 0; // fin de la suite precedente
        return parcourt(b, [&](uint32_t t, Lecteur b) {
            if (ignoree)
                return true;
            if (t == type("tfhd")) {
                auto drapeaux = b.u32() & 0xffffff;
                auto numero = b.u32();
                for (auto const& p : film.pistes)
                    if (p.numero == numero)
                        piste = &p;
                if (!piste) {
                    ignoree = true;
                    return true;
                }
                // Adresses depuis le debut du fichier : interdites dans un flux. Sans
                // `default-base-is-moof`, la premiere piste part quand meme du `moof`
                // (hls.js ecrit ainsi) ; les suivantes, non.
                if ((drapeaux & 0x1) || (!(drapeaux & 0x020000) && trafs > 1))
                    return false;
                duree_defaut = piste->duree;
                taille_defaut = piste->taille;
                drapeaux_defaut = piste->drapeaux;
                if (drapeaux & 0x2)
                    b.saute(4);
                if (drapeaux & 0x8)
                    duree_defaut = b.u32();
                if (drapeaux & 0x10)
                    taille_defaut = b.u32();
                if (drapeaux & 0x20)
                    drapeaux_defaut = b.u32();
                return !b.casse();
            }
            if (t == type("tfdt")) {
                auto version = b.u8();
                b.saute(3);
                instant = version == 1 ? b.u64() : b.u32();
                return !b.casse() && *instant < (uint64_t(1) << 61);
            }
            if (t != type("trun"))
                return true;
            // La norme impose `tfhd`, puis `tfdt`, avant toute suite.
            if (!piste || !instant.has_value())
                return false;
            auto version = b.u8();
            auto drapeaux = static_cast<uint32_t>(b.lit(3));
            auto nombre = b.u32();
            uint64_t place = suite;
            if (drapeaux & 0x1) {
                auto decalage = static_cast<int32_t>(b.u32());
                if (decalage < 0)
                    return false;
                place = static_cast<uint64_t>(decalage);
            } else if (suite == 0) {
                return false;
            }
            auto premiers = drapeaux & 0x4 ? b.u32() : drapeaux_defaut;
            for (uint32_t i = 0; i < nombre; ++i) {
                uint32_t duree = drapeaux & 0x100 ? b.u32() : duree_defaut;
                uint32_t octets = drapeaux & 0x200 ? b.u32() : taille_defaut;
                uint32_t etat = drapeaux & 0x400 ? b.u32() : i == 0 ? premiers : drapeaux_defaut;
                // De la date de decodage a celle de presentation.
                int64_t ecart = 0;
                if (drapeaux & 0x800) {
                    auto brut = b.u32();
                    ecart = version == 0 ? int64_t(brut) : int64_t(static_cast<int32_t>(brut));
                }
                // Une trame vide laisserait `nombre` seul maitre de la boucle.
                if (b.casse() || octets == 0 || place < mdat || place > taille || octets > taille - place)
                    return false;
                bool image = piste->genre == Genre::Image;
                auto decodage = static_cast<int64_t>(*instant) - piste->decalage;
                auto debut_ns = en_ns(decodage + (image ? ecart : 0), piste->echelle);
                auto decodage_ns = en_ns(decodage, piste->echelle);
                auto duree_ns = en_ns(duree, piste->echelle);
                if (!debut_ns.has_value() || !decodage_ns.has_value() || !duree_ns.has_value())
                    return false;
                trames.push_back({ static_cast<size_t>(place), octets, *debut_ns, *duree_ns, *decodage_ns,
                    static_cast<size_t>(piste - film.pistes.data()), !image || !(etat & PAS_CLE) });
                place += octets;
                *instant += duree;
            }
            suite = place;
            return true;
        });
    });
    if (!bon)
        return {};
    return trames;
}

}
