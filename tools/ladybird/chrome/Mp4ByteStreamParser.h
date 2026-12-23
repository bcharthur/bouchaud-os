/*
 * Bouchaud OS -- `ByteStreamParser` de Ladybird pour le MP4 fragmente.
 * BOUCHAUD_MSE_MP4_V1 : la lecture des boites est dans `Mp4Fragment.h`.
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#pragma once

#include <AK/ByteBuffer.h>
#include <LibMedia/Audio/SampleSpecification.h>
#include <LibMedia/CodedVideoFrameData.h>
#include <LibMedia/MediaStream.h>
#include <LibMedia/Track.h>
#include <LibWeb/MediaSourceExtensions/ByteStreamParser.h>
#include <LibWeb/MediaSourceExtensions/Mp4Fragment.h>

namespace Web::MediaSourceExtensions {

class Mp4ByteStreamParser final : public ByteStreamParser {
public:
    // Tout ce qui n'est ni une initialisation ni un `moof` s'ignore : `styp`, `sidx`, `emsg`...
    virtual Media::DecoderErrorOr<void> skip_ignored_bytes(Media::MediaStreamCursor& cursor) override
    {
        while (true) {
            auto entete = TRY(lis_entete(cursor, cursor.position()));
            if (first_is_one_of(entete.type, FTYP, MOOV, MOOF))
                return {};
            TRY(exige_complete(cursor, cursor.position(), entete));
            TRY(cursor.seek_to_position(cursor.position() + entete.taille));
        }
    }

    virtual Media::DecoderErrorOr<SegmentType> sniff_segment_type(Media::MediaStreamCursor& cursor) override
    {
        auto entete = lis_entete(cursor, cursor.position());
        if (entete.is_error()) {
            if (entete.error().category() == Media::DecoderErrorCategory::EndOfStream)
                return SegmentType::Incomplete;
            return entete.release_error();
        }
        return entete.value().type == MOOF ? SegmentType::MediaSegment : SegmentType::InitializationSegment;
    }

    virtual Media::DecoderErrorOr<void> parse_initialization_segment(Media::MediaStreamCursor& cursor) override
    {
        auto place = cursor.position();
        while (true) {
            auto entete = TRY(lis_entete(cursor, place));
            if (entete.type == MOOF)
                return Media::DecoderError::corrupted("MP4 : segment avant la boite moov"sv);
            TRY(exige_complete(cursor, place, entete));
            if (entete.type != MOOV) {
                place += entete.taille;
                continue;
            }
            auto octets = TRY(lis(cursor, place + entete.entete, entete.taille - entete.entete));
            auto film = bouchaud::mp4::lit_moov(octets.data(), octets.size());
            if (!film.has_value())
                return Media::DecoderError::corrupted("MP4 : piste absente, chiffree ou ni H.264 ni AAC"sv);
            m_film = move(*film);
            m_pistes_son.clear();
            m_pistes_image.clear();
            for (auto const& piste : m_film->pistes) {
                if (piste.genre == bouchaud::mp4::Genre::Image) {
                    Media::Track track { Media::TrackType::Video, piste.numero, Media::Track::Kind::Main, {}, {} };
                    track.set_video_data({ .pixel_width = piste.largeur, .pixel_height = piste.hauteur, .cicp = {} });
                    m_pistes_image.append(move(track));
                } else {
                    Media::Track track { Media::TrackType::Audio, piste.numero, Media::Track::Kind::Main, {}, {} };
                    track.set_audio_data({ Audio::SampleSpecification { piste.frequence, piste.canaux == 1 ? Audio::ChannelMap::mono() : Audio::ChannelMap::stereo() } });
                    m_pistes_son.append(move(track));
                }
            }
            return cursor.seek_to_position(place + entete.taille);
        }
    }

    // Un segment se lit d'un bloc, quand son `mdat` est arrive en entier.
    virtual Media::DecoderErrorOr<ParseMediaSegmentResult> parse_media_segment(Media::MediaStreamCursor& cursor) override
    {
        auto resultat = lis_segment(cursor);
        if (resultat.is_error() && resultat.error().category() == Media::DecoderErrorCategory::EndOfStream)
            return ParseMediaSegmentResult {};
        return resultat;
    }

    virtual Optional<AK::Duration> duration() const override
    {
        if (!m_film.has_value() || !m_film->duree_ns.has_value())
            return {};
        return AK::Duration::from_nanoseconds(*m_film->duree_ns);
    }
    virtual Media::CodecID codec_id_for_track(u64 numero) const override
    {
        auto const* piste = trouve(numero);
        if (!piste)
            return Media::CodecID::Unknown;
        return piste->genre == bouchaud::mp4::Genre::Image ? Media::CodecID::H264 : Media::CodecID::AAC;
    }
    virtual ReadonlyBytes codec_initialization_data_for_track(u64 numero) const override
    {
        auto const* piste = trouve(numero);
        if (!piste)
            return {};
        return { piste->configuration.data(), piste->configuration.size() };
    }

    virtual Vector<Media::Track> const& video_tracks() const override { return m_pistes_image; }
    virtual Vector<Media::Track> const& audio_tracks() const override { return m_pistes_son; }
    virtual Vector<Media::Track> const& text_tracks() const override { return m_aucune; }

private:
    // Les noms que `DECODER_TRY_ALLOC` attend.
    using DecoderError = Media::DecoderError;
    using DecoderErrorCategory = Media::DecoderErrorCategory;

    static constexpr u32 FTYP = bouchaud::mp4::type("ftyp");
    static constexpr u32 MOOV = bouchaud::mp4::type("moov");
    static constexpr u32 MOOF = bouchaud::mp4::type("moof");
    static constexpr u32 MDAT = bouchaud::mp4::type("mdat");

    bouchaud::mp4::Piste const* trouve(u64 numero) const
    {
        if (m_film.has_value())
            for (auto const& piste : m_film->pistes)
                if (piste.numero == numero)
                    return &piste;
        return nullptr;
    }

    static Media::DecoderError incomplet()
    {
        return Media::DecoderError::with_description(Media::DecoderErrorCategory::EndOfStream, "MP4 : boite incomplete"sv);
    }

    // Lit sans deplacer le curseur.
    static Media::DecoderErrorOr<ByteBuffer> lis(Media::MediaStreamCursor& cursor, size_t place, size_t taille)
    {
        auto retour = cursor.position();
        auto octets = DECODER_TRY_ALLOC(ByteBuffer::create_uninitialized(taille));
        TRY(cursor.seek_to_position(place));
        auto lu = cursor.read_until_filled(octets);
        TRY(cursor.seek_to_position(retour));
        TRY(move(lu));
        return octets;
    }

    static Media::DecoderErrorOr<bouchaud::mp4::Entete> lis_entete(Media::MediaStreamCursor& cursor, size_t place)
    {
        if (place >= cursor.size())
            return incomplet();
        auto octets = TRY(lis(cursor, place, min(cursor.size() - place, static_cast<size_t>(16))));
        bouchaud::mp4::Entete entete;
        switch (bouchaud::mp4::lit_entete(octets.data(), octets.size(), entete)) {
        case bouchaud::mp4::Lu::Oui:
            return entete;
        case bouchaud::mp4::Lu::Incomplet:
            return incomplet();
        case bouchaud::mp4::Lu::Invalide:
            break;
        }
        return Media::DecoderError::corrupted("MP4 : taille de boite invalide"sv);
    }

    static Media::DecoderErrorOr<void> exige_complete(Media::MediaStreamCursor& cursor, size_t place, bouchaud::mp4::Entete const& entete)
    {
        if (entete.taille > cursor.size() - place)
            return incomplet();
        return {};
    }

    Media::DecoderErrorOr<ParseMediaSegmentResult> lis_segment(Media::MediaStreamCursor& cursor)
    {
        auto debut = cursor.position();
        auto moof = TRY(lis_entete(cursor, debut));
        TRY(exige_complete(cursor, debut, moof));
        auto mdat = TRY(lis_entete(cursor, debut + moof.taille));
        if (moof.type != MOOF || mdat.type != MDAT || !m_film.has_value())
            return Media::DecoderError::corrupted("MP4 : un moof doit etre suivi de son mdat"sv);
        TRY(exige_complete(cursor, debut + moof.taille, mdat));

        auto octets = TRY(lis(cursor, debut, moof.taille + mdat.taille));
        auto trames = bouchaud::mp4::lit_segment(*m_film, octets.data(), octets.size(), moof.taille + mdat.entete);
        if (!trames.has_value())
            return Media::DecoderError::corrupted("MP4 : segment mal forme"sv);

        ParseMediaSegmentResult resultat;
        for (auto const& trame : *trames) {
            auto const& piste = m_film->pistes[trame.piste];
            auto image = piste.genre == bouchaud::mp4::Genre::Image;
            auto jeux = image && trame.cle ? ReadonlyBytes { piste.jeux.data(), piste.jeux.size() } : ReadonlyBytes {};
            auto donnees = DECODER_TRY_ALLOC(ByteBuffer::create_uninitialized(jeux.size() + trame.taille));
            jeux.copy_to(donnees);
            octets.bytes().slice(trame.debut, trame.taille).copy_to(donnees.bytes().slice(jeux.size()));
            using Annexe = Media::CodedFrame::AuxiliaryData;
            resultat.coded_frames.append({
                .track_number = piste.numero,
                .coded_frame = Media::CodedFrame(
                    AK::Duration::from_nanoseconds(trame.instant_ns),
                    AK::Duration::from_nanoseconds(trame.duree_ns),
                    trame.cle ? Media::FrameFlags::Keyframe : Media::FrameFlags::None,
                    move(donnees),
                    image ? Annexe { Media::CodedVideoFrameData { AK::Duration::from_nanoseconds(trame.decodage_ns) } } : Annexe { Media::CodedAudioFrameData {} }),
            });
        }
        resultat.completed_segment = true;
        TRY(cursor.seek_to_position(debut + octets.size()));
        return resultat;
    }

    Optional<bouchaud::mp4::Film> m_film;
    Vector<Media::Track> m_pistes_image;
    Vector<Media::Track> m_pistes_son;
    Vector<Media::Track> m_aucune;
};

}
