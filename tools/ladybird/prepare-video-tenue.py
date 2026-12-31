#!/usr/bin/env python3
"""BOUCHAUD_VIDEO_TENUE_V1 -- une video ne prend plus la machine a la page.

Releve sur le Trigkey (YouTube, 1080p60 en accelere, 2026-12-31) : Compositor
a deux coeurs, fil de la page occupe a 85 %, son en avance sur l'image au
depart, clics en attente. Dix causes, dix corrections :

1. Plus d'images que l'oeil n'en suit (110 par seconde) etaient toutes peintes.
   Au-dela de 77 par seconde sur un ecran rapide, une image sur deux battements.
   Une video a 60 images par seconde n'est pas touchee.
2. Chaque image convertie allouait et effacait 8 Mio. Le tampon ressert.
3. IntersectionObserver recalculait tout a chaque rendu : 52 % du fil de la
   page. La mesure se limite a un dixieme du temps, au pire dix fois par
   seconde ; une page legere garde sa mesure a chaque rendu. Une mesure remise
   a plus tard est toujours faite, meme si la page ne bouge plus.
4. MediaSource relisait toutes les trames du tampon a chaque trame ajoutee,
   verrou tenu, ce qui retenait aussi le decodeur.
5. La lecture repartait des la premiere image. Elle attend une seconde de
   donnees et 150 ms de decodage d'avance, deux secondes au plus.
6. Decodeur en retard : le son continuait seul. Au-dela de 300 ms, l'horloge
   attend l'image. Le seuil double a chaque recidive, jusqu'a deux secondes.
7. YouTube envoyait de la 4K pour un lecteur de 731 points : rien ne lui disait
   ce que l'ecran montre. Un format plus grand que l'ecran n'est pas annonce, et
   MediaCapabilities dit fluide ce qui l'est.
8. Une image plus de deux fois trop grande est reduite avant d'etre convertie :
   un octet et demi par point au lieu de quatre.
9. Un film dont la premiere image est a 33 ms (H.264 a images B) restait noir ou
   ne partait pas, selon un arrondi. Au debut, une seconde d'ecart est admise,
   comme dans Chrome.
10. `getVideoPlaybackQuality()` manquait : un site ne pouvait pas savoir que des
   images se perdent, ni baisser la qualite de lui-meme.

S'applique apres prepare-fluidite.py, prepare-mse-retrait.py et
prepare-video-rapide.py.

    prepare-video-tenue.py <ladybird-worktree>
"""
from pathlib import Path
import sys

MARQUE = "BOUCHAUD_VIDEO_TENUE_V1"

EDITIONS: dict[str, list[tuple[str, str]]] = {
    # 1. Cadence de la video.
    "Services/Compositor/ContextState.h": [(
        "    Molette prend_molette() { return exchange(m_molette, {}); }\n",
        """    Molette prend_molette() { return exchange(m_molette, {}); }
    // BOUCHAUD_VIDEO_TENUE_V1 : une video plus rapide que l'oeil.
    struct VideoRapide {
        Optional<MonotonicTime> demande;
        Optional<MonotonicTime> peinte;
        i64 ecart_moyen_us { 0 };
        Optional<Media::VideoSinkHandle> differee;
    };
    VideoRapide& video_rapide() { return m_video_rapide; }
"""), (
        "    double m_display_refresh_rate { 60.0 };\n",
        "    double m_display_refresh_rate { 60.0 };\n    VideoRapide m_video_rapide; // BOUCHAUD_VIDEO_TENUE_V1\n")],
    "Services/Compositor/CompositorState.h": [(
        "    void present_contexts_drawing_video_sink(CompositorStateWebContentClient&, Media::VideoSinkHandle);\n",
        """    void present_contexts_drawing_video_sink(CompositorStateWebContentClient&, Media::VideoSinkHandle);
    // BOUCHAUD_VIDEO_TENUE_V1
    bool differe_video(ContextState&, Media::VideoSinkHandle);
    void peint_videos_differees(Optional<u64> display_id);
""")],
    "Services/Compositor/CompositorState.cpp": [(
        "void CompositorState::present_contexts_drawing_video_sink(CompositorStateWebContentClient& client, Media::VideoSinkHandle handle)\n{\n",
        """// BOUCHAUD_VIDEO_TENUE_V1 : au-dela de 77 images par seconde, un battement sur
// deux. La derniere image demandee est toujours peinte : si la video s'arrete,
// `peint_videos_differees` la rend au battement suivant.
static constexpr i64 VIDEO_RAPIDE_US = 13'000;

static bool battement_trop_tot(ContextState const& context, MonotonicTime peinte, MonotonicTime maintenant)
{
    return static_cast<double>((maintenant - peinte).to_microseconds()) < 1'500'000.0 / context.display_refresh_rate();
}

bool CompositorState::differe_video(ContextState& context, Media::VideoSinkHandle handle)
{
    auto& video = context.video_rapide();
    auto const maintenant = MonotonicTime::now();
    if (video.demande.has_value()) {
        auto const ecart = min<i64>((maintenant - *video.demande).to_microseconds(), 100'000);
        video.ecart_moyen_us = video.ecart_moyen_us == 0 ? ecart : (video.ecart_moyen_us * 15 + ecart) / 16;
    }
    video.demande = maintenant;
    auto const rapide = context.display_refresh_rate() >= 75.0 && video.ecart_moyen_us != 0 && video.ecart_moyen_us < VIDEO_RAPIDE_US;
    if (rapide && video.peinte.has_value() && battement_trop_tot(context, *video.peinte, maintenant)) {
        video.differee = handle;
        vsync_scheduler_for_display(display_id_for_context(context)).schedule(display_refresh_rate_for_context(context));
        return true;
    }
    video.peinte = maintenant;
    video.differee = {};
    return false;
}

void CompositorState::peint_videos_differees(Optional<u64> display_id)
{
    auto const maintenant = MonotonicTime::now();
    for (auto& context_entry : m_contexts) {
        auto& context = *context_entry.value;
        auto& video = context.video_rapide();
        if (!video.differee.has_value() || display_id_for_context(context) != display_id)
            continue;
        if (video.peinte.has_value() && battement_trop_tot(context, *video.peinte, maintenant)) {
            vsync_scheduler_for_display(display_id).schedule(display_refresh_rate_for_context(context));
            continue;
        }
        auto const handle = video.differee.release_value();
        video.peinte = maintenant;
        if (auto rect = context.video_present_rect(); rect.has_value()) {
            if (auto degat = context.video_damage_rect(handle, *rect); !degat.is_empty())
                schedule_present_frame(context_entry.key, context, ContextState::PendingFrame { *rect, degat });
        }
    }
}

void CompositorState::present_contexts_drawing_video_sink(CompositorStateWebContentClient& client, Media::VideoSinkHandle handle)
{
"""), (
        "                    if (auto degat = context.video_damage_rect(handle, *rect); !degat.is_empty())\n"
        "                        schedule_present_frame(context_entry.key, context, ContextState::PendingFrame { *rect, degat });\n",
        "                    if (auto degat = context.video_damage_rect(handle, *rect); !degat.is_empty() && !differe_video(context, handle))\n"
        "                        schedule_present_frame(context_entry.key, context, ContextState::PendingFrame { *rect, degat });\n"), (
        "    update_video_sinks_for_display(display_id);\n    ++m_cadence.battements; // BOUCHAUD_FLUIDITE_V1\n",
        "    update_video_sinks_for_display(display_id);\n    peint_videos_differees(display_id); // BOUCHAUD_VIDEO_TENUE_V1\n    ++m_cadence.battements; // BOUCHAUD_FLUIDITE_V1\n")],

    # 2. Le tampon de conversion ressert.
    "Libraries/LibGfx/YUVData.h": [(
        "#include <AK/NonnullRefPtr.h>\n",
        "#include <AK/NonnullRefPtr.h>\n#include <AK/RefPtr.h>\n"), (
        "    ErrorOr<NonnullRefPtr<Bitmap>> to_bitmap() const;\n",
        "    // BOUCHAUD_VIDEO_TENUE_V1 : `reutilise` est ecrase s'il a la bonne taille.\n"
        "    ErrorOr<NonnullRefPtr<Bitmap>> to_bitmap(RefPtr<Bitmap> reutilise = nullptr) const;\n")],
    "Libraries/LibGfx/YUVData.cpp": [(
        "ErrorOr<NonnullRefPtr<Bitmap>> YUVData::to_bitmap() const\n",
        "ErrorOr<NonnullRefPtr<Bitmap>> YUVData::to_bitmap(RefPtr<Bitmap> reutilise) const\n"), (
        "    auto bitmap = TRY(Bitmap::create(BitmapFormat::RGBA8888, AlphaType::Premultiplied, m_size));\n",
        "    // BOUCHAUD_VIDEO_TENUE_V1\n"
        "    auto const convient = reutilise && reutilise->size() == m_size && reutilise->format() == BitmapFormat::RGBA8888;\n"
        "    auto bitmap = convient ? reutilise.release_nonnull() : TRY(Bitmap::create(BitmapFormat::RGBA8888, AlphaType::Premultiplied, m_size));\n")],
    "Libraries/LibWeb/Painting/DisplayListResourceStorage.cpp": [(
        "    RefPtr<Media::VideoSink> sink;\n    mutable DisplayListCachedVideoSinkImageResource cached_image;\n",
        "    RefPtr<Media::VideoSink> sink;\n    mutable DisplayListCachedVideoSinkImageResource cached_image;\n"
        "    mutable Vector<NonnullRefPtr<Gfx::Bitmap>, 3> tampons; // BOUCHAUD_VIDEO_TENUE_V1\n"
        "    mutable Vector<u8> plans; // la derniere image, reduite\n"), (
        "    RefPtr<Gfx::SkiaBackendContext> skia_backend_context;\n    sk_sp<SkImage> image;\n};\n\nstruct DisplayListStoredVideoSinkResource {\n",
        "    RefPtr<Gfx::SkiaBackendContext> skia_backend_context;\n    sk_sp<SkImage> image;\n    int moities { 0 }; // BOUCHAUD_VIDEO_TENUE_V1\n};\n\nstruct DisplayListStoredVideoSinkResource {\n"), (
        "static sk_sp<SkImage> create_skia_image(Gfx::DecodedImageFrame const& frame,",
        """// BOUCHAUD_VIDEO_TENUE_V1 : combien de fois l'image se divise par deux sans devenir plus
// petite que ce que l'ecran en montre. Tous les plans restent pairs.
static int moities_possibles(Gfx::YUVData const& yuv, Gfx::IntSize montree)
{
    if (montree.is_empty() || yuv.bit_depth() != 8 || !yuv.subsampling().x() || !yuv.subsampling().y()
        || yuv.cicp().matrix_coefficients() == Media::MatrixCoefficients::Identity)
        return 0;
    int moities = 0;
    auto taille = yuv.size();
    while (taille.width() % 4 == 0 && taille.height() % 4 == 0 && taille.width() >= 2 * montree.width() && taille.height() >= 2 * montree.height()) {
        taille = { taille.width() / 2, taille.height() / 2 };
        ++moities;
    }
    return moities;
}

// Reduire les plans avant de convertir. Chaque passe ecrit avant ce qui lui reste a lire.
static ErrorOr<Gfx::YUVData> reduit(Gfx::YUVData const& yuv, int moities, Vector<u8>& plans)
{
    auto l = static_cast<size_t>(yuv.size().width());
    auto h = static_cast<size_t>(yuv.size().height());
    TRY(plans.try_resize(l * h / 4 * 3 / 2));
    u8 const* source[3] { yuv.y_data().data(), yuv.u_data().data(), yuv.v_data().data() };
    for (int i = 0; i < moities; ++i) {
        l /= 2;
        h /= 2;
        u8* sortie[3] { plans.data(), plans.data() + l * h, plans.data() + l * h / 4 * 5 };
        for (int plan = 0; plan < 3; ++plan) {
            EchelleVideo::moitie_plan(source[plan], static_cast<int>(plan ? l / 2 : l), static_cast<int>(plan ? h / 2 : h), sortie[plan]);
            source[plan] = sortie[plan];
        }
    }
    auto octets = plans.span();
    return Gfx::YUVData::create({ static_cast<int>(l), static_cast<int>(h) }, 8, yuv.subsampling(), yuv.cicp(),
        octets.slice(0, l * h), octets.slice(l * h, l * h / 4), octets.slice(l * h / 4 * 5, l * h / 4));
}

static sk_sp<SkImage> create_skia_image(Gfx::DecodedImageFrame const& frame,"""), (
        "skia_image_for_video_sink(VideoSinkResourceId id, RefPtr<Gfx::SkiaBackendContext> const& skia_backend_context) const\n",
        "skia_image_for_video_sink(VideoSinkResourceId id, RefPtr<Gfx::SkiaBackendContext> const& skia_backend_context, Gfx::IntSize montree) const\n"), (
        "    auto cached_image_matches = [&] {\n        if (!cached_image_storage.image)\n            return false;\n        if (cached_image_storage.pool_id",
        "    auto const moities = moities_possibles(frame->yuv_data(), montree);\n    auto cached_image_matches = [&] {\n        if (!cached_image_storage.image)\n            return false;\n"
        "        if (cached_image_storage.moities > moities)\n            return false;\n        if (cached_image_storage.pool_id"), (
        "    cached_image_storage.skia_backend_context = skia_backend_context;\n    cached_image_storage.image = image;\n",
        "    cached_image_storage.skia_backend_context = skia_backend_context;\n    cached_image_storage.image = image;\n    cached_image_storage.moities = moities;\n"), (
        "#include <LibWeb/Painting/DisplayListResourceStorage.h>\n",
        "#include <LibWeb/Painting/DisplayListResourceStorage.h>\n#include <LibWeb/Painting/EchelleVideo.h>\n"), (
        "        auto bitmap_or_error = frame->yuv_data().to_bitmap();\n",
        """        // BOUCHAUD_VIDEO_TENUE_V1 : un tampon que plus aucune image ne lit ressert.
        cached_image_storage.image = nullptr;
        RefPtr<Gfx::Bitmap> libre;
        for (auto const& tampon : resolved.tampons) {
            if (tampon->ref_count() == 1) {
                atomic_thread_fence(AK::MemoryOrder::memory_order_acquire);
                libre = tampon;
                break;
            }
        }
        auto yuv = frame->yuv_data();
        if (moities > 0) {
            if (auto reduite = reduit(yuv, moities, resolved.plans); !reduite.is_error())
                yuv = reduite.release_value();
        }
        auto bitmap_or_error = yuv.to_bitmap(libre);
        if (!bitmap_or_error.is_error() && bitmap_or_error.value() != libre) {
            resolved.tampons.remove_all_matching([](auto const& tampon) { return tampon->ref_count() == 1; });
            if (resolved.tampons.size() < 3)
                resolved.tampons.append(bitmap_or_error.value());
        }
        libre = nullptr;
""")],

    "Libraries/LibWeb/Painting/DisplayListResourceStorage.h": [(
        "skia_image_for_video_sink(VideoSinkResourceId, RefPtr<Gfx::SkiaBackendContext> const&) const;",
        "skia_image_for_video_sink(VideoSinkResourceId, RefPtr<Gfx::SkiaBackendContext> const&, Gfx::IntSize montree = {}) const; // BOUCHAUD_VIDEO_TENUE_V1")],
    "Libraries/LibWeb/Painting/DisplayListPlayerSkia.cpp": [(
        "    auto image = resource_storage().skia_image_for_video_sink(command.video_sink_id, m_skia_backend_context);\n",
        """    auto image = image_de_la_video(resource_storage(), m_skia_backend_context, command, surface().canvas().getTotalMatrix()); // BOUCHAUD_VIDEO_TENUE_V1
"""), (
        "void DisplayListPlayerSkia::play_command(DrawVideoFrame const& command)\n{\n",
        """// BOUCHAUD_VIDEO_TENUE_V1 : l'image courante, a la taille ou l'ecran la montre
// (inconnue si elle est tournee).
static sk_sp<SkImage> image_de_la_video(DisplayListResourceStorage const& ressources, RefPtr<Gfx::SkiaBackendContext> const& contexte, DrawVideoFrame const& command, SkMatrix const& matrice)
{
    Gfx::IntSize montree;
    if (matrice.isScaleTranslate()) {
        auto const ecran = matrice.mapRect(to_skia_rect(command.dst_rect));
        if (ecran.isFinite() && ecran.width() < 16384 && ecran.height() < 16384)
            montree = { static_cast<int>(ceilf(ecran.width())), static_cast<int>(ceilf(ecran.height())) };
    }
    return ressources.skia_image_for_video_sink(command.video_sink_id, contexte, montree);
}

void DisplayListPlayerSkia::play_command(DrawVideoFrame const& command)
{
""")],

    # 7. Ce que l'ecran peut montrer.
    "Libraries/LibWeb/MediaSourceExtensions/MediaSource.h": [(
        "    static bool is_type_supported(Utf16View);\n",
        "    static bool is_type_supported(Utf16View);\n    static bool depasse_l_ecran(double largeur, double hauteur); // BOUCHAUD_VIDEO_TENUE_V1\n")],
    "Libraries/LibWeb/MediaSourceExtensions/MediaSource.cpp": [(
        "#include <LibWeb/HTML/VideoTrackList.h>\n",
        "#include <LibWeb/HTML/VideoTrackList.h>\n#include <LibWeb/HTML/Window.h>\n"), (
        "#include <LibWeb/MimeSniff/MimeType.h>\n",
        "#include <LibWeb/MimeSniff/MimeType.h>\n#include <LibWeb/Page/Page.h>\n"), (
        "    auto codecs_iter = mime_type->parameters().find(\"codecs\"sv);\n",
        """    // BOUCHAUD_VIDEO_TENUE_V1 : un site qui precise la taille demande si elle sert.
    auto const nombre = [&](StringView nom) -> double {
        auto trouve = mime_type->parameters().find(nom);
        return trouve == mime_type->parameters().end() ? 0.0 : trouve->value.bytes_as_string_view().to_number<double>().value_or(0.0);
    };
    if (MediaSource::depasse_l_ecran(nombre("width"sv), nombre("height"sv)))
        return false;

    auto codecs_iter = mime_type->parameters().find("codecs"sv);
"""), (
        "                && nom.substring_view(5, 2).to_ascii_lowercase_string().is_one_of(\"42\"sv, \"4d\"sv, \"64\"sv))\n",
        "                && nom.substring_view(5, 2).to_ascii_lowercase_string().is_one_of(\"42\"sv, \"4d\"sv, \"64\"sv)\n"
        "                && !niveau_depasse_l_ecran(AK::parse_hexadecimal_number<u32>(nom.substring_view(9, 2)).value_or(0), 42))\n"), (
        "        if (!codec.starts_with(\"vp9\"sv) && !codec.starts_with(\"vp09\"sv) && !codec.starts_with(\"opus\"sv)) {\n",
        """        // vp09.<profil>.<niveau>.<bits>
        if (auto const nom = codec.trim_whitespace(); nom.starts_with("vp09."sv) && nom.length() >= 10
            && niveau_depasse_l_ecran(nom.substring_view(8, 2).template to_number<u32>().value_or(0), 41)) {
            had_unsupported_codec = true;
            return IterationDecision::Break;
        }
        if (!codec.starts_with("vp9"sv) && !codec.starts_with("vp09"sv) && !codec.starts_with("opus"sv)) {
"""), (
        "static bool is_type_supported(Utf16View type)\n{\n",
        """// BOUCHAUD_VIDEO_TENUE_V1 : les niveaux au-dela de `limite` (1080p60) ne servent qu'aux
// images plus grandes que 1920 sur 1080.
static bool niveau_depasse_l_ecran(u32 niveau, u32 limite)
{
    return niveau > limite && MediaSource::depasse_l_ecran(2560, 1440);
}

static bool is_type_supported(Utf16View type)
{
"""), (
        "bool MediaSource::is_type_supported(Utf16View type)\n{\n",
        """// BOUCHAUD_VIDEO_TENUE_V1 : en points de l'ecran, dans un sens ou dans l'autre, et jamais
// moins de 1080p. Un lecteur ne montre pas plus.
bool MediaSource::depasse_l_ecran(double largeur, double hauteur)
{
    double grand = 1920;
    double petit = 1088;
    if (auto* window = as_if<HTML::Window>(HTML::current_global_object())) {
        auto const ecran = window->page().client().screen_rect();
        double const l = ecran.width().value();
        double const h = ecran.height().value();
        grand = max(grand, max(l, h));
        petit = max(petit, min(l, h));
    }
    return max(largeur, hauteur) > grand || min(largeur, hauteur) > petit;
}

bool MediaSource::is_type_supported(Utf16View type)
{
""")],
    "Libraries/LibWeb/MediaCapabilitiesAPI/MediaCapabilities.cpp": [(
        "#include <LibWeb/MediaCapabilitiesAPI/MediaCapabilities.h>\n",
        "#include <LibWeb/MediaCapabilitiesAPI/MediaCapabilities.h>\n#include <LibWeb/MediaSourceExtensions/MediaSource.h>\n"), (
        "    // FIXME: Actually check this.\n    info.smooth = false;\n",
        """    // BOUCHAUD_VIDEO_TENUE_V1 : le decodeur logiciel tient 1080p a 60 images par seconde.
    info.smooth = info.supported;
    if (configuration.video.has_value()) {
        auto const& video = configuration.video.value();
        auto const largeur = static_cast<double>(video.width);
        auto const hauteur = static_cast<double>(video.height);
        if (MediaSourceExtensions::MediaSource::depasse_l_ecran(largeur, hauteur) || largeur * hauteur * video.framerate > 1920.0 * 1088 * 61)
            info.smooth = false;
    }
""")],

    # 10. Les images montrees et perdues, par la page partagee avec le Compositor.
    "Libraries/LibMedia/VideoPresentation/PresentedFramePage.h": [(
        "#include <AK/Error.h>\n", "#include <AK/Atomic.h>\n#include <AK/Error.h>\n"), (
        "class PresentedFramePage {\npublic:\n",
        """// BOUCHAUD_VIDEO_TENUE_V1 : l'image montree, et le compte de celles d'avant.
struct PresentedFrameContents {
    SeqLock<VideoFrameHandle> handle;
    Atomic<u32> presented { 0 };
    Atomic<u32> dropped { 0 };
};

class PresentedFramePage {
public:
"""), (
        "create_with_size(sizeof(SeqLock<VideoFrameHandle>)));\n        auto* seqlock = new (buffer.data<void>()) SeqLock<VideoFrameHandle>;\n        return PresentedFramePage { move(buffer), seqlock };",
        "create_with_size(sizeof(PresentedFrameContents)));\n        auto* contents = new (buffer.data<void>()) PresentedFrameContents;\n        return PresentedFramePage { move(buffer), contents };"), (
        "buffer.size() < sizeof(SeqLock<VideoFrameHandle>))", "buffer.size() < sizeof(PresentedFrameContents))"), (
        "        auto* seqlock = reinterpret_cast<SeqLock<VideoFrameHandle>*>(buffer.data<void>());\n        return PresentedFramePage { move(buffer), seqlock };",
        "        auto* contents = reinterpret_cast<PresentedFrameContents*>(buffer.data<void>());\n        return PresentedFramePage { move(buffer), contents };"), (
        "    void store(VideoFrameHandle handle) { m_seqlock->store(handle); }\n",
        "    void store(VideoFrameHandle handle) { m_contents->handle.store(handle); }\n"
        "    void count_presented() { m_contents->presented.fetch_add(1, AK::MemoryOrder::memory_order_relaxed); }\n"
        "    void count_dropped() { m_contents->dropped.fetch_add(1, AK::MemoryOrder::memory_order_relaxed); }\n"), (
        "    Optional<VideoFrameHandle> read() const { return m_seqlock->read(); }\n",
        "    Optional<VideoFrameHandle> read() const { return m_contents->handle.read(); }\n"
        "    u32 presented() const { return m_contents->presented.load(AK::MemoryOrder::memory_order_relaxed); }\n"
        "    u32 dropped() const { return m_contents->dropped.load(AK::MemoryOrder::memory_order_relaxed); }\n"), (
        "    PresentedFramePage(Core::AnonymousBuffer buffer, SeqLock<VideoFrameHandle>* seqlock)\n        : m_buffer(move(buffer))\n        , m_seqlock(seqlock)\n",
        "    PresentedFramePage(Core::AnonymousBuffer buffer, PresentedFrameContents* contents)\n        : m_buffer(move(buffer))\n        , m_contents(contents)\n"), (
        "    SeqLock<VideoFrameHandle>* m_seqlock { nullptr };\n", "    PresentedFrameContents* m_contents { nullptr };\n")],
    "Libraries/LibMedia/Sinks/VideoSink.h": [(
        "    virtual RefPtr<VideoFrame> current_frame() const = 0;\n",
        """    virtual RefPtr<VideoFrame> current_frame() const = 0;
    // BOUCHAUD_VIDEO_TENUE_V1 : images montrees, images arrivees trop tard.
    struct FrameCounts {
        u32 presented { 0 };
        u32 dropped { 0 };
    };
    virtual FrameCounts frame_counts() const { return {}; }
""")],
    "Libraries/LibMedia/Sinks/RemoteVideoSink.h": [(
        "    virtual RefPtr<VideoFrame> current_frame() const override;\n",
        "    virtual RefPtr<VideoFrame> current_frame() const override;\n    virtual FrameCounts frame_counts() const override; // BOUCHAUD_VIDEO_TENUE_V1\n")],
    "Libraries/LibMedia/Sinks/RemoteVideoSink.cpp": [(
        "RefPtr<VideoFrame> RemoteVideoSink::current_frame() const { return m_thread_data->current_frame(); }\n",
        "RefPtr<VideoFrame> RemoteVideoSink::current_frame() const { return m_thread_data->current_frame(); }\n"
        "// BOUCHAUD_VIDEO_TENUE_V1\n"
        "VideoSink::FrameCounts RemoteVideoSink::frame_counts() const { return { presented_frame_page().presented(), presented_frame_page().dropped() }; }\n")],
    "Libraries/LibWeb/HTML/HTMLMediaElement.h": [(
        "    RefPtr<Media::VideoFrame> current_presented_frame() const;\n",
        "    RefPtr<Media::VideoFrame> current_presented_frame() const;\n    Media::VideoSink::FrameCounts video_frame_counts() const; // BOUCHAUD_VIDEO_TENUE_V1\n"), (
        "#include <LibMedia/Forward.h>\n", "#include <LibMedia/Forward.h>\n#include <LibMedia/Sinks/VideoSink.h>\n")],
    "Libraries/LibWeb/HTML/HTMLMediaElement.cpp": [(
        "RefPtr<Media::VideoFrame> HTMLMediaElement::current_presented_frame() const\n{\n",
        """// BOUCHAUD_VIDEO_TENUE_V1
Media::VideoSink::FrameCounts HTMLMediaElement::video_frame_counts() const
{
    auto handle = video_sink_handle();
    if (!m_playback_manager || !handle.has_value())
        return {};
    return Media::PlaybackManager::frame_counts(*handle);
}

RefPtr<Media::VideoFrame> HTMLMediaElement::current_presented_frame() const
{
""")],
    "Libraries/LibWeb/HTML/HTMLVideoElement.idl": [(
        "    [CEReactions, Reflect=playsinline] attribute boolean playsInline;\n",
        """    [CEReactions, Reflect=playsinline] attribute boolean playsInline;

    // BOUCHAUD_VIDEO_TENUE_V1 : https://w3c.github.io/media-playback-quality/
    object getVideoPlaybackQuality();
""")],
    "Libraries/LibWeb/HTML/HTMLVideoElement.h": [(
        "    u32 video_height() const;\n",
        "    u32 video_height() const;\n    GC::Ref<JS::Object> get_video_playback_quality(JS::Object& global) const; // BOUCHAUD_VIDEO_TENUE_V1\n")],
    "Libraries/LibWeb/HTML/HTMLVideoElement.cpp": [(
        "HTMLVideoElement::~HTMLVideoElement() = default;\n",
        """HTMLVideoElement::~HTMLVideoElement() = default;

// BOUCHAUD_VIDEO_TENUE_V1 : https://w3c.github.io/media-playback-quality/#dom-htmlvideoelement-getvideoplaybackquality
GC::Ref<JS::Object> HTMLVideoElement::get_video_playback_quality(JS::Object& global) const
{
    auto& realm = global.shape().realm();
    auto const comptes = video_frame_counts();
    auto object = JS::Object::create(realm, realm.intrinsics().object_prototype());
    MUST(object->create_data_property("creationTime"_utf16_fly_string, JS::Value(HighResolutionTime::current_high_resolution_time(global))));
    MUST(object->create_data_property("totalVideoFrames"_utf16_fly_string, JS::Value(comptes.presented + comptes.dropped)));
    MUST(object->create_data_property("droppedVideoFrames"_utf16_fly_string, JS::Value(comptes.dropped)));
    MUST(object->create_data_property("corruptedVideoFrames"_utf16_fly_string, JS::Value(0)));
    return object;
}
""")],

    # 3. IntersectionObserver.
    "Libraries/LibWeb/DOM/Document.h": [(
        "    GC::WeakHashSet<IntersectionObserver::IntersectionObserver> m_intersection_observers;\n",
        "    GC::WeakHashSet<IntersectionObserver::IntersectionObserver> m_intersection_observers;\n"
        "    // BOUCHAUD_VIDEO_TENUE_V1\n"
        "    Optional<MonotonicTime> m_prochaine_observation;\n"
        "    RefPtr<Core::Timer> m_minuterie_observation;\n")],
    "Libraries/LibWeb/DOM/Document.cpp": [(
        "void Document::run_the_update_intersection_observations_steps(HighResolutionTime::DOMHighResTimeStamp time)\n{\n",
        """void Document::run_the_update_intersection_observations_steps(HighResolutionTime::DOMHighResTimeStamp time)
{
    // BOUCHAUD_VIDEO_TENUE_V1 : une mesure chere attend neuf fois sa duree, 100 ms
    // au plus. La minuterie redemande un rendu : aucune mesure n'est perdue.
    auto const debut_observation = MonotonicTime::now();
    if (m_prochaine_observation.has_value() && debut_observation < *m_prochaine_observation) {
        if (!m_minuterie_observation) {
            m_minuterie_observation = Core::Timer::create_single_shot(0, GC::weak_callback(*this, [](auto& self) {
                self.page().client().request_frame();
            }));
        }
        if (!m_minuterie_observation->is_active())
            m_minuterie_observation->restart(static_cast<int>((*m_prochaine_observation - debut_observation).to_milliseconds()) + 1);
        return;
    }
    ScopeGuard const fin_observation = [&] {
        auto const fin = MonotonicTime::now();
        auto const duree_us = (fin - debut_observation).to_microseconds();
        if (duree_us < 500)
            m_prochaine_observation = {};
        else
            m_prochaine_observation = fin + AK::Duration::from_microseconds(min<i64>(duree_us * 9, 100'000));
    };

""")],

    # 4. MediaSource.
    "Libraries/LibWeb/MediaSourceExtensions/TrackBufferDemuxer.h": [(
        "    Vector<Media::CodedFrame> m_coded_frames;\n",
        "    Vector<Media::CodedFrame> m_coded_frames;\n"
        "    // BOUCHAUD_VIDEO_TENUE_V1 : aucune trame n'est presentee apres cet instant.\n"
        "    AK::Duration m_derniere_presentation { AK::Duration::min() };\n")],
    "Libraries/LibWeb/MediaSourceExtensions/TrackBufferDemuxer.cpp": [(
        "    m_total_bytes += frame.data().size();\n    m_coded_frames.insert(insert_index, move(frame));\n",
        "    m_total_bytes += frame.data().size();\n"
        "    m_derniere_presentation = max(m_derniere_presentation, frame.timestamp()); // BOUCHAUD_VIDEO_TENUE_V1\n"
        "    m_coded_frames.insert(insert_index, move(frame));\n"), (
        "    // Find the first frame at or after the start of the range.\n    size_t remove_start = 0;\n",
        "    // BOUCHAUD_VIDEO_TENUE_V1 : ajout en fin de tampon, le cas courant.\n"
        "    if (start > m_derniere_presentation)\n        return;\n\n"
        "    // Find the first frame at or after the start of the range.\n    size_t remove_start = 0;\n"), (
        "        auto max_gap = maximum_time_range_gap();\n        // Dans l'ordre de decodage",
        "        auto max_gap = maximum_time_range_gap();\n"
        "        // BOUCHAUD_VIDEO_TENUE_V1 : une seconde admise devant la toute premiere image.\n"
        "        auto const debut = AK::Duration::from_milliseconds(1000);\n"
        "        auto const premiere_proche = !m_coded_frames.is_empty() && m_coded_frames[0].decode_timestamp() <= debut;\n"
        "        // Dans l'ordre de decodage"), (
        "frame.is_keyframe() && frame.decode_timestamp() - timestamp <= max_gap) {",
        "frame.is_keyframe() && frame.decode_timestamp() - timestamp <= (i == 0 && premiere_proche ? max(max_gap, debut) : max_gap)) {"), (
        "future_frame.is_keyframe() && future_frame.timestamp() - timestamp <= max_gap) {",
        "future_frame.is_keyframe() && future_frame.timestamp() - timestamp <= (best_position == 0 && premiere_proche ? max(max_gap, debut) : max_gap)) {"), (
        # La date demandee, retenue comme derniere lue, faisait prendre l'ecart jusqu'a
        # la premiere image pour un trou : lecture bloquee, son seul, image noire.
        "                best_timestamp = timestamp;\n                break;\n",
        "                best_timestamp = future_frame.decode_timestamp();\n                break;\n")],

    # 5. De l'avance avant de (re)partir.
    "Libraries/LibMedia/PlaybackManager.h": [(
        "    PipelineStatus combined_pipeline_status() const;\n",
        "    PipelineStatus combined_pipeline_status() const;\n"
        "    bool a_de_l_avance() const; // BOUCHAUD_VIDEO_TENUE_V1\n"), (
        "    static RefPtr<VideoFrame> current_presented_frame(VideoSinkHandle);\n",
        "    static RefPtr<VideoFrame> current_presented_frame(VideoSinkHandle);\n    static VideoSink::FrameCounts frame_counts(VideoSinkHandle);\n")],
    "Libraries/LibMedia/PlaybackManager.cpp": [(
        "void PlaybackManager::release_video_edge(VideoSinkHandle handle)\n",
        """VideoSink::FrameCounts PlaybackManager::frame_counts(VideoSinkHandle handle)
{
    auto* manager = video_sink_registrations().get(handle).value_or(nullptr);
    if (!manager)
        return {};
    auto& track_data = manager->get_video_data_for_handle(handle);
    return track_data.video_sink ? track_data.video_sink->frame_counts() : VideoSink::FrameCounts {};
}

void PlaybackManager::release_video_edge(VideoSinkHandle handle)
"""), (
        "TimeRanges PlaybackManager::buffered_time_ranges() const\n{\n",
        """// BOUCHAUD_VIDEO_TENUE_V1 : une seconde de donnees devant la lecture, ou la fin.
bool PlaybackManager::a_de_l_avance() const
{
    constexpr auto avance = AK::Duration::from_milliseconds(1000);
    auto const position = current_time();
    if (position + avance >= m_duration)
        return true;
    auto const plage = buffered_time_ranges().range_at_or_after(position);
    auto const ecart = AK::Duration::from_milliseconds(position < avance ? 1000 : 100);
    return plage.has_value() && plage->start <= position + ecart && plage->end >= position + avance;
}

TimeRanges PlaybackManager::buffered_time_ranges() const
{
""")],
    "Libraries/LibMedia/PlaybackStates/BufferingStateHandler.h": [(
        "    virtual ~BufferingStateHandler() override = default;\n",
        "    virtual ~BufferingStateHandler() override;\n\n"
        "    // BOUCHAUD_VIDEO_TENUE_V1\n"
        "    virtual void on_enter() override;\n"
        "    virtual void on_exit() override;\n"), (
        "    virtual void on_pipeline_status_changed(PipelineStatus) override;\n",
        "    virtual void on_pipeline_status_changed(PipelineStatus) override;\n\n"
        "private:\n"
        "    RefPtr<Core::Timer> m_minuterie;\n"
        "    Optional<MonotonicTime> m_pret_depuis;\n"), (
        "#include <LibMedia/PlaybackStates/Forward.h>\n",
        "#include <AK/Time.h>\n#include <LibCore/Timer.h>\n#include <LibMedia/PlaybackStates/Forward.h>\n")],
    "Libraries/LibMedia/PlaybackStates/BufferingStateHandler.cpp": [(
        "#include <LibMedia/PlaybackManager.h>\n",
        "#include <LibCore/EventLoop.h>\n#include <LibCore/Timer.h>\n#include <LibMedia/PlaybackManager.h>\n"), (
        "void BufferingStateHandler::on_pipeline_status_changed(PipelineStatus status)\n",
        """// BOUCHAUD_VIDEO_TENUE_V1 : repartir a la premiere image, c'est caler a la
// suivante, le son devant. Le changement d'etat detruit cet objet : la minuterie
// passe donc toujours par la boucle d'evenements.
BufferingStateHandler::~BufferingStateHandler() = default;

void BufferingStateHandler::on_enter()
{
    m_minuterie = Core::Timer::create_repeating(20, [lecteur = manager().weak()] {
        Core::deferred_invoke([lecteur] {
            if (lecteur)
                lecteur->update_pipeline_state();
        });
    });
    m_minuterie->start();
}

void BufferingStateHandler::on_exit()
{
    if (m_minuterie)
        m_minuterie->stop();
}

void BufferingStateHandler::on_pipeline_status_changed(PipelineStatus status)
"""), (
        "    if (status != PipelineStatus::Blocked)\n        resume();\n",
        """    if (status == PipelineStatus::Blocked) {
        m_pret_depuis = {};
        return;
    }
    auto const maintenant = MonotonicTime::now();
    if (!m_pret_depuis.has_value())
        m_pret_depuis = maintenant;
    auto const attente_ms = (maintenant - *m_pret_depuis).to_milliseconds();
    if (!is_playing() || attente_ms >= 2000 || (attente_ms >= 150 && manager().a_de_l_avance()))
        resume();
""")],
    "Libraries/LibMedia/PlaybackStates/PausedStateHandler.cpp": [(
        "#include <LibMedia/PlaybackStates/PlayingStateHandler.h>\n",
        "#include <LibMedia/PlaybackStates/BufferingStateHandler.h>\n#include <LibMedia/PlaybackStates/PlayingStateHandler.h>\n"), (
        "    manager().replace_state_handler<PlayingStateHandler>();\n",
        "    // BOUCHAUD_VIDEO_TENUE_V1\n"
        "    if (!manager().a_de_l_avance()) {\n"
        "        manager().replace_state_handler<BufferingStateHandler>(true);\n"
        "        return;\n"
        "    }\n"
        "    manager().replace_state_handler<PlayingStateHandler>();\n")],

    # 6. L'horloge attend l'image.
    "Libraries/LibMedia/Sinks/DisplayingVideoSink.h": [(
        "    Optional<PresentedFramePage> m_presented_frame_page;\n",
        """    Optional<PresentedFramePage> m_presented_frame_page;

    // BOUCHAUD_VIDEO_TENUE_V1
    static constexpr i64 RETARD_MS = 300;
    static constexpr i64 RETARD_MAX_MS = 2000;
    bool m_en_retard { false };
    i64 m_seuil_retard_ms { RETARD_MS };
    Optional<MonotonicTime> m_dernier_retard;
""")],
    "Libraries/LibMedia/Sinks/DisplayingVideoSink.cpp": [(
        "                    m_next_frame = move(next.frame);\n                    m_input->consume();\n",
        "                    m_next_frame = move(next.frame);\n                    m_input->consume();\n"
        "                    if (m_presented_frame_page.has_value())\n                        m_presented_frame_page->count_dropped();\n"), (
        "        m_current_frame = m_next_frame.release_nonnull();\n",
        "        m_current_frame = m_next_frame.release_nonnull();\n"
        "        if (m_presented_frame_page.has_value())\n            m_presented_frame_page->count_presented();\n"), (
        "    if (last_status == PipelineStatus::Suspended) {\n        m_next_frame = nullptr;\n        m_seek_status = SeekStatus::InProgress;\n",
        """    // BOUCHAUD_VIDEO_TENUE_V1 : le decodeur ne suit plus. Se declarer bloque arrete
    // l'horloge, donc le son, jusqu'a ce que l'image l'ait rattrape.
    auto const derniere_connue = m_next_frame ? m_next_frame : m_current_frame;
    if (last_status == PipelineStatus::Pending && m_seek_status == SeekStatus::None && derniere_connue && current_time > derniere_connue->conservative_end()) {
        if (!m_en_retard && (current_time - derniere_connue->conservative_end()).to_milliseconds() > m_seuil_retard_ms) {
            m_seuil_retard_ms = m_dernier_retard.has_value() && (now - *m_dernier_retard).to_milliseconds() < 10'000
                ? min(m_seuil_retard_ms * 2, RETARD_MAX_MS)
                : RETARD_MS;
            m_dernier_retard = now;
            m_en_retard = true;
        }
        if (m_en_retard)
            last_status = PipelineStatus::Blocked;
    } else {
        m_en_retard = false;
    }

    if (last_status == PipelineStatus::Suspended) {
        m_next_frame = nullptr;
        m_seek_status = SeekStatus::InProgress;
""")],
}

def main() -> int:
    if len(sys.argv) != 2:
        print("usage: prepare-video-tenue.py <ladybird-worktree>", file=sys.stderr)
        return 2
    racine = Path(sys.argv[1]).resolve()
    ecrits: dict[Path, str] = {}
    for nom, editions in EDITIONS.items():
        fichier = racine / nom
        texte = fichier.read_text(encoding="utf-8")
        if MARQUE in texte:
            continue
        for ancien, nouveau in editions:
            if texte.count(ancien) != 1:
                raise SystemExit(f"video tenue : ancre introuvable ou ambigue dans {nom} : {ancien.strip()[:90]!r}")
            texte = texte.replace(ancien, nouveau, 1)
        if MARQUE not in texte:
            raise SystemExit(f"video tenue : marque absente de {nom}")
        ecrits[fichier] = texte
    # Rien n'est ecrit tant qu'une seule ancre manque.
    for fichier, texte in ecrits.items():
        fichier.write_text(texte, encoding="utf-8")
    print(f"Video tenue : {len(ecrits)} fichiers")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
