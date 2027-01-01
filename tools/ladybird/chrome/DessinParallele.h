/*
 * Bouchaud OS -- une image de page dessinee par bandes, sur plusieurs coeurs.
 * BOUCHAUD_FLUIDITE_V1
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#pragma once

// La page est enregistree UNE fois dans un `SkPicture` (immuable), par le fil du
// Compositor ; chaque bande horizontale le rejoue ensuite sur la meme memoire,
// a travers son propre `SkCanvas` et sa propre decoupe. Deux bandes n'ecrivent
// jamais le meme pixel, et aucune ne lit ceux d'une autre : une commande qui
// lit l'ecran (flou d'arriere-plan) interdit ce chemin, a la charge de
// l'appelant. `test_dessin_parallele.cpp` compare au dessin d'un seul fil.

#include <algorithm>
#include <atomic>
#include <core/SkCanvas.h>
#include <core/SkPicture.h>
#include <core/SkSurface.h>
#include <core/SkSurfaceProps.h>
#include <linux/futex.h>
#include <optional>
#include <pthread.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <vector>

class DessinParallele {
public:
    // En dessous, reveiller des fils coute plus que dessiner.
    static constexpr int PIXELS_MIN = 96 * 1024;
    static constexpr int FILS_MAX = 7;
    static constexpr int MARGE = 12;

    /// Dessine `zone` de `cible`. Faux : la surface n'a pas de pixels
    /// accessibles, ou aucun fil n'existe ; rien n'a ete dessine. Sans `fond`, la page
    /// couvre elle-meme toute la zone.
    bool dessine(SkSurface& cible, SkPicture const& page, SkIRect zone, std::optional<SkColor> fond)
    {
        // Skia arrondit certains contours differemment des l'enregistrement.
        // Refuser avant toute ecriture pour que le Compositor redessine la
        // liste originale, sans meme rejouer la SkPicture sur un seul fil.
        if (exige_dessin_direct(page, cible.width(), cible.height()))
            return false;
        return bandes(cible, page, zone, fond);
    }

private:
    static bool exige_dessin_direct(SkPicture const&, int largeur, int hauteur);
    friend struct OracleBandes;
    bool bandes(SkSurface& cible, SkPicture const& page, SkIRect zone, std::optional<SkColor> fond)
    {
        SkPixmap pixels;
        if (!cible.peekPixels(&pixels) || pixels.info().bytesPerPixel() != 4 || !demarre())
            return false;
        // Une copie de la surface encore detenue ailleurs garde son contenu.
        cible.notifyContentWillChange(SkSurface::kRetain_ContentChangeMode);
        if (!cible.peekPixels(&pixels) || !zone.intersect(pixels.bounds()))
            return false;
        auto const props = cible.props();
        m_pixels = &pixels;
        m_props = &props;
        m_page = &page;
        m_zone = zone;
        m_fond = fond;
        // Une bande par fil : chaque jointure coute deux marges.
        m_bandes = std::min(zone.height(), m_fils + 1);
        m_suivante.store(0, std::memory_order_relaxed);
        m_restants.store(m_fils, std::memory_order_relaxed);
        // La publication de la generation rend visible tout ce qui precede.
        m_generation.fetch_add(1, std::memory_order_release);
        futex(m_generation, FUTEX_WAKE_PRIVATE, m_fils);
        travaille();
        for (int r; (r = m_restants.load(std::memory_order_acquire)) != 0;)
            futex(m_restants, FUTEX_WAIT_PRIVATE, r);
        return true;
    }

private:
    bool demarre()
    {
        if (m_essaye)
            return m_fils > 0;
        m_essaye = true;
        // Un coeur sur deux au plus : la page, la video et le bureau en ont besoin.
        auto const voulus = std::clamp(static_cast<int>(sysconf(_SC_NPROCESSORS_ONLN)) / 2 - 1, 0, FILS_MAX);
        for (int i = 0; i < voulus; ++i) {
            pthread_t fil;
            if (pthread_create(&fil, nullptr, [](void* moi) -> void* { static_cast<DessinParallele*>(moi)->boucle(); return nullptr; }, this) != 0)
                break;
            pthread_detach(fil);
            ++m_fils;
        }
        return m_fils > 0;
    }

    // Le futex directement : la variable de condition de la glibc 2.39 peut
    // perdre un reveil (sourceware 25847), et le banc de l'hote s'y est bloque.
    static void futex(std::atomic<int>& mot, int action, int valeur)
    {
        syscall(SYS_futex, &mot, action, valeur, nullptr, nullptr, 0);
    }

    void boucle()
    {
        for (int vue = 0;; ++vue) {
            while (m_generation.load(std::memory_order_acquire) == vue)
                futex(m_generation, FUTEX_WAIT_PRIVATE, vue);
            travaille();
            if (m_restants.fetch_sub(1, std::memory_order_acq_rel) == 1)
                futex(m_restants, FUTEX_WAKE_PRIVATE, 1);
        }
    }

    void travaille()
    {
        // Le lissage des bords depend, dans Skia, du haut de la decoupe : a la
        // jointure de deux bandes, un arrondi se verrait. Chaque bande deborde
        // donc dans un tampon prive, dont seul le centre est garde.
        static thread_local std::vector<uint32_t> tampon;
        auto const pas = m_pixels->rowBytes() / 4;
        for (int i; (i = m_suivante.fetch_add(1, std::memory_order_relaxed)) < m_bandes;) {
            auto const haut = m_zone.top() + static_cast<int>(static_cast<long>(m_zone.height()) * i / m_bandes);
            auto const bas = m_zone.top() + static_cast<int>(static_cast<long>(m_zone.height()) * (i + 1) / m_bandes);
            auto const debut = std::max(m_zone.top(), haut - MARGE), fin = std::min(m_zone.bottom(), bas + MARGE);
            if (tampon.size() < pas * (fin - debut))
                tampon.resize(pas * (fin - debut));
            // Memes coordonnees que l'ecran, sinon l'echantillonnage des images
            // s'arrondit autrement : la ligne `debut` tombe au debut du tampon, et
            // la decoupe interdit toutes les lignes qui n'y sont pas.
            auto const origine = reinterpret_cast<uintptr_t>(tampon.data()) - pas * 4 * debut;
            auto toile = SkCanvas::MakeRasterDirect(m_pixels->info(), reinterpret_cast<void*>(origine), pas * 4, m_props);
            toile->clipIRect(SkIRect::MakeLTRB(m_zone.left(), debut, m_zone.right(), fin));
            if (m_fond)
                toile->clear(*m_fond);
            m_page->playback(toile.get());
            for (int y = haut; y < bas; ++y)
                std::copy_n(&tampon[pas * (y - debut) + m_zone.left()], m_zone.width(), m_pixels->writable_addr32(m_zone.left(), y));
        }
    }

    static_assert(sizeof(std::atomic<int>) == sizeof(int));
    std::atomic<int> m_generation { 0 };
    std::atomic<int> m_restants { 0 };
    int m_fils { 0 };
    bool m_essaye { false };

    SkPixmap const* m_pixels { nullptr };
    SkSurfaceProps const* m_props { nullptr };
    SkPicture const* m_page { nullptr };
    SkIRect m_zone {};
    std::optional<SkColor> m_fond;
    int m_bandes { 0 };
    std::atomic<int> m_suivante { 0 };
};
