#!/usr/bin/env python3
"""Retrait, decalage et fenetre d'ajout de `SourceBuffer`. BOUCHAUD_MSE_RETRAIT_V1

Ladybird n'avait ni `remove()`, ni `timestampOffset`, ni `appendWindowStart/End`.
Les lecteurs de presque tous les sites (YouTube, hls.js, dash.js, Shaka) s'en
servent : changer de qualite retire l'ancienne avant d'ajouter la nouvelle, et
les flux decoupes se recalent par un decalage. Sans eux, l'image s'arretait 15 a
25 s au passage en plein ecran pendant que le son continuait.

Le mode « sequence » suit aussi la norme, et la piste reprend toujours a une image
cle quand une qualite est ajoutee en arriere de la position de lecture.

Passe apres prepare-mse-mp4.py. Ancres strictes, fail-closed, idempotent.
"""
import sys
from pathlib import Path

MARQUEUR = "BOUCHAUD_MSE_RETRAIT_V1"
DOSSIER = "Libraries/LibWeb/MediaSourceExtensions"

CORRECTIFS = {
    "SourceBuffer.idl": [
        ("    [FIXME] attribute double timestampOffset;\n",
         "    // " + MARQUEUR + "\n    attribute double timestampOffset;\n"),
        ("    [FIXME] attribute double appendWindowStart;\n    [FIXME] attribute unrestricted double appendWindowEnd;\n",
         "    attribute double appendWindowStart;\n    attribute unrestricted double appendWindowEnd;\n"),
        ("    [FIXME] undefined remove(", "    undefined remove("),
    ],
    "SourceBuffer.h": [
        ("""    void set_reached_end_of_stream(Badge<MediaSource>);
""", """    // """ + MARQUEUR + """
    double timestamp_offset() const;
    WebIDL::ExceptionOr<void> set_timestamp_offset(double);
    double append_window_start() const;
    WebIDL::ExceptionOr<void> set_append_window_start(double);
    double append_window_end() const;
    WebIDL::ExceptionOr<void> set_append_window_end(double);
    WebIDL::ExceptionOr<void> remove(double start, double end);

    void set_reached_end_of_stream(Badge<MediaSource>);
"""),
        ("""    void run_append_error_algorithm();
""", """    void run_append_error_algorithm();
    WebIDL::ExceptionOr<void> check_attached_and_idle() const;
"""),
        ("""    u64 m_append_generation { 0 };
""", """    u64 m_append_generation { 0 };

    bool m_range_removal_running { false };
"""),
    ],
    "SourceBuffer.cpp": [
        ("""    // FIXME: 3. If the range removal algorithm is running, then throw an InvalidStateError exception and abort these steps.
""", """    // 3. If the range removal algorithm is running, then throw an InvalidStateError exception and abort these steps.
    if (m_range_removal_running)
        return WebIDL::InvalidStateError::create("A range removal is running"_utf16);
"""),
        ("""    // FIXME: 6. Set appendWindowStart to the presentation start time.
    //        7. Set appendWindowEnd to positive Infinity.
""", """    // 6. Set appendWindowStart to the presentation start time.
    // 7. Set appendWindowEnd to positive Infinity.
    m_processor->set_append_window(0, AK::Infinity<double>);
"""),
        ("""    // 2.1. Abort the buffer append algorithm if it is running.
    abort_buffer_append_algorithm();
""", """    // 2.1. Abort the buffer append algorithm if it is running.
    // NB: A pending range removal captured the same generation, so it is aborted as well.
    abort_buffer_append_algorithm();
    m_range_removal_running = false;
"""),
        ("""// https://w3c.github.io/media-source/#dom-sourcebuffer-changetype
""", """// """ + MARQUEUR + """
WebIDL::ExceptionOr<void> SourceBuffer::check_attached_and_idle() const
{
    if (!m_media_source->source_buffers()->contains(*this))
        return WebIDL::InvalidStateError::create("SourceBuffer has been removed"_utf16);
    if (updating())
        return WebIDL::InvalidStateError::create("SourceBuffer is updating"_utf16);
    return {};
}

// https://w3c.github.io/media-source/#dom-sourcebuffer-timestampoffset
double SourceBuffer::timestamp_offset() const
{
    return m_processor->timestamp_offset();
}

// https://w3c.github.io/media-source/#dom-sourcebuffer-timestampoffset
WebIDL::ExceptionOr<void> SourceBuffer::set_timestamp_offset(double offset)
{
    // 1. Let new timestamp offset equal the new value being assigned to this attribute.
    // 2. If this object has been removed from the sourceBuffers attribute of the parent media source, then throw an
    //    InvalidStateError exception and abort these steps.
    // 3. If the updating attribute equals true, then throw an InvalidStateError exception and abort these steps.
    TRY(check_attached_and_idle());

    // 4. If the readyState attribute of the parent media source is in the "ended" state, then set it to "open" and
    //    queue a task to fire an event named sourceopen at the parent media source.
    if (m_media_source->ready_state() == ReadyState::Ended)
        m_media_source->set_ready_state_to_open_and_fire_sourceopen_event();

    // 5. If the [[append state]] equals PARSING_MEDIA_SEGMENT, then throw an InvalidStateError and abort these steps.
    if (m_processor->is_parsing_media_segment())
        return WebIDL::InvalidStateError::create("Cannot change timestampOffset while parsing a media segment"_utf16);

    // 6. If the mode attribute equals "sequence", then set the [[group start timestamp]] to new timestamp offset.
    // 7. Update the attribute to new timestamp offset.
    m_processor->set_timestamp_offset(offset);
    return {};
}

// https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowstart
double SourceBuffer::append_window_start() const
{
    return m_processor->append_window_start();
}

// https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowstart
WebIDL::ExceptionOr<void> SourceBuffer::set_append_window_start(double start)
{
    TRY(check_attached_and_idle());
    if (start < 0 || start >= append_window_end())
        return WebIDL::SimpleException { WebIDL::SimpleExceptionType::TypeError, "appendWindowStart is out of range"_utf16 };
    m_processor->set_append_window(start, append_window_end());
    return {};
}

// https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowend
double SourceBuffer::append_window_end() const
{
    return m_processor->append_window_end();
}

// https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowend
WebIDL::ExceptionOr<void> SourceBuffer::set_append_window_end(double end)
{
    TRY(check_attached_and_idle());
    if (isnan(end) || end <= append_window_start())
        return WebIDL::SimpleException { WebIDL::SimpleExceptionType::TypeError, "appendWindowEnd is out of range"_utf16 };
    m_processor->set_append_window(append_window_start(), end);
    return {};
}

// https://w3c.github.io/media-source/#dom-sourcebuffer-remove
WebIDL::ExceptionOr<void> SourceBuffer::remove(double start, double end)
{
    // 1. If this object has been removed from the sourceBuffers attribute of the parent media source then throw an
    //    InvalidStateError exception and abort these steps.
    // 2. If the updating attribute equals true, then throw an InvalidStateError exception and abort these steps.
    TRY(check_attached_and_idle());

    // 3. If duration equals NaN, then throw a TypeError exception and abort these steps.
    // 4. If start is negative or greater than duration, then throw a TypeError exception and abort these steps.
    auto duration = m_media_source->duration();
    if (isnan(duration) || start < 0 || start > duration)
        return WebIDL::SimpleException { WebIDL::SimpleExceptionType::TypeError, "start is out of range"_utf16 };

    // 5. If end is less than or equal to start or end equals NaN, then throw a TypeError exception and abort these steps.
    if (isnan(end) || end <= start)
        return WebIDL::SimpleException { WebIDL::SimpleExceptionType::TypeError, "end is out of range"_utf16 };

    // 6. If the readyState attribute of the parent media source is in the "ended" state then set it to "open" and queue
    //    a task to fire an event named sourceopen at the parent media source.
    if (m_media_source->ready_state() == ReadyState::Ended)
        m_media_source->set_ready_state_to_open_and_fire_sourceopen_event();

    // 7. Run the range removal algorithm with start and end as the start and end of the removal range.
    // https://w3c.github.io/media-source/#sourcebuffer-range-removal
    // 3. Set the updating attribute to true.
    m_processor->set_updating(true);
    m_range_removal_running = true;

    // 4. Queue a task to fire an event named updatestart at this SourceBuffer object.
    m_media_source->queue_a_media_source_task(GC::create_function(GC::Heap::the(), [this] {
        dispatch_event(m_media_source->create_associated_event(EventNames::updatestart));
    }));

    // 5. Return control to the caller and run the rest of the steps asynchronously.
    m_media_source->queue_a_media_source_task(GC::create_function(GC::Heap::the(), [this, start, end, append_generation = m_append_generation] {
        if (append_generation != m_append_generation)
            return;

        // 6. Run the coded frame removal algorithm with start and end as the start and end of the removal range.
        m_processor->run_coded_frame_removal(AK::Duration::from_seconds_f64(start), AK::Duration::from_seconds_f64(end));
        if (auto media_element = m_media_source->media_element_assigned_to())
            media_element->update_ready_state();

        // 7. Set the updating attribute to false.
        // 8. Queue a task to fire an event named update at this SourceBuffer object.
        // 9. Queue a task to fire an event named updateend at this SourceBuffer object.
        m_range_removal_running = false;
        finish_buffer_append();
    }));

    return {};
}

// https://w3c.github.io/media-source/#dom-sourcebuffer-changetype
"""),
        ("""    // FIXME: 5. If the media segment contains data beyond the current duration, then run the duration change
    //           algorithm with new duration set to the maximum of the current duration and the group end timestamp.
""", """    // 5. If the media segment contains data beyond the current duration, then run the duration change
    //    algorithm with new duration set to the maximum of the current duration and the group end timestamp.
    auto group_end = m_processor->group_end_timestamp().to_seconds_f64();
    if (!isnan(m_media_source->duration()) && group_end > m_media_source->duration())
        m_media_source->run_duration_change_algorithm(group_end);
"""),
    ],
    "SourceBufferProcessor.h": [
        ("""    void set_reached_end_of_stream();
""", """    // """ + MARQUEUR + """
    double timestamp_offset() const { return m_timestamp_offset; }
    void set_timestamp_offset(double);
    double append_window_start() const { return m_append_window_start; }
    double append_window_end() const { return m_append_window_end; }
    void set_append_window(double start, double end);
    void run_coded_frame_removal(AK::Duration start, AK::Duration end);

    void set_reached_end_of_stream();
"""),
        ("""    // https://w3c.github.io/media-source/#dfn-buffer-full-flag
""", """    // https://w3c.github.io/media-source/#dom-sourcebuffer-timestampoffset
    double m_timestamp_offset { 0 };
    // https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowstart
    double m_append_window_start { 0 };
    // https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowend
    double m_append_window_end { AK::Infinity<double> };
    // https://w3c.github.io/media-source/#dfn-buffer-full-flag
"""),
        ("#include <AK/HashMap.h>\n", "#include <AK/HashMap.h>\n#include <AK/Math.h>\n"),
    ],
    "SourceBufferProcessor.cpp": [
        ("""        auto& demuxer = track_buffer.demuxer();

""", """        auto& demuxer = track_buffer.demuxer();
        auto decode_timestamp = decode_timestamp_for(track_buffer);

"""),
        ("""        // 7. Let frame end timestamp equal the sum of presentation timestamp and frame duration.
""", """        // 7. Let frame end timestamp equal the sum of presentation timestamp and frame duration.
        // NB: Every timestamp below is after the offset.
"""),
        ("""        auto& frame = demuxed_frame.coded_frame;
""", """        auto& frame = demuxed_frame.coded_frame;
        // """ + MARQUEUR + """ : l'horodatage du flux, avant tout decalage.
        auto const media_timestamp = frame.timestamp();
        auto const media_decode_timestamp = frame.decode_timestamp();
"""),
        ("""        auto presentation_timestamp = frame.timestamp();
        // FIXME: For VP9, decode timestamp equals presentation timestamp. This will need to differ when H.264 is
        //        supported by MSE.
        auto decode_timestamp = frame.timestamp();
""", """        auto presentation_timestamp = media_timestamp;
"""),
        ("""        // FIXME: 3. If mode equals "sequence" and group start timestamp is set, then run the following steps:

        // FIXME: 4. If timestampOffset is not 0, then run the following steps:
""", """        // 3. If mode equals "sequence" and group start timestamp is set, then run the following steps:
        if (m_mode == AppendMode::Sequence && m_group_start_timestamp.has_value()) {
            // 1. Set timestampOffset equal to group start timestamp - presentation timestamp.
            m_timestamp_offset = (m_group_start_timestamp.value() - presentation_timestamp).to_seconds_f64();
            // 2. Set group end timestamp equal to group start timestamp.
            m_group_end_timestamp = m_group_start_timestamp.value();
            // 3. Set the need random access point flag on all track buffers to true.
            set_need_random_access_point_flag_on_all_track_buffers(true);
            // 4. Unset group start timestamp.
            m_group_start_timestamp = {};
        }

        // 4. If timestampOffset is not 0, then add it to the presentation timestamp and to the decode timestamp.
        if (m_timestamp_offset != 0)
            presentation_timestamp = presentation_timestamp + AK::Duration::from_seconds_f64(m_timestamp_offset);

        // AD-HOC: H.264 decodes frames ahead of their presentation. Within a group of pictures only the order and the
        //         spacing of the decode timestamps matter, so each group is shifted to start at its keyframe's
        //         presentation timestamp: groups of two qualities, whose delays differ, then never interleave.
        auto decode_timestamp_for = [&](TrackBuffer& track_buffer) {
            if (frame.is_keyframe())
                track_buffer.set_decode_delay(media_timestamp - media_decode_timestamp);
            return presentation_timestamp - media_timestamp + media_decode_timestamp + track_buffer.decode_delay();
        };
"""),
        ("""        // FIXME: 8. If presentation timestamp is less than appendWindowStart, then set the need random access
        //           point flag to true, drop the coded frame, and jump to the top of the loop.

        // FIXME: 9. If frame end timestamp is greater than appendWindowEnd, then set the need random access
        //           point flag to true, drop the coded frame, and jump to the top of the loop.
""", """        // 8. If presentation timestamp is less than appendWindowStart, then set the need random access
        //    point flag to true, drop the coded frame, and jump to the top of the loop.
        // 9. If frame end timestamp is greater than appendWindowEnd, then set the need random access
        //    point flag to true, drop the coded frame, and jump to the top of the loop.
        // AD-HOC: A frame that only straddles the default start (0) is kept: an offset rounded by a page would
        //         otherwise cost a whole group of pictures.
        {
            bool before_window = m_append_window_start > 0
                ? presentation_timestamp < AK::Duration::from_seconds_f64(m_append_window_start)
                : presentation_timestamp < AK::Duration::zero() && frame_end_timestamp <= AK::Duration::zero();
            bool after_window = m_append_window_end != AK::Infinity<double>
                && frame_end_timestamp > AK::Duration::from_seconds_f64(m_append_window_end);
            if (before_window || after_window) {
                track_buffer.set_need_random_access_point_flag(true);
                continue;
            }
        }
"""),
        ("""        demuxer.remove_coded_frames_and_dependants_in_range(presentation_timestamp, frame_end_timestamp);
""", """        // AD-HOC: A frame without a duration still replaces the one that starts at the same time.
        // A frame shown before one already received from the same group (H.264) replaces nothing: the later one did.
        auto removal_start = max(presentation_timestamp, track_buffer.highest_end_timestamp().value_or(presentation_timestamp));
        if (!track_buffer.highest_end_timestamp().has_value())
            frame_end_timestamp = max(frame_end_timestamp, presentation_timestamp + AK::Duration::from_nanoseconds(1));
        demuxer.remove_coded_frames_and_dependants_in_range(removal_start, frame_end_timestamp);
"""),
        ("""        demuxer.add_coded_frame(move(frame));
""", """        frame.set_timestamps(presentation_timestamp, decode_timestamp);
        demuxer.add_coded_frame(move(frame));
"""),
        ("""void SourceBufferProcessor::drop_consumed_bytes_from_input_buffer()
""", """void SourceBufferProcessor::set_timestamp_offset(double offset)
{
    if (m_mode == AppendMode::Sequence)
        m_group_start_timestamp = AK::Duration::from_seconds_f64(offset);
    m_timestamp_offset = offset;
}

void SourceBufferProcessor::set_append_window(double start, double end)
{
    m_append_window_start = start;
    m_append_window_end = end;
}

// https://w3c.github.io/media-source/#sourcebuffer-coded-frame-removal
void SourceBufferProcessor::run_coded_frame_removal(AK::Duration start, AK::Duration end)
{
    // 3. For each track buffer in this SourceBuffer, run the following steps:
    bool removed_last_decoded_frame = false;
    for (auto& [track_id, track_buffer] : m_track_buffers) {
        // NB: Steps 1-3 and the decoding dependencies up to the next random access point are handled by the demuxer.
        track_buffer->demuxer().remove_coded_frames_and_dependants_in_range(start, end);
        auto last_decode_timestamp = track_buffer->last_decode_timestamp();
        if (last_decode_timestamp.has_value() && !track_buffer->demuxer().has_frame_at(last_decode_timestamp.value()))
            removed_last_decoded_frame = true;
    }

    // For each removed frame, if the frame has a decode timestamp equal to the last decode timestamp for the frame's
    // track, unset the append state of all track buffers and require a random access point.
    if (removed_last_decoded_frame) {
        unset_all_track_buffer_timestamps();
        set_need_random_access_point_flag_on_all_track_buffers(true);
    }

    // 4. If the [[buffer full flag]] equals true and this object is ready to accept more bytes, then set it to false.
    if (!m_track_buffers.is_empty() && total_buffered_bytes() < capacity_in_bytes())
        m_buffer_full_flag = false;
}

void SourceBufferProcessor::drop_consumed_bytes_from_input_buffer()
"""),
    ],
    # Une seconde initialisation rouvre la zone d'en-tete : ffmpeg y met Tags et Void
    # avant le premier Cluster. Et un element ignore coupe entre deux ajouts se relit
    # depuis son debut.
    "WebMByteStreamParser.cpp": [
        ("""    m_current_media_segment_data.clear();
    restore_position.disarm();
""", """    m_current_media_segment_data.clear();
    m_cluster_has_been_read = false; // """ + MARQUEUR + """
    restore_position.disarm();
"""),
        ("""            if (!first_is_one_of(element_id, CUES_ID, CHAPTERS_ELEMENT_ID)) {
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                break;
            }

            TRY(streamer.read_unknown_element());
""", """            if (!first_is_one_of(element_id, CUES_ID, CHAPTERS_ELEMENT_ID)) {
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                break;
            }

            if (auto skipped = streamer.read_unknown_element(); skipped.is_error()) {
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                return skipped.release_error();
            }
"""),
        ("""                || element_id == CLUSTER_ELEMENT_ID) {
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                break;
            }

            TRY(streamer.read_unknown_element());
""", """                || element_id == CLUSTER_ELEMENT_ID) {
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                break;
            }

            if (auto skipped = streamer.read_unknown_element(); skipped.is_error()) {
                TRY(cursor.seek(position_before, SeekMode::SetPosition));
                return skipped.release_error();
            }
"""),
    ],
    "TrackBuffer.h": [
        ("""    // https://w3c.github.io/media-source/#track-buffer-ranges
""", """    // """ + MARQUEUR + """
    AK::Duration decode_delay() const { return m_decode_delay; }
    void set_decode_delay(AK::Duration delay) { m_decode_delay = delay; }

    // https://w3c.github.io/media-source/#track-buffer-ranges
"""),
        ("""    NonnullRefPtr<TrackBufferDemuxer> m_demuxer;
""", """    NonnullRefPtr<TrackBufferDemuxer> m_demuxer;
    AK::Duration m_decode_delay;
"""),
    ],
    "TrackBufferDemuxer.h": [
        ("""    void remove_coded_frames_and_dependants_in_range(""", """    bool has_frame_at(AK::Duration) const; // """ + MARQUEUR + """
    void remove_coded_frames_and_dependants_in_range("""),
        ("""    size_t m_read_position { 0 };
""", """    size_t m_read_position { 0 };
    // La trame juste avant m_read_position est-elle bien celle qui vient d'etre
    // lue ? Sinon la suivante depend d'images que le decodeur n'a pas recues.
    bool m_read_is_contiguous { true };
"""),
    ],
    "TrackBufferDemuxer.cpp": [
        ("""    if (insert_index <= m_read_position && (!m_last_returned_timestamp.has_value() || m_last_returned_timestamp.value() > timestamp))
        m_read_position++;
""", """    // """ + MARQUEUR + """ : une trame plus ancienne que la derniere lue passe
    // derriere la position de lecture. Apres un retrait sous la lecture il n'y a plus
    // de derniere : la trame inseree la est la prochaine a lire. La compter comme
    // passee laissait la lecture au bout du tampon, en attente sans fin.
    if (insert_index == m_read_position)
        m_read_is_contiguous = false;
    if (insert_index < m_read_position
        || (insert_index == m_read_position && m_last_returned_timestamp.has_value() && m_last_returned_timestamp.value() > timestamp))
        m_read_position++;
"""),
        ("""void TrackBufferDemuxer::remove_coded_frames_and_dependants_in_range(""", """bool TrackBufferDemuxer::has_frame_at(AK::Duration timestamp) const
{
    Sync::MutexLocker locker { m_mutex };
    return binary_search(m_coded_frames, timestamp, nullptr, [](AK::Duration needle, Media::CodedFrame const& frame) {
        return needle <=> frame.decode_timestamp();
    }) != nullptr;
}

void TrackBufferDemuxer::remove_coded_frames_and_dependants_in_range("""),
        # Les trames sont rangees dans l'ordre de decodage ; les plages et les retraits
        # restent en dates de presentation.
        ("""    auto timestamp = frame.timestamp();
    size_t insert_index = 0;
    auto* existing_coded_frame = binary_search(m_coded_frames, timestamp, &insert_index, [](AK::Duration needle, Media::CodedFrame const& frame) {
        return needle <=> frame.timestamp();
    });
    VERIFY(!existing_coded_frame);
    if (insert_index < m_coded_frames.size() && m_coded_frames[insert_index].timestamp() < timestamp)
        insert_index++;
""", """    auto timestamp = frame.decode_timestamp();
    size_t insert_index = 0;
    binary_search(m_coded_frames, timestamp, &insert_index, [](AK::Duration needle, Media::CodedFrame const& frame) {
        return needle <=> frame.decode_timestamp();
    });
    while (insert_index < m_coded_frames.size() && m_coded_frames[insert_index].decode_timestamp() <= timestamp)
        insert_index++;
"""),
        ("""    while (remove_start < m_coded_frames.size() && m_coded_frames[remove_start].timestamp() < start)
        remove_start++;
""", """    while (remove_start < m_coded_frames.size() && (m_coded_frames[remove_start].timestamp() < start || m_coded_frames[remove_start].timestamp() >= end))
        remove_start++;
"""),
        ("""    while (remove_end < m_coded_frames.size() && m_coded_frames[remove_end].timestamp() < end)
        remove_end++;
    if (remove_end <= remove_start)
        return;
    while (remove_end < m_coded_frames.size() && !m_coded_frames[remove_end].is_keyframe())
        remove_end++;
""", """    while (remove_end < m_coded_frames.size() && !(m_coded_frames[remove_end].is_keyframe() && m_coded_frames[remove_end].timestamp() >= end))
        remove_end++;
    if (remove_end <= remove_start)
        return;
"""),
        ("""    return frame.timestamp() < time_range_start || frame.timestamp() > time_range_end;
""", """    return frame.decode_timestamp() < time_range_start || frame.decode_timestamp() > time_range_end;
"""),
        ("""    auto const& frame = m_coded_frames[0];
    if (!is_frame_evictable_while_locked(frame, current_time))
        return {};
    return frame.timestamp();
""", """    auto const& frame = m_coded_frames[0];
    if (!is_frame_evictable_while_locked(frame, current_time))
        return {};
    return frame.decode_timestamp();
"""),
        ("""    auto const& frame = m_coded_frames.last();
    if (!is_frame_evictable_while_locked(frame, current_time))
        return {};
    return frame.timestamp();
""", """    auto const& frame = m_coded_frames.last();
    if (!is_frame_evictable_while_locked(frame, current_time))
        return {};
    return frame.decode_timestamp();
"""),
        ("""    if (m_coded_frames.is_empty())
        return target;

    size_t nearby_index = 0;
    binary_search(m_coded_frames, target, &nearby_index, [](AK::Duration needle, Media::CodedFrame const& frame) {
        return needle <=> frame.timestamp();
""", """    if (m_coded_frames.is_empty())
        return target;

    size_t nearby_index = 0;
    binary_search(m_coded_frames, target, &nearby_index, [](AK::Duration needle, Media::CodedFrame const& frame) {
        return needle <=> frame.decode_timestamp();
"""),
        ("""        if (m_coded_frames[nearby_index].timestamp() > target)
""", """        if (m_coded_frames[nearby_index].decode_timestamp() > target)
"""),
        ("""    if (m_coded_frames[start].timestamp() < target)
""", """    if (m_coded_frames[start].decode_timestamp() < target)
"""),
        ("""    auto delta = m_coded_frames[m_read_position].timestamp() - m_last_returned_timestamp.value();
""", """    auto delta = m_coded_frames[m_read_position].decode_timestamp() - m_last_returned_timestamp.value();
"""),
        ("""                auto prior_timestamp = m_coded_frames[best_position].timestamp();
""", """                auto prior_timestamp = m_coded_frames[best_position].decode_timestamp();
"""),
        ("""                    auto delta = frame.timestamp() - prior_timestamp;
                    if (delta > max_gap)
                        return true;
                    if (frame.timestamp() >= timestamp)
                        break;
                    prior_timestamp = frame.timestamp();
""", """                    auto delta = frame.decode_timestamp() - prior_timestamp;
                    if (delta > max_gap)
                        return true;
                    if (frame.decode_timestamp() >= timestamp)
                        break;
                    prior_timestamp = frame.decode_timestamp();
"""),
        ("""    if (m_read_position >= remove_end) {
""", """    if (m_read_position == remove_end)
        m_read_is_contiguous = false;
    if (m_read_position >= remove_end) {
"""),
        ("""    m_last_returned_timestamp = m_coded_frames[m_read_position].timestamp();
    return m_coded_frames[m_read_position++];
""", """    // Une autre qualite a remplace ce qui precede : repartir de son image cle. Les
    // images deja passees sont decodees, puis ecartees par l'horloge.
    if (!m_read_is_contiguous) {
        while (m_read_position > 0 && !m_coded_frames[m_read_position].is_keyframe())
            m_read_position--;
        m_read_is_contiguous = true;
    }

    m_last_returned_timestamp = m_coded_frames[m_read_position].decode_timestamp();
    return m_coded_frames[m_read_position++];
"""),
        ("""        for (size_t i = 0; i < m_coded_frames.size(); i++) {
            auto const& frame = m_coded_frames[i];
            if (frame.timestamp() >= timestamp)
                break;
            if (frame.is_keyframe()) {
                best_position = i;
                best_timestamp = frame.timestamp();
            }
        }

        auto max_gap = maximum_time_range_gap();
""", """        auto max_gap = maximum_time_range_gap();
        // Dans l'ordre de decodage ; une image cle y porte sa date de presentation.
        // L'image cle qui tombe pile sur la cible convient ; et celle qui la suit de
        // moins d'un trou tolere l'emporte sur une plage plus ancienne. Sinon une
        // recherche au debut exact d'une seconde plage attendait sans fin.
        best_position = 0;
        bool previous_is_contiguous = false;
        AK::Duration previous_timestamp;
        for (size_t i = 0; i < m_coded_frames.size(); i++) {
            auto const& frame = m_coded_frames[i];
            if (frame.decode_timestamp() > timestamp) {
                previous_is_contiguous = previous_is_contiguous && frame.decode_timestamp() - previous_timestamp <= max_gap;
                if (!previous_is_contiguous && frame.is_keyframe() && frame.decode_timestamp() - timestamp <= max_gap) {
                    best_position = i;
                    best_timestamp = AK::Duration::max();
                }
                break;
            }
            if (frame.is_keyframe()) {
                best_position = i;
                best_timestamp = frame.decode_timestamp();
            }
            previous_is_contiguous = true;
            previous_timestamp = frame.decode_timestamp();
        }

"""),
        ("""    m_read_position = best_position;
""", """    m_read_position = best_position;
    m_read_is_contiguous = true;
"""),
    ],
    # Sans aucune piste, l'intersection valait toute la duree : hls.js croyait la video
    # entiere deja en memoire et ne chargeait jamais le premier segment.
    "../../LibMedia/PlaybackManager.cpp": [
        ("""    TimeRanges intersection { { AK::Duration::zero(), m_duration } };

    for (auto const& demuxer""", """    TimeRanges intersection { { AK::Duration::zero(), m_duration } };
    bool has_track = false; // """ + MARQUEUR + """

    for (auto const& demuxer"""),
        ("""            auto track_ranges = track_state.buffered_ranges;
""", """            has_track = true;
            auto track_ranges = track_state.buffered_ranges;
"""),
        ("""            intersection = intersection.intersection(track_ranges);
        }
    }

    return intersection;
""", """            intersection = intersection.intersection(track_ranges);
        }
    }

    if (!has_track)
        return {};
    return intersection;
"""),
    ],
    "../../LibMedia/CodedFrame.h": [
        ("""    AK::Duration timestamp() const { return m_timestamp; }
""", """    AK::Duration timestamp() const { return m_timestamp; }
    // """ + MARQUEUR + """
    AK::Duration decode_timestamp() const
    {
        if (auto const* video = m_auxiliary_data.get_pointer<CodedVideoFrameData>())
            return video->decode_timestamp().value_or(m_timestamp);
        return m_timestamp;
    }
    void set_timestamps(AK::Duration timestamp, AK::Duration decode_timestamp)
    {
        m_timestamp = timestamp;
        if (m_auxiliary_data.has<CodedVideoFrameData>())
            m_auxiliary_data = CodedVideoFrameData { decode_timestamp };
    }
"""),
    ],
}


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: prepare-mse-retrait.py <arbre-ladybird>", file=sys.stderr)
        return 2
    dossier = Path(sys.argv[1]) / DOSSIER
    prets = {}
    for nom, remplacements in CORRECTIFS.items():
        texte = (dossier / nom).read_text(encoding="utf-8")
        if MARQUEUR in texte:
            continue
        for ancien, nouveau in remplacements:
            if texte.count(ancien) != 1:
                print(f"prepare-mse-retrait: ancre absente ou multiple dans {nom} : {ancien[:70]!r}", file=sys.stderr)
                return 1
            texte = texte.replace(ancien, nouveau)
        if MARQUEUR not in texte:
            print(f"prepare-mse-retrait: marqueur absent de {nom}", file=sys.stderr)
            return 1
        prets[nom] = texte
    for nom, texte in prets.items():
        (dossier / nom).write_text(texte, encoding="utf-8")
    print(f"prepare-mse-retrait: {MARQUEUR} en place")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
