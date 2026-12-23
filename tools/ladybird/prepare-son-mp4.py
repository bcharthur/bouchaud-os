#!/usr/bin/env python3
"""Le son MP4/AAC dans `MediaSource`. BOUCHAUD_MSE_MP4_AUDIO_V1

`MediaSource` n'acceptait que WebM. YouTube ne sert le son de certaines videos
qu'en MP4/AAC : « Impossible de lire cette video avec votre navigateur ». Seul
`audio/mp4` avec AAC (`mp4a.40.*`) est ajoute ; l'image reste en VP9.

Ancres strictes, fail-closed, idempotent.
"""
import sys
from pathlib import Path

MARQUEUR = "BOUCHAUD_MSE_MP4_AUDIO_V1"
DOSSIER = "Libraries/LibWeb/MediaSourceExtensions"
ENTETES = ("Mp4Audio.h", "Mp4AudioByteStreamParser.h")

CORRECTIFS = {
    "MediaSource.cpp": [
        ("""        if (mime_type->type() == "audio" && mime_type->subtype() == "webm")
            return true;
""", """        if (mime_type->type() == "audio" && mime_type->subtype() == "webm")
            return true;
        // """ + MARQUEUR + """ : voir tools/ladybird/prepare-son-mp4.py
        if (mime_type->type() == "audio" && mime_type->subtype() == "mp4")
            return true;
"""),
        ("""    codecs.for_each_split_view(',', SplitBehavior::Nothing, [&](auto const& codec) {
""", """    auto const est_mp4 = mime_type->subtype() == "mp4";
    codecs.for_each_split_view(',', SplitBehavior::Nothing, [&](auto const& codec) {
        if (est_mp4) {
            // AAC-LC, HE-AAC et HE-AAC v2.
            if (codec.trim_whitespace().is_one_of("mp4a.40.2"sv, "mp4a.40.5"sv, "mp4a.40.29"sv))
                return IterationDecision::Continue;
            had_unsupported_codec = true;
            return IterationDecision::Break;
        }
"""),
    ],
    # La norme tolere un trou de deux fois la duree MAXIMALE des trames recues. Avec
    # celle de la derniere, une fin de flux ecourtee (AAC : 7 ms au lieu de 23)
    # faisait passer chaque trame suivante pour un trou : lecture figee sans fin.
    "TrackBufferDemuxer.cpp": [
        ("""    m_last_frame_duration = frame.duration();
""", """    // """ + MARQUEUR + """ : la plus longue, pas la derniere.
    m_last_frame_duration = max(m_last_frame_duration, frame.duration());
"""),
    ],
    # Ladybird perdait la raison d'un refus : la page n'affiche qu'« impossible de
    # lire ». Une ligne par refus, jamais dans le chemin normal.
    "SourceBufferProcessor.cpp": [
        ("""                if (parse_result.is_error()) {
                    // AD-HOC: Handle bytes that violate the byte stream format specification as specified above.
""", """                if (parse_result.is_error()) {
                    warnln("[LB:MEDIA] segment refuse : {}", parse_result.error()); // """ + MARQUEUR + """
                    // AD-HOC: Handle bytes that violate the byte stream format specification as specified above.
"""),
        ("""                    goto need_more_data;

                // AD-HOC: Handle bytes that violate the byte stream format specification as specified above.
""", """                    goto need_more_data;

                warnln("[LB:MEDIA] initialisation refusee : {}", parse_result.error());
                // AD-HOC: Handle bytes that violate the byte stream format specification as specified above.
"""),
    ],
    "../HTML/HTMLMediaElement.cpp": [
        ("""    // -> If the media data is corrupted

    // Fatal errors in decoding the media data that occur after""", """    warnln("[LB:MEDIA] decodeur : {}", error_message); // """ + MARQUEUR + """

    // -> If the media data is corrupted

    // Fatal errors in decoding the media data that occur after"""),
    ],
    # Entre deux Clusters, seuls Cues et Chapters s'ignoraient : tout autre element
    # annexe (Tags, Void...) faisait refuser le segment. Releve sur une video YouTube
    # issue d'un direct : un segment d'image sur deux perdu. Un element coupe rend la
    # position, sinon ses premiers octets seraient jetes.
    "WebMByteStreamParser.cpp": [
        ("""            if (!first_is_one_of(element_id, CUES_ID, CHAPTERS_ELEMENT_ID)) {
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                break;
            }

            TRY(streamer.read_unknown_element());
""", """            // """ + MARQUEUR + """ : SeekHead, Tags, Attachments, Void et CRC-32 aussi.
            if (!first_is_one_of(element_id, CUES_ID, CHAPTERS_ELEMENT_ID, 0x114D9B74u, 0x1254C367u, 0x1941A469u, 0xECu, 0xBFu)) {
                if (!first_is_one_of(element_id, EBML_MASTER_ELEMENT_ID, CLUSTER_ELEMENT_ID))
                    warnln("[LB:MEDIA] element WebM inattendu : {:#x}", element_id);
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                break;
            }

            auto saute = streamer.read_unknown_element();
            if (saute.is_error()) {
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                return saute.release_error();
            }
"""),
    ],
    "SourceBuffer.cpp": [
        ("""            return make<WebMByteStreamParser>();
""", """            return make<WebMByteStreamParser>();
        // """ + MARQUEUR + """
        if (mime_type->type() == "audio" && mime_type->subtype() == "mp4")
            return make<Mp4AudioByteStreamParser>();
"""),
        ("""#include <LibWeb/MediaSourceExtensions/WebMByteStreamParser.h>
""", """#include <LibWeb/MediaSourceExtensions/Mp4AudioByteStreamParser.h>
#include <LibWeb/MediaSourceExtensions/WebMByteStreamParser.h>
"""),
    ],
}


def ecrit(chemin: Path, texte: str) -> None:
    if not chemin.exists() or chemin.read_text(encoding="utf-8") != texte:
        chemin.write_text(texte, encoding="utf-8")


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: prepare-son-mp4.py <arbre-ladybird>", file=sys.stderr)
        return 2
    dossier = Path(sys.argv[1]) / DOSSIER
    prets = {}
    for nom, remplacements in CORRECTIFS.items():
        texte = (dossier / nom).read_text(encoding="utf-8")
        if MARQUEUR in texte:
            continue
        for ancien, nouveau in remplacements:
            if texte.count(ancien) != 1:
                print(f"prepare-son-mp4: ancre absente ou multiple dans {nom} : {ancien[:70]!r}", file=sys.stderr)
                return 1
            texte = texte.replace(ancien, nouveau)
        prets[nom] = texte
    for nom in ENTETES:
        ecrit(dossier / nom, (Path(__file__).parent / "chrome" / nom).read_text(encoding="utf-8"))
    for nom, texte in prets.items():
        ecrit(dossier / nom, texte)
    print(f"prepare-son-mp4: {MARQUEUR} en place")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
