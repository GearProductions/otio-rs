//! The edit algorithms (`otio::edit`), checked against OpenTimelineIO's own expectations.
//!
//! No released OpenTimelineIO has these algorithms yet (0.18.1 does not); they are on its main
//! branch, 8d601ce, before 0.19. Nothing here runs OpenTimelineIO. Instead, every case of
//! upstream's `tests/test_editAlgorithm.cpp` and `tests/test_edit_algo.py` is transcribed below
//! with the values upstream asserts, each under a comment naming the upstream test. Conformance
//! fixtures written by OpenTimelineIO itself will follow once a release ships these algorithms.
//!
//! Tests named `ours_…` are this library's own: documented behaviour with no upstream reference.
//! Where this library deliberately differs from upstream, the case is listed in [`KNOWN`] with
//! the reason, and checked there.

use otio::*;

// ---------------------------------------------------------------------------------------------
// Helpers, as upstream's

fn rt(value: f64, rate: f64) -> RationalTime {
    RationalTime::new(value, rate)
}

fn tr(start: f64, duration: f64, rate: f64) -> TimeRange {
    TimeRange::from_frames(start, duration, rate)
}

fn r24(start: f64, duration: f64) -> TimeRange {
    tr(start, duration, 24.0)
}

fn t24(value: f64) -> RationalTime {
    rt(value, 24.0)
}

/// `new Clip(name, nullptr, range)`: OTIO gives a clip without media a missing reference.
fn clip(name: &str, range: TimeRange) -> Composable {
    Composable::Clip(Clip::new(name, MediaReference::missing(), Some(range)))
}

/// A clip whose media offers `media_range`.
fn clip_with_media(name: &str, media_range: TimeRange, range: TimeRange) -> Composable {
    let mut media = MediaReference::external("media_0", Some(media_range));
    if let MediaReference::Known(m) = &mut media {
        m.name = "media_0".into();
    }
    Composable::Clip(Clip::new(name, media, Some(range)))
}

fn gap(name: &str, range: TimeRange) -> Composable {
    let mut g = Gap::new(range.duration());
    g.item.name = name.into();
    g.item.source_range = Some(range);
    Composable::Gap(g)
}

fn transition(name: &str, in_offset: RationalTime, out_offset: RationalTime) -> Composable {
    let mut t = Transition::new("SMPTE_Dissolve", in_offset, out_offset);
    t.name = name.into();
    Composable::Transition(t)
}

fn track(children: Vec<Composable>) -> Track {
    let mut t = Track::new("", track_kind::VIDEO);
    t.children = children;
    t
}

/// Upstream's `assert_clip_ranges`: each item's trimmed range.
fn clip_ranges(track: &Track) -> Vec<TimeRange> {
    track
        .children
        .iter()
        .filter(|c| c.item().is_some())
        .map(|c| c.trimmed_range().unwrap())
        .collect()
}

/// Upstream's `assert_track_ranges`: each item's range in the track.
fn track_ranges(track: &Track) -> Vec<TimeRange> {
    (0..track.children.len())
        .filter(|&i| track.children[i].item().is_some())
        .map(|i| trimmed_range_of_child(track, i).unwrap().unwrap())
        .collect()
}

fn names(track: &Track) -> Vec<String> {
    track.children.iter().map(|c| c.name().to_string()).collect()
}

fn range_in_track(track: &Track, index: usize) -> TimeRange {
    trimmed_range_of_child(track, index).unwrap().unwrap()
}

fn refused(result: Result<()>, kind: ErrorKind) {
    match result {
        Err(e) => assert_eq!(e.kind, kind, "{e}"),
        Ok(()) => panic!("accepted, expected a refusal ({})", kind.code()),
    }
}

// ---------------------------------------------------------------------------------------------
// test_editAlgorithm.cpp

/// Upstream's `test_edit_slice` helper: one clip, sliced (removing transitions).
fn edit_slice(clip_range: TimeRange, slice_time: RationalTime) -> (Result<()>, Track) {
    let mut t = track(vec![clip("clip_0", clip_range)]);
    let result = slice(&mut t, slice_time, true);
    (result, t)
}

// test_editAlgorithm.cpp: test_edit_slice_1
#[test]
fn upstream_test_edit_slice_1() {
    // Slice in the middle.
    let (res, t) = edit_slice(r24(0.0, 24.0), t24(12.0));
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 12.0), r24(12.0, 12.0)]);
    // Slice at the beginning.
    let (res, t) = edit_slice(r24(0.0, 24.0), t24(0.0));
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 24.0)]);
    // Slice near the beginning.
    let (res, t) = edit_slice(r24(0.0, 24.0), t24(1.0));
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 1.0), r24(1.0, 23.0)]);
    // Slice near the end.
    let (res, t) = edit_slice(r24(0.0, 24.0), t24(23.0));
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 23.0), r24(23.0, 1.0)]);
    // Slice at the end: upstream changes nothing (NOT_AN_ITEM, unseen without an error status);
    // refused here (KNOWN: nothing_to_edit), the track unchanged as upstream expects.
    let (res, t) = edit_slice(r24(0.0, 24.0), t24(24.0));
    refused(res, ErrorKind::NotAnItem);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 24.0)]);
}

// test_editAlgorithm.cpp: test_edit_slice_2
#[test]
fn upstream_test_edit_slice_2() {
    // Three clips of different rates, sliced several times; an item deleted and sliced again.
    let mut t = track(vec![
        clip("clip_0", tr(0.0, 71.94, 23.98)),
        clip("clip_1", tr(0.0, 71.94, 23.98)),
        clip("clip_2", tr(90.0, 90.0, 30.0)),
    ]);
    slice(&mut t, rt(121.0, 30.0), true).unwrap();
    assert_eq!(
        clip_ranges(&t),
        vec![tr(0.0, 71.94, 23.98), tr(0.0, 31.0, 30.0), tr(31.0, 59.0, 30.0), tr(90.0, 90.0, 30.0)]
    );
    assert_eq!(
        track_ranges(&t),
        vec![tr(0.0, 71.94, 23.98), tr(90.0, 31.0, 30.0), tr(121.0, 59.0, 30.0), tr(180.0, 90.0, 30.0)]
    );

    slice(&mut t, rt(122.0, 30.0), true).unwrap();
    assert_eq!(
        clip_ranges(&t),
        vec![
            tr(0.0, 71.94, 23.98),
            tr(0.0, 31.0, 30.0),
            tr(31.0, 1.0, 30.0),
            tr(32.0, 58.0, 30.0),
            tr(90.0, 90.0, 30.0)
        ]
    );
    assert_eq!(
        track_ranges(&t),
        vec![
            tr(0.0, 71.94, 23.98),
            tr(90.0, 31.0, 30.0),
            tr(121.0, 1.0, 30.0),
            tr(122.0, 58.0, 30.0),
            tr(180.0, 90.0, 30.0)
        ]
    );

    t.children.remove(2); // Delete the 1 frame item.
    assert_eq!(
        clip_ranges(&t),
        vec![tr(0.0, 71.94, 23.98), tr(0.0, 31.0, 30.0), tr(32.0, 58.0, 30.0), tr(90.0, 90.0, 30.0)]
    );
    assert_eq!(
        track_ranges(&t),
        vec![tr(0.0, 71.94, 23.98), tr(90.0, 31.0, 30.0), tr(121.0, 58.0, 30.0), tr(179.0, 90.0, 30.0)]
    );

    // Slice again at the same point (does nothing: it is at a start point).
    slice(&mut t, rt(121.0, 30.0), true).unwrap();
    assert_eq!(
        clip_ranges(&t),
        vec![tr(0.0, 71.94, 23.98), tr(0.0, 31.0, 30.0), tr(32.0, 58.0, 30.0), tr(90.0, 90.0, 30.0)]
    );
    assert_eq!(
        track_ranges(&t),
        vec![tr(0.0, 71.94, 23.98), tr(90.0, 31.0, 30.0), tr(121.0, 58.0, 30.0), tr(179.0, 90.0, 30.0)]
    );

    // Slice again for one frame.
    slice(&mut t, rt(122.0, 30.0), true).unwrap();
    let want_clips = vec![
        tr(0.0, 71.94, 23.98),
        tr(0.0, 31.0, 30.0),
        tr(32.0, 1.0, 30.0),
        tr(33.0, 57.0, 30.0),
        tr(90.0, 90.0, 30.0),
    ];
    let want_track = vec![
        tr(0.0, 71.94, 23.98),
        tr(90.0, 31.0, 30.0),
        tr(121.0, 1.0, 30.0),
        tr(122.0, 57.0, 30.0),
        tr(179.0, 90.0, 30.0),
    ];
    assert_eq!(clip_ranges(&t), want_clips);
    assert_eq!(track_ranges(&t), want_track);

    // Slice at the start of the last clip: nothing changes.
    slice(&mut t, rt(179.0, 30.0), true).unwrap();
    assert_eq!(clip_ranges(&t), want_clips);
    assert_eq!(track_ranges(&t), want_track);
}

/// Upstream's `test_edit_slice_transitions` helper: four clips, two transitions.
fn slice_transitions_track() -> Track {
    let mut t = track(vec![
        clip("clip_0", r24(0.0, 24.0)),
        clip("clip_1", r24(0.0, 50.0)),
        clip("clip_2", r24(0.0, 30.0)),
        clip("clip_3", r24(0.0, 25.0)),
    ]);
    t.children.insert(1, transition("transition_0", t24(5.0), t24(3.0)));
    t.children.push(transition("transition_1", t24(5.0), t24(3.0)));
    t
}

// test_editAlgorithm.cpp: test_edit_slice_transitions_1
#[test]
fn upstream_test_edit_slice_transitions_1() {
    // At 24 transition_0 plays (19 to 27), not an item: upstream changes nothing (NOT_AN_ITEM,
    // unseen without an error status); refused here (KNOWN: nothing_to_edit).
    let mut t = slice_transitions_track();
    refused(slice(&mut t, t24(24.0), true), ErrorKind::NotAnItem);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 24.0), r24(24.0, 50.0), r24(74.0, 30.0), r24(104.0, 25.0)]);

    let mut t = slice_transitions_track();
    slice(&mut t, t24(23.0), true).unwrap();
    assert_eq!(
        track_ranges(&t),
        vec![r24(0.0, 23.0), r24(23.0, 1.0), r24(24.0, 50.0), r24(74.0, 30.0), r24(104.0, 25.0)]
    );
}

// test_editAlgorithm.cpp: test_edit_overwrite_0 and test_edit_overwrite_1 (the same case)
#[test]
fn upstream_test_edit_overwrite_0_and_1() {
    for _ in 0..2 {
        // Overwrite past the clip.
        let mut t = track(vec![clip("clip_0", r24(0.0, 24.0))]);
        overwrite(&mut t, clip("clip_1", r24(0.0, 24.0)), r24(48.0, 24.0), true, None).unwrap();
        assert_eq!(t.children.len(), 3);
        assert!(matches!(t.children[1], Composable::Gap(_)));
        assert_eq!(t.duration().unwrap(), t24(72.0));
        assert_eq!(range_in_track(&t, 2), r24(48.0, 24.0));
    }
}

// test_editAlgorithm.cpp: test_edit_overwrite_2
#[test]
fn upstream_test_edit_overwrite_2() {
    // Overwrite a single frame inside the clip.
    let mut t = track(vec![clip("clip_0", r24(1.0, 100.0))]);
    overwrite(&mut t, clip("clip_1", r24(1.0, 1.0)), r24(42.0, 1.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), t24(100.0));
    assert_eq!(clip_ranges(&t), vec![r24(1.0, 42.0), r24(1.0, 1.0), r24(44.0, 57.0)]);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 42.0), r24(42.0, 1.0), r24(43.0, 57.0)]);
}

// test_editAlgorithm.cpp: test_edit_overwrite_3
#[test]
fn upstream_test_edit_overwrite_3() {
    // Overwrite a portion of two clips.
    let mut t = track(vec![clip("clip_0", r24(0.0, 24.0)), clip("clip_1", r24(0.0, 24.0))]);
    let duration = t.duration().unwrap();
    overwrite(&mut t, clip("clip_2", r24(0.0, 24.0)), r24(12.0, 24.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 12.0), r24(12.0, 24.0), r24(36.0, 12.0)]);
}

// test_editAlgorithm.cpp: test_edit_overwrite_partial_first_full_last
#[test]
fn upstream_test_edit_overwrite_partial_first_full_last() {
    // Partly over one clip and wholly over the next, ending at the composition's end.
    let mut t = track(vec![
        clip("clip_0", r24(0.0, 24.0)),
        clip("clip_1", r24(0.0, 24.0)),
        clip("clip_2", r24(0.0, 24.0)),
    ]);
    overwrite(&mut t, clip("over", r24(0.0, 100.0)), r24(36.0, 36.0), true, None).unwrap();
    assert_eq!(t.children.len(), 3);
    assert_eq!(names(&t), vec!["clip_0", "clip_1", "over"]);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 24.0), r24(24.0, 12.0), r24(36.0, 36.0)]);
}

// test_editAlgorithm.cpp: test_edit_overwrite_4
#[test]
fn upstream_test_edit_overwrite_4() {
    let mut t = track(vec![clip("clip_0", r24(0.0, 704.0))]);
    let duration = t.duration().unwrap();
    overwrite(&mut t, clip("over_1", r24(0.0, 1.0)), r24(272.0, 1.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 272.0), r24(272.0, 1.0), r24(273.0, 431.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 272.0), r24(0.0, 1.0), r24(273.0, 431.0)]);
}

// test_editAlgorithm.cpp: test_edit_overwrite_5
#[test]
fn upstream_test_edit_overwrite_5() {
    let r30 = |s, d| tr(s, d, 30.0);
    let mut t = track(vec![clip("clip_0", r30(0.0, 704.0))]);
    let duration = t.duration().unwrap();
    overwrite(&mut t, clip("over_1", r30(0.0, 1.0)), r30(272.0, 1.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), vec![r30(0.0, 272.0), r30(272.0, 1.0), r30(273.0, 431.0)]);
    assert_eq!(clip_ranges(&t), vec![r30(0.0, 272.0), r30(0.0, 1.0), r30(273.0, 431.0)]);

    // Another portion.
    overwrite(&mut t, clip("over_2", r30(0.0, 1.0)), r30(360.0, 1.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    let want_track = vec![r30(0.0, 272.0), r30(272.0, 1.0), r30(273.0, 87.0), r30(360.0, 1.0), r30(361.0, 343.0)];
    let want_clips = vec![r30(0.0, 272.0), r30(0.0, 1.0), r30(273.0, 87.0), r30(0.0, 1.0), r30(361.0, 343.0)];
    assert_eq!(track_ranges(&t), want_track);
    assert_eq!(clip_ranges(&t), want_clips);

    // The same portion again.
    overwrite(&mut t, clip("over_3", r30(0.0, 1.0)), r30(360.0, 1.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), want_track);
    assert_eq!(clip_ranges(&t), want_clips);
}

// test_editAlgorithm.cpp: test_edit_overwrite_6
#[test]
fn upstream_test_edit_overwrite_6() {
    // Three clips of different rates.
    let mut t = track(vec![
        clip("clip_0", tr(0.0, 71.94, 23.98)),
        clip("clip_1", tr(0.0, 71.94, 23.98)),
        clip("clip_2", tr(90.0, 90.0, 30.0)),
    ]);
    let duration = t.duration().unwrap();
    overwrite(&mut t, clip("over_1", tr(0.0, 1.0, 30.0)), tr(137.0, 1.0, 30.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(
        track_ranges(&t),
        vec![
            tr(0.0, 71.94, 23.98),
            tr(90.0, 47.0, 30.0),
            tr(137.0, 1.0, 30.0),
            tr(138.0, 42.0, 30.0),
            tr(180.0, 90.0, 30.0)
        ]
    );
    assert_eq!(
        clip_ranges(&t),
        vec![
            tr(0.0, 71.94, 23.98),
            tr(0.0, 47.0, 30.0),
            tr(0.0, 1.0, 30.0),
            tr(48.0, 42.0, 30.0),
            tr(90.0, 90.0, 30.0)
        ]
    );
}

// test_editAlgorithm.cpp: test_edit_overwrite_7
#[test]
fn upstream_test_edit_overwrite_7() {
    // Overwrite past the clip, creating a gap.
    let mut t = track(vec![clip("clip_0", r24(0.0, 704.0))]);
    overwrite(&mut t, clip("over_1", r24(0.0, 1.0)), r24(800.0, 1.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), t24(801.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 704.0), r24(704.0, 96.0), r24(800.0, 1.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 704.0), r24(0.0, 96.0), r24(0.0, 1.0)]);
}

// test_editAlgorithm.cpp: test_edit_overwrite_8
#[test]
fn upstream_test_edit_overwrite_8() {
    // Overwrite before the clip, creating a gap.
    let mut t = track(vec![clip("clip_0", r24(0.0, 704.0))]);
    overwrite(&mut t, clip("over_1", r24(0.0, 1.0)), r24(-30.0, 1.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), t24(734.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 1.0), r24(1.0, 29.0), r24(30.0, 704.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 1.0), r24(0.0, 29.0), r24(0.0, 704.0)]);
}

// test_editAlgorithm.cpp: test_edit_overwrite_9
#[test]
fn upstream_test_edit_overwrite_9() {
    // Overwrite from before the clip into it.
    let mut t = track(vec![clip("clip_0", r24(0.0, 704.0))]);
    let duration = t.duration().unwrap();
    overwrite(&mut t, clip("over_1", r24(0.0, 100.0)), r24(-30.0, 70.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 70.0), r24(70.0, 634.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 70.0), r24(70.0, 634.0)]);
}

// test_editAlgorithm.cpp: test_edit_overwrite_10
#[test]
fn upstream_test_edit_overwrite_10() {
    // Overwrite inside the clip with a longer clip.
    let mut t = track(vec![clip("clip_0", r24(0.0, 704.0))]);
    overwrite(&mut t, clip("over_1", r24(0.0, 100.0)), r24(20.0, 70.0), true, None).unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 70.0), r24(90.0, 614.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(0.0, 70.0), r24(90.0, 614.0)]);
}

fn two_clips() -> Track {
    track(vec![clip("clip_0", r24(0.0, 24.0)), clip("clip_1", r24(0.0, 24.0))])
}

// test_editAlgorithm.cpp: test_edit_insert_1
#[test]
fn upstream_test_edit_insert_1() {
    // Insert at the middle of clip_0.
    let mut t = two_clips();
    insert(&mut t, clip("insert_1", r24(0.0, 12.0)), t24(12.0), true, None).unwrap();
    assert_eq!(t.children.len(), 4);
    assert_eq!(t.duration().unwrap(), t24(60.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 12.0), r24(12.0, 12.0), r24(24.0, 12.0), r24(36.0, 24.0)]);
}

// test_editAlgorithm.cpp: test_edit_insert_2
#[test]
fn upstream_test_edit_insert_2() {
    // Insert at the start of clip_0.
    let mut t = two_clips();
    insert(&mut t, clip("insert_1", r24(0.0, 12.0)), t24(0.0), true, None).unwrap();
    assert_eq!(t.children.len(), 3);
    assert_eq!(t.duration().unwrap(), t24(60.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 12.0), r24(12.0, 24.0), r24(36.0, 24.0)]);
}

// test_editAlgorithm.cpp: test_edit_insert_3
#[test]
fn upstream_test_edit_insert_3() {
    // Insert before the start (at index 0).
    let mut t = two_clips();
    insert(&mut t, clip("insert_1", r24(0.0, 12.0)), t24(-1.0), true, None).unwrap();
    assert_eq!(t.children.len(), 3);
    assert_eq!(t.duration().unwrap(), t24(60.0));
    assert_eq!(names(&t), vec!["insert_1", "clip_0", "clip_1"]);
    assert_eq!(range_in_track(&t, 1), r24(12.0, 24.0));
    assert_eq!(range_in_track(&t, 2), r24(36.0, 24.0));
    assert_eq!(range_in_track(&t, 0), r24(0.0, 12.0));
}

// test_editAlgorithm.cpp: test_edit_insert_4 (the first of two with this name)
#[test]
fn upstream_test_edit_insert_4_at_start_of_clip_1() {
    let mut t = two_clips();
    insert(&mut t, clip("insert_1", r24(0.0, 12.0)), t24(24.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), t24(60.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 24.0), r24(24.0, 12.0), r24(36.0, 24.0)]);
}

// test_editAlgorithm.cpp: test_edit_insert_4 (the second of two with this name)
#[test]
fn upstream_test_edit_insert_4_at_end() {
    // Insert at the end of clip_1 (append).
    let mut t = two_clips();
    insert(&mut t, clip("insert_1", r24(0.0, 12.0)), t24(48.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), t24(60.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 24.0), r24(24.0, 24.0), r24(48.0, 12.0)]);
}

// test_editAlgorithm.cpp: test_edit_insert_5
#[test]
fn upstream_test_edit_insert_5() {
    // Insert near the beginning of clip_0.
    let mut t = two_clips();
    insert(&mut t, clip("insert_1", r24(0.0, 12.0)), t24(1.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), t24(60.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 1.0), r24(1.0, 12.0), r24(13.0, 23.0), r24(36.0, 24.0)]);
}

// test_editAlgorithm.cpp: test_edit_insert_6
#[test]
fn upstream_test_edit_insert_6() {
    // Insert near the end of clip_1.
    let mut t = two_clips();
    insert(&mut t, clip("insert_1", r24(0.0, 12.0)), t24(47.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), t24(60.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 24.0), r24(24.0, 23.0), r24(47.0, 12.0), r24(59.0, 1.0)]);
}

// test_editAlgorithm.cpp: test_edit_insert_7
#[test]
fn upstream_test_edit_insert_7() {
    // Insert at the end of clips of mixed rates.
    let clip_1 = clip("Dinky_2015-06-11", tr(0.0, 71.94, 23.98));
    let mut t = track(vec![
        clip("PSR63_2012-06-02", tr(0.0, 71.94, 23.98)),
        clip_1.clone(),
        clip("BART_2021-02-07", tr(90.0, 90.0, 30.0)),
    ]);
    let duration = t.duration().unwrap();
    t.children.remove(1);
    assert_eq!(t.duration().unwrap(), rt(180.0, 30.0));
    assert_eq!(clip_ranges(&t), vec![tr(0.0, 71.94, 23.98), tr(90.0, 90.0, 30.0)]);

    // Insert at the end of clip 2.
    insert(&mut t, clip_1.clone(), rt(180.0, 30.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(clip_ranges(&t), vec![tr(0.0, 71.94, 23.98), tr(90.0, 90.0, 30.0), tr(0.0, 71.94, 23.98)]);

    t.children.remove(2);
    assert_eq!(t.duration().unwrap(), rt(180.0, 30.0));
    assert_eq!(clip_ranges(&t), vec![tr(0.0, 71.94, 23.98), tr(90.0, 90.0, 30.0)]);

    // Insert at the end of clip 1.
    insert(&mut t, clip_1, rt(90.0, 30.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(clip_ranges(&t), vec![tr(0.0, 71.94, 23.98), tr(0.0, 71.94, 23.98), tr(90.0, 90.0, 30.0)]);
}

// test_editAlgorithm.cpp: test_edit_insert_8
#[test]
fn upstream_test_edit_insert_8() {
    // Insert in the middle of a clip far into its media.
    let rate = 23.976024;
    let mut t = track(vec![clip("spiderman", tr(1575360.0, 3809.0, rate))]);
    insert(&mut t, clip("spider insert", tr(1575360.0, 1.0, rate)), rt(141.0, rate), true, None).unwrap();
    assert_eq!(
        clip_ranges(&t),
        vec![tr(1575360.0, 141.0, rate), tr(1575360.0, 1.0, rate), tr(1575501.0, 3668.0, rate)]
    );
    assert_eq!(
        track_ranges(&t),
        vec![tr(0.0, 141.0, rate), tr(141.0, 1.0, rate), tr(142.0, 3668.0, rate)]
    );
}

/// Upstream's `test_edit_slip` helper: one clip with media, slipped.
fn edit_slip(media_range: TimeRange, clip_range: TimeRange, slip_time: RationalTime) -> TimeRange {
    let mut t = track(vec![clip_with_media("clip_0", media_range, clip_range)]);
    slip(&mut t, 0, slip_time).unwrap();
    t.children[0].trimmed_range().unwrap()
}

// test_editAlgorithm.cpp: test_edit_slip
#[test]
fn upstream_test_edit_slip() {
    let media_range = r24(-15.0, 63.0);
    let clip_range = r24(0.0, 36.0);
    assert_eq!(edit_slip(media_range, clip_range, t24(5.0)), r24(5.0, 36.0));
    assert_eq!(edit_slip(media_range, clip_range, t24(12.0)), r24(12.0, 36.0));
    assert_eq!(edit_slip(media_range, clip_range, t24(20.0)), r24(12.0, 36.0));
    assert_eq!(edit_slip(media_range, clip_range, t24(-5.0)), r24(-5.0, 36.0));
    assert_eq!(edit_slip(media_range, clip_range, t24(-15.0)), r24(-15.0, 36.0));
    assert_eq!(edit_slip(media_range, clip_range, t24(-30.0)), r24(-15.0, 36.0));
}

/// Upstream's `test_edit_slide` helper: three clips, the first with media; the second slid.
fn edit_slide(media_range: TimeRange, slide_time: RationalTime) -> (Result<()>, Track) {
    let mut t = track(vec![
        clip_with_media("clip_0", media_range, r24(0.0, 24.0)),
        clip("clip_1", r24(0.0, 30.0)),
        clip("clip_2", r24(0.0, 40.0)),
    ]);
    let result = slide(&mut t, 1, slide_time);
    (result, t)
}

// test_editAlgorithm.cpp: test_edit_slide
#[test]
fn upstream_test_edit_slide() {
    let media_range = r24(0.0, 48.0);
    let unchanged = vec![r24(0.0, 24.0), r24(24.0, 30.0), r24(54.0, 40.0)];
    // Slide 0: no change.
    let (res, t) = edit_slide(media_range, t24(0.0));
    res.unwrap();
    assert_eq!(track_ranges(&t), unchanged);
    // Slide right +12.
    let (res, t) = edit_slide(media_range, t24(12.0));
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 36.0), r24(36.0, 30.0), r24(66.0, 40.0)]);
    // Slide right +48, which clamps.
    let (res, t) = edit_slide(media_range, t24(48.0));
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 48.0), r24(48.0, 30.0), r24(78.0, 40.0)]);
    // Slide left -10.
    let (res, t) = edit_slide(media_range, t24(-10.0));
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 14.0), r24(14.0, 30.0), r24(44.0, 40.0)]);
    // Slide left -24, which upstream calls invalid and ignores; refused here
    // (KNOWN: slide_past_previous), the track unchanged as upstream expects.
    let (res, t) = edit_slide(media_range, t24(-24.0));
    refused(res, ErrorKind::InvalidEdit);
    assert_eq!(track_ranges(&t), unchanged);
}

/// A gap and two clips, as upstream's trim, ripple and roll tests build.
fn gap_and_two_clips(clip_1: TimeRange, clip_2: TimeRange) -> Track {
    track(vec![gap("gap_0", r24(0.0, 20.0)), clip("clip_1", clip_1), clip("clip_2", clip_2)])
}

// test_editAlgorithm.cpp: test_edit_trim_1
#[test]
fn upstream_test_edit_trim_1() {
    // Trim the start later: the gap before takes the time.
    let mut t = gap_and_two_clips(r24(5.0, 50.0), r24(0.0, 10.0));
    let duration = t.duration().unwrap();
    trim(&mut t, 1, t24(5.0), t24(0.0), None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 25.0), r24(25.0, 45.0), r24(70.0, 10.0)]);
}

// test_editAlgorithm.cpp: test_edit_trim_2
#[test]
fn upstream_test_edit_trim_2() {
    // Trim the end later: no change, a clip follows.
    let mut t = gap_and_two_clips(r24(5.0, 50.0), r24(0.0, 10.0));
    let duration = t.duration().unwrap();
    trim(&mut t, 1, t24(0.0), t24(5.0), None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 50.0), r24(70.0, 10.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(5.0, 50.0), r24(0.0, 10.0)]);
}

// test_editAlgorithm.cpp: test_edit_trim_3
#[test]
fn upstream_test_edit_trim_3() {
    // Trim the end earlier: a gap fills the hole.
    let mut t = gap_and_two_clips(r24(5.0, 50.0), r24(0.0, 10.0));
    let duration = t.duration().unwrap();
    trim(&mut t, 1, t24(0.0), t24(-5.0), None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 45.0), r24(65.0, 5.0), r24(70.0, 10.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(5.0, 45.0), r24(0.0, 5.0), r24(0.0, 10.0)]);
}

/// Upstream's `test_edit_ripple` helper.
fn edit_ripple(delta_in: f64, delta_out: f64, want_track: Vec<TimeRange>, want_clips: Vec<TimeRange>) {
    let mut t = gap_and_two_clips(r24(5.0, 25.0), r24(5.0, 20.0));
    ripple(&mut t, 1, t24(delta_in), t24(delta_out)).unwrap();
    assert_eq!(track_ranges(&t), want_track);
    assert_eq!(clip_ranges(&t), want_clips);
}

// test_editAlgorithm.cpp: test_edit_ripple_1
#[test]
fn upstream_test_edit_ripple_1() {
    edit_ripple(
        10.0,
        0.0,
        vec![r24(0.0, 20.0), r24(20.0, 15.0), r24(35.0, 20.0)],
        vec![r24(0.0, 20.0), r24(15.0, 15.0), r24(5.0, 20.0)],
    );
}

// test_editAlgorithm.cpp: test_edit_ripple_2
#[test]
fn upstream_test_edit_ripple_2() {
    edit_ripple(
        -10.0,
        0.0,
        vec![r24(0.0, 20.0), r24(20.0, 30.0), r24(50.0, 20.0)],
        vec![r24(0.0, 20.0), r24(0.0, 30.0), r24(5.0, 20.0)],
    );
}

// test_editAlgorithm.cpp: test_edit_ripple_3
#[test]
fn upstream_test_edit_ripple_3() {
    edit_ripple(
        0.0,
        10.0,
        vec![r24(0.0, 20.0), r24(20.0, 35.0), r24(55.0, 20.0)],
        vec![r24(0.0, 20.0), r24(5.0, 35.0), r24(5.0, 20.0)],
    );
}

// test_editAlgorithm.cpp: test_edit_ripple_4
#[test]
fn upstream_test_edit_ripple_4() {
    edit_ripple(
        0.0,
        -10.0,
        vec![r24(0.0, 20.0), r24(20.0, 15.0), r24(35.0, 20.0)],
        vec![r24(0.0, 20.0), r24(5.0, 15.0), r24(5.0, 20.0)],
    );
}

/// Upstream's `test_edit_roll` helper.
fn edit_roll(delta_in: f64, delta_out: f64, want_track: Vec<TimeRange>, want_clips: Vec<TimeRange>) {
    let mut t = gap_and_two_clips(r24(5.0, 30.0), r24(5.0, 20.0));
    roll(&mut t, 1, t24(delta_in), t24(delta_out)).unwrap();
    assert_eq!(track_ranges(&t), want_track);
    assert_eq!(clip_ranges(&t), want_clips);
}

// test_editAlgorithm.cpp: test_edit_roll_1
#[test]
fn upstream_test_edit_roll_1() {
    edit_roll(
        10.0,
        0.0,
        vec![r24(0.0, 30.0), r24(30.0, 20.0), r24(50.0, 20.0)],
        vec![r24(0.0, 30.0), r24(15.0, 20.0), r24(5.0, 20.0)],
    );
}

// test_editAlgorithm.cpp: test_edit_roll_2
#[test]
fn upstream_test_edit_roll_2() {
    edit_roll(
        -10.0,
        0.0,
        vec![r24(0.0, 15.0), r24(15.0, 35.0), r24(50.0, 20.0)],
        vec![r24(0.0, 15.0), r24(0.0, 35.0), r24(5.0, 20.0)],
    );
}

// test_editAlgorithm.cpp: test_edit_roll_3
#[test]
fn upstream_test_edit_roll_3() {
    edit_roll(
        0.0,
        10.0,
        vec![r24(0.0, 20.0), r24(20.0, 40.0), r24(60.0, 10.0)],
        vec![r24(0.0, 20.0), r24(5.0, 40.0), r24(15.0, 10.0)],
    );
}

// test_editAlgorithm.cpp: test_edit_roll_4
#[test]
fn upstream_test_edit_roll_4() {
    edit_roll(
        0.0,
        -10.0,
        vec![r24(0.0, 20.0), r24(20.0, 25.0), r24(45.0, 25.0)],
        vec![r24(0.0, 20.0), r24(5.0, 25.0), r24(0.0, 25.0)],
    );
}

/// Upstream's `test_edit_fill` helper: a clip, a gap, a clip; `fill_0` placed at `track_time`.
fn edit_fill(clip_range: TimeRange, track_time: RationalTime, reference_point: ReferencePoint) -> (Result<()>, Track, RationalTime) {
    let mut t = track(vec![
        clip("clip_0", r24(0.0, 20.0)),
        gap("gap_0", r24(5.0, 30.0)),
        clip("clip_2", r24(5.0, 20.0)),
    ]);
    let duration = t.duration().unwrap();
    let result = fill(&mut t, clip("fill_0", clip_range), track_time, reference_point);
    if result.is_ok() && reference_point == ReferencePoint::Sequence {
        assert_eq!(t.duration().unwrap(), duration);
    }
    (result, t, duration)
}

// test_editAlgorithm.cpp: test_edit_fill_1
#[test]
fn upstream_test_edit_fill_1() {
    // A longer clip in the gap as Fit, which upstream does with a LinearTimeWarp. Upstream expects
    // track ranges [0 for 20, 20 for 35, 55 for 20] and clip ranges [0 for 20, 0 for 35, 5 for 20].
    // Refused here (KNOWN: fill_fit); the track is unchanged.
    let (res, t, _) = edit_fill(r24(0.0, 35.0), t24(20.0), ReferencePoint::Fit);
    refused(res, ErrorKind::NotImplemented);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(5.0, 30.0), r24(5.0, 20.0)]);
}

// test_editAlgorithm.cpp: test_edit_fill_2
#[test]
fn upstream_test_edit_fill_2() {
    // A longer clip at the gap as Source: overwrites the start of the next clip.
    let (res, t, _) = edit_fill(r24(0.0, 35.0), t24(20.0), ReferencePoint::Source);
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 35.0), r24(55.0, 15.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(0.0, 35.0), r24(10.0, 15.0)]);
}

// test_editAlgorithm.cpp: test_edit_fill_3
#[test]
fn upstream_test_edit_fill_3() {
    // An equal clip in the gap as Source.
    let (res, t, _) = edit_fill(r24(0.0, 30.0), t24(20.0), ReferencePoint::Source);
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 30.0), r24(50.0, 20.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(0.0, 30.0), r24(5.0, 20.0)]);
}

// test_editAlgorithm.cpp: test_edit_fill_4
#[test]
fn upstream_test_edit_fill_4() {
    // A shorter clip in the gap as Source.
    let (res, t, _) = edit_fill(r24(0.0, 5.0), t24(20.0), ReferencePoint::Source);
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 5.0), r24(25.0, 25.0), r24(50.0, 20.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(0.0, 5.0), r24(10.0, 25.0), r24(5.0, 20.0)]);
}

// test_editAlgorithm.cpp: test_edit_fill_5
#[test]
fn upstream_test_edit_fill_5() {
    // An equal clip (after trimming) in the gap as Sequence.
    let (res, t, _) = edit_fill(r24(0.0, 35.0), t24(20.0), ReferencePoint::Sequence);
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 30.0), r24(50.0, 20.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(5.0, 30.0), r24(5.0, 20.0)]);
}

// test_editAlgorithm.cpp: test_edit_fill_6
#[test]
fn upstream_test_edit_fill_6() {
    // A longer clip in the gap as Sequence.
    let (res, t, _) = edit_fill(r24(-10.0, 30.0), t24(20.0), ReferencePoint::Sequence);
    res.unwrap();
    assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 15.0), r24(35.0, 15.0), r24(50.0, 20.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(5.0, 15.0), r24(20.0, 15.0), r24(5.0, 20.0)]);
}

// test_editAlgorithm.cpp: test_edit_fill_7 and test_edit_fill_8 (the same case)
#[test]
fn upstream_test_edit_fill_7_and_8() {
    // A shorter clip in the gap as Sequence.
    for _ in 0..2 {
        let (res, t, _) = edit_fill(r24(10.0, 5.0), t24(20.0), ReferencePoint::Sequence);
        res.unwrap();
        assert_eq!(track_ranges(&t), vec![r24(0.0, 20.0), r24(20.0, 5.0), r24(25.0, 25.0), r24(50.0, 20.0)]);
        assert_eq!(clip_ranges(&t), vec![r24(0.0, 20.0), r24(10.0, 5.0), r24(10.0, 25.0), r24(5.0, 20.0)]);
    }
}

// test_editAlgorithm.cpp: test_edit_remove_0
#[test]
fn upstream_test_edit_remove_0() {
    let mut t = track(vec![
        clip("clip_0", r24(0.0, 50.0)),
        clip("clip_1", r24(5.0, 50.0)),
        clip("clip_2", r24(0.0, 10.0)),
    ]);
    let duration = t.duration().unwrap();
    // Remove the second clip (a gap takes its place).
    remove(&mut t, t24(55.0), true, None).unwrap();
    assert_eq!(t.duration().unwrap(), duration);
    assert_eq!(track_ranges(&t), vec![r24(0.0, 50.0), r24(50.0, 50.0), r24(100.0, 10.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 50.0), r24(5.0, 50.0), r24(0.0, 10.0)]);
    // Remove the gap, fill_0 taking its place.
    remove(&mut t, t24(55.0), true, Some(clip("fill_0", r24(0.0, 10.0)))).unwrap();
    assert_eq!(t.duration().unwrap(), t24(70.0));
    assert_eq!(track_ranges(&t), vec![r24(0.0, 50.0), r24(50.0, 10.0), r24(60.0, 10.0)]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 50.0), r24(0.0, 10.0), r24(0.0, 10.0)]);
}

// The four "fails gracefully" regressions put a clip in its own metadata, so that cloning it
// fails, and expect TYPE_MISMATCH. A value here cannot hold itself and cloning cannot fail, so
// the same edits on the same clips succeed (KNOWN: clone_cannot_fail).

// test_editAlgorithm.cpp: regression: slice fails gracefully
#[test]
fn upstream_regression_slice_fails_gracefully() {
    let mut t = track(vec![clip("big clip", r24(0.0, 24.0))]);
    slice(&mut t, t24(12.0), false).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 12.0), r24(12.0, 12.0)]);
}

// test_editAlgorithm.cpp: regression: overwrite fails gracefully
#[test]
fn upstream_regression_overwrite_fails_gracefully() {
    let mut t = track(vec![clip("big clip", r24(0.0, 24.0))]);
    overwrite(&mut t, clip("small clip", r24(0.0, 5.0)), r24(0.0, 12.0), true, None).unwrap();
    assert_eq!(names(&t), vec!["small clip", "big clip"]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 5.0), r24(12.0, 12.0)]);
}

// test_editAlgorithm.cpp: regression: insert fails gracefully
#[test]
fn upstream_regression_insert_fails_gracefully() {
    let mut t = track(vec![clip("big clip", r24(0.0, 24.0))]);
    insert(&mut t, clip("small clip", r24(0.0, 5.0)), t24(12.0), true, None).unwrap();
    assert_eq!(names(&t), vec!["big clip", "small clip", "big clip"]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 12.0), r24(0.0, 5.0), r24(12.0, 12.0)]);
}

// test_editAlgorithm.cpp: regression: fill fails gracefully
#[test]
fn upstream_regression_fill_fails_gracefully() {
    let mut t = track(vec![
        clip("small clip", r24(0.0, 5.0)),
        gap("gap", r24(0.0, 20.0)),
        clip("small clip 2", r24(0.0, 5.0)),
    ]);
    fill(&mut t, clip("big clip", r24(0.0, 24.0)), t24(12.0), ReferencePoint::Sequence).unwrap();
    assert_eq!(names(&t), vec!["small clip", "gap", "big clip", "small clip 2"]);
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 5.0), r24(0.0, 7.0), r24(0.0, 13.0), r24(0.0, 5.0)]);
}

// test_editAlgorithm.cpp: test_edit_source_ranges
#[test]
fn upstream_test_edit_source_ranges() {
    // Clips whose source ranges do not start at zero, so source and track times cannot be mixed
    // up. A track with clips A and B, optionally with a gap between them.
    let make_track = |with_gap: bool| {
        let mut children = vec![clip("A", r24(100.0, 10.0))];
        if with_gap {
            children.push(gap("", r24(0.0, 10.0)));
        }
        children.push(clip("B", r24(200.0, 10.0)));
        track(children)
    };

    // Overwrite the end of A and the start of B.
    let mut t = make_track(false);
    overwrite(&mut t, clip("C", r24(300.0, 4.0)), r24(8.0, 4.0), true, None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(100.0, 8.0), r24(300.0, 4.0), r24(202.0, 8.0)]);

    // Overwrite inside A with a longer clip.
    let mut t = make_track(false);
    overwrite(&mut t, clip("C", r24(300.0, 10.0)), r24(3.0, 4.0), true, None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(100.0, 3.0), r24(300.0, 4.0), r24(107.0, 3.0), r24(200.0, 10.0)]);

    // Insert into A.
    let mut t = make_track(false);
    insert(&mut t, clip("C", r24(300.0, 4.0)), t24(3.0), true, None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(100.0, 3.0), r24(300.0, 4.0), r24(103.0, 7.0), r24(200.0, 10.0)]);

    // Roll the start of B to and past the start of A, which leaves A one frame.
    for delta in [-10.0, -15.0] {
        let mut t = make_track(false);
        roll(&mut t, 1, t24(delta), t24(0.0)).unwrap();
        assert_eq!(clip_ranges(&t), vec![r24(100.0, 1.0), r24(191.0, 19.0)]);
    }

    // Ripple the start of A both ways.
    let mut t = make_track(false);
    ripple(&mut t, 0, t24(3.0), t24(0.0)).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(103.0, 7.0), r24(200.0, 10.0)]);
    ripple(&mut t, 0, t24(-6.0), t24(0.0)).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(97.0, 13.0), r24(200.0, 10.0)]);

    // Trim the start of B, which fills the hole with a gap, and trim it back into A, which does
    // not change A.
    let mut t = make_track(false);
    trim(&mut t, 1, t24(3.0), t24(0.0), None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(100.0, 10.0), r24(0.0, 3.0), r24(203.0, 7.0)]);
    let mut t = make_track(false);
    trim(&mut t, 1, t24(-3.0), t24(0.0), None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(100.0, 10.0), r24(200.0, 10.0)]);

    // Trim the end of A into the gap and away from it.
    let mut t = make_track(true);
    trim(&mut t, 0, t24(0.0), t24(3.0), None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(100.0, 13.0), r24(0.0, 7.0), r24(200.0, 10.0)]);
    trim(&mut t, 0, t24(0.0), t24(-6.0), None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(100.0, 7.0), r24(0.0, 13.0), r24(200.0, 10.0)]);
}

// ---------------------------------------------------------------------------------------------
// test_edit_algo.py

/// `_clip(name, duration, start=0)` at 24.
fn py_clip(name: &str, duration: f64, start: f64) -> Composable {
    clip(name, r24(start, duration))
}

/// `_track(*durations)`: clips A, B, C.
fn py_track(durations: &[f64]) -> Track {
    track(durations.iter().enumerate().map(|(i, &d)| py_clip(&"ABC"[i..i + 1], d, 0.0)).collect())
}

/// `_ranges(track)`: name (else the schema), source start and duration.
fn py_ranges(track: &Track) -> Vec<(String, f64, f64)> {
    track
        .children
        .iter()
        .map(|c| {
            let name = if c.name().is_empty() { c.schema_name() } else { c.name() };
            let r = c.item().unwrap().source_range.unwrap();
            (name.to_string(), r.start_time().value(), r.duration().value())
        })
        .collect()
}

fn want(rows: &[(&str, f64, f64)]) -> Vec<(String, f64, f64)> {
    rows.iter().map(|&(n, s, d)| (n.to_string(), s, d)).collect()
}

// test_edit_algo.py: test_overwrite
#[test]
fn upstream_py_test_overwrite() {
    let mut t = py_track(&[10.0, 10.0]);
    overwrite(&mut t, py_clip("C", 4.0, 0.0), r24(3.0, 4.0), true, None).unwrap();
    assert_eq!(
        py_ranges(&t),
        want(&[("A", 0.0, 3.0), ("C", 0.0, 4.0), ("A", 7.0, 3.0), ("B", 0.0, 10.0)])
    );
}

// test_edit_algo.py: test_insert
#[test]
fn upstream_py_test_insert() {
    let mut t = py_track(&[10.0, 10.0]);
    insert(&mut t, py_clip("C", 4.0, 0.0), t24(5.0), true, None).unwrap();
    let got: Vec<(String, f64)> = py_ranges(&t).into_iter().map(|(n, _, d)| (n, d)).collect();
    let expected: Vec<(String, f64)> = [("A", 5.0), ("C", 4.0), ("A", 5.0), ("B", 10.0)]
        .iter()
        .map(|&(n, d)| (n.to_string(), d))
        .collect();
    assert_eq!(got, expected);
}

// test_edit_algo.py: test_trim
#[test]
fn upstream_py_test_trim() {
    let mut t = py_track(&[10.0, 10.0]);
    trim(&mut t, 0, t24(0.0), t24(-3.0), None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 7.0), ("Gap", 0.0, 3.0), ("B", 0.0, 10.0)]));
}

// test_edit_algo.py: test_slice
#[test]
fn upstream_py_test_slice() {
    let mut t = py_track(&[10.0, 10.0]);
    slice(&mut t, t24(5.0), true).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 5.0), ("A", 5.0, 5.0), ("B", 0.0, 10.0)]));
}

// test_edit_algo.py: test_slip
#[test]
fn upstream_py_test_slip() {
    let mut t = py_track(&[10.0, 10.0]);
    slip(&mut t, 0, t24(3.0)).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 3.0, 10.0), ("B", 0.0, 10.0)]));
}

// test_edit_algo.py: test_slide
#[test]
fn upstream_py_test_slide() {
    let mut t = py_track(&[10.0, 10.0, 10.0]);
    slide(&mut t, 1, t24(2.0)).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 12.0), ("B", 0.0, 10.0), ("C", 0.0, 10.0)]));
}

// test_edit_algo.py: test_ripple
#[test]
fn upstream_py_test_ripple() {
    let mut t = py_track(&[10.0, 10.0]);
    ripple(&mut t, 0, t24(0.0), t24(-3.0)).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 7.0), ("B", 0.0, 10.0)]));
}

// test_edit_algo.py: test_roll
#[test]
fn upstream_py_test_roll() {
    let mut t = track(vec![py_clip("A", 10.0, 0.0), py_clip("B", 10.0, 5.0)]);
    roll(&mut t, 1, t24(-3.0), t24(0.0)).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 7.0), ("B", 2.0, 13.0)]));
}

// test_edit_algo.py: test_fill
#[test]
fn upstream_py_test_fill() {
    let gap_track = || {
        let mut t = py_track(&[10.0, 10.0, 10.0]);
        t.children[1] = Composable::Gap(Gap::new(t24(10.0)));
        t
    };
    let mut t = gap_track();
    fill(&mut t, py_clip("C", 4.0, 0.0), t24(12.0), ReferencePoint::Source).unwrap();
    assert_eq!(
        py_ranges(&t),
        want(&[("A", 0.0, 10.0), ("Gap", 0.0, 2.0), ("C", 0.0, 4.0), ("Gap", 6.0, 4.0), ("C", 0.0, 10.0)])
    );

    let mut t = gap_track();
    fill(&mut t, py_clip("C", 20.0, 0.0), t24(10.0), ReferencePoint::Sequence).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 10.0), ("C", 0.0, 10.0), ("C", 0.0, 10.0)]));

    // No gap at 5: upstream raises ValueError (NOT_A_GAP).
    let mut t = py_track(&[10.0, 10.0]);
    refused(fill(&mut t, py_clip("C", 4.0, 0.0), t24(5.0), ReferencePoint::Source), ErrorKind::NotAGap);
}

// test_edit_algo.py: test_remove
#[test]
fn upstream_py_test_remove() {
    let mut t = py_track(&[10.0, 10.0, 10.0]);
    remove(&mut t, t24(15.0), true, None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 10.0), ("Gap", 0.0, 10.0), ("C", 0.0, 10.0)]));

    let mut t = py_track(&[10.0, 10.0, 10.0]);
    remove(&mut t, t24(15.0), false, None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 10.0), ("C", 0.0, 10.0)]));
}

// test_edit_algo.py: test_error
#[test]
fn upstream_py_test_error() {
    // Upstream rolls a clip that is in no track and expects NotAChildError; here, a child index
    // the track does not have.
    let mut t = track(vec![]);
    refused(roll(&mut t, 0, t24(1.0), t24(0.0)), ErrorKind::NotAChild);
}

// ---------------------------------------------------------------------------------------------
// Deliberate differences from upstream, each checked.

struct Known {
    case: &'static str,
    upstream: &'static str,
    here: &'static str,
    why: &'static str,
    check: fn(),
}

/// Where this library deliberately differs from OpenTimelineIO main 8d601ce.
const KNOWN: &[Known] = &[
    Known {
        case: "nothing_to_edit",
        upstream: "slice, remove, insert and overwrite that find no item at the time or in the range, and fill that finds \
                   no gap, set an error code (NOT_AN_ITEM, NOT_A_GAP, INTERNAL_ERROR) and change nothing; a C++ caller that \
                   passes no error status sees nothing happen (test_edit_slice_1 at the end, test_edit_slice_transitions_1 at 24)",
        here: "an error of kind not_an_item or not_a_gap, the composition unchanged",
        why: "an edit that did not happen must not look like one that did",
        check: check_nothing_to_edit,
    },
    Known {
        case: "nested_time",
        upstream: "insert, slice and remove search deep: when a nested track or stack plays at the time, they get an item \
                   inside it, which is not a child, and carry on with index -1 (NOT_A_CHILD_OF set)",
        here: "an error of kind not_a_child naming the nested composition",
        why: "the edit is meant for that composition; carrying on with index -1 edits the wrong child",
        check: check_nested_time,
    },
    Known {
        case: "slide_first_item",
        upstream: "slide of the first item does nothing",
        here: "an error of kind invalid_edit",
        why: "there is no item before it to lengthen or shorten, so the slide cannot happen; it must not succeed silently",
        check: check_slide_first_item,
    },
    Known {
        case: "slide_past_previous",
        upstream: "a slide left by the previous item's duration or more does nothing (test_edit_slide -24: 'invalid. No change')",
        here: "an error of kind invalid_edit",
        why: "upstream itself calls the edit invalid; it must not succeed silently",
        check: check_slide_past_previous,
    },
    Known {
        case: "transition_neighbour",
        upstream: "slide, and roll with a delta on that side, cast the neighbour to an Item without checking; next to a \
                   transition they dereference a null pointer",
        here: "an error of kind invalid_edit naming the transition",
        why: "a transition has no source range to lengthen or shorten; guessing a behaviour would be inventing one",
        check: check_transition_neighbour,
    },
    Known {
        case: "fill_fit",
        upstream: "fill with ReferencePoint::Fit places a new bare Item (not a clip) carrying the clip's effects and a \
                   LinearTimeWarp, its duration in the track ignoring the warp (test_edit_fill_1)",
        here: "an error of kind not_implemented",
        why: "an OTIO file has no schema for a bare Item, and the result's timing does not match its warp",
        check: check_fill_fit,
    },
    Known {
        case: "negative_duration",
        upstream: "ripple, trim, fill and overwrite can set a negative duration (a ripple out past the start, a trim into \
                   a gap past its end)",
        here: "an error of kind invalid_edit, the composition unchanged",
        why: "a negative duration is an invalid range; the timeline could not be timed afterwards",
        check: check_negative_duration,
    },
    Known {
        case: "no_trimmed_range",
        upstream: "an item with no source range and no available range is taken to last 0/1 (the range is asked for \
                   without an error status)",
        here: "the error that asking for its range gives (cannot_compute_available_range)",
        why: "an empty range at rate 1 is not the item's range; edits computed from it are wrong",
        check: check_no_trimmed_range,
    },
    Known {
        case: "clone_cannot_fail",
        upstream: "the 'fails gracefully' regressions put a clip in its own metadata so that cloning fails, and expect \
                   TYPE_MISMATCH",
        here: "a value cannot hold itself and cloning cannot fail, so those edits succeed",
        why: "the failure cannot be built in Rust; the same edits on the same clips are checked to succeed",
        check: check_clone_cannot_fail,
    },
];

#[test]
fn known_differences_hold() {
    for k in KNOWN {
        assert!(!k.upstream.is_empty() && !k.here.is_empty() && !k.why.is_empty(), "{}", k.case);
        (k.check)();
    }
}

fn check_nothing_to_edit() {
    let original = py_track(&[10.0, 10.0]);
    let mut t = original.clone();
    refused(slice(&mut t, t24(20.0), true), ErrorKind::NotAnItem);
    refused(remove(&mut t, t24(25.0), true, None), ErrorKind::NotAnItem);
    refused(remove(&mut t, t24(-1.0), true, None), ErrorKind::NotAnItem);
    refused(
        fill(&mut t, py_clip("C", 4.0, 0.0), t24(25.0), ReferencePoint::Source),
        ErrorKind::NotAGap,
    );
    assert_eq!(t, original);
    // Insert at a transition it keeps: inside the track, but no item plays there.
    let mut t = track(vec![
        py_clip("A", 24.0, 0.0),
        transition("T", t24(6.0), t24(6.0)),
        py_clip("B", 24.0, 0.0),
    ]);
    let before = t.clone();
    refused(insert(&mut t, py_clip("C", 4.0, 0.0), t24(24.0), false, None), ErrorKind::NotAnItem);
    // Slice inside the transition (18 to 30), past the cut: the transition plays there, not B.
    refused(slice(&mut t, t24(26.0), true), ErrorKind::NotAnItem);
    assert_eq!(t, before);
}

fn check_nested_time() {
    let inner = track(vec![py_clip("X", 10.0, 0.0)]);
    let mut t = track(vec![py_clip("A", 10.0, 0.0), Composable::Track(inner)]);
    let before = t.clone();
    refused(slice(&mut t, t24(15.0), true), ErrorKind::NotAChild);
    refused(remove(&mut t, t24(15.0), true, None), ErrorKind::NotAChild);
    refused(insert(&mut t, py_clip("C", 4.0, 0.0), t24(15.0), true, None), ErrorKind::NotAChild);
    assert_eq!(t, before);
    // The nested track itself can be edited.
    if let Composable::Track(inner) = &mut t.children[1] {
        slice(inner, t24(5.0), true).unwrap();
        assert_eq!(inner.children.len(), 2);
    }
}

fn check_slide_first_item() {
    let mut t = py_track(&[10.0, 10.0]);
    refused(slide(&mut t, 0, t24(2.0)), ErrorKind::InvalidEdit);
    // A slide by nothing is no edit, and succeeds.
    slide(&mut t, 0, t24(0.0)).unwrap();
}

fn check_slide_past_previous() {
    let mut t = py_track(&[10.0, 10.0]);
    refused(slide(&mut t, 1, t24(-10.0)), ErrorKind::InvalidEdit);
    slide(&mut t, 1, t24(-9.0)).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 1.0), ("B", 0.0, 10.0)]));
}

fn check_transition_neighbour() {
    let make = || {
        track(vec![
            py_clip("A", 24.0, 0.0),
            transition("T", t24(6.0), t24(6.0)),
            py_clip("B", 24.0, 0.0),
            transition("U", t24(6.0), t24(6.0)),
            py_clip("C", 24.0, 0.0),
        ])
    };
    let mut t = make();
    refused(slide(&mut t, 2, t24(2.0)), ErrorKind::InvalidEdit);
    refused(roll(&mut t, 2, t24(2.0), t24(0.0)), ErrorKind::InvalidEdit);
    refused(roll(&mut t, 2, t24(0.0), t24(2.0)), ErrorKind::InvalidEdit);
    assert_eq!(t, make());
    // A roll that changes neither side touches neither transition.
    roll(&mut t, 2, t24(0.0), t24(0.0)).unwrap();
    assert_eq!(t, make());
}

fn check_fill_fit() {
    let mut t = track(vec![gap("", r24(0.0, 10.0))]);
    refused(
        fill(&mut t, py_clip("C", 20.0, 0.0), t24(0.0), ReferencePoint::Fit),
        ErrorKind::NotImplemented,
    );
    assert_eq!(t, track(vec![gap("", r24(0.0, 10.0))]));
}

fn check_negative_duration() {
    let original = py_track(&[10.0, 10.0]);
    let mut t = original.clone();
    refused(ripple(&mut t, 0, t24(0.0), t24(-12.0)), ErrorKind::InvalidEdit);
    // A trim of the end past the gap after it.
    let mut g = track(vec![py_clip("A", 10.0, 0.0), gap("", r24(0.0, 5.0)), py_clip("B", 10.0, 0.0)]);
    let before = g.clone();
    refused(trim(&mut g, 0, t24(0.0), t24(8.0), None), ErrorKind::InvalidEdit);
    assert_eq!(g, before);
    assert_eq!(t, original);
    // A trim whose start passes its end, after it has put in fills either side: nothing kept.
    let mut t = py_track(&[10.0, 10.0, 10.0]);
    refused(trim(&mut t, 1, t24(30.0), t24(-5.0), None), ErrorKind::InvalidEdit);
    assert_eq!(t, py_track(&[10.0, 10.0, 10.0]));
}

fn check_no_trimmed_range() {
    let bare = Composable::Clip(Clip::new("bare", MediaReference::missing(), None));
    let mut t = track(vec![py_clip("A", 10.0, 0.0), bare]);
    let before = t.clone();
    refused(slip(&mut t, 1, t24(1.0)), ErrorKind::CannotComputeAvailableRange);
    refused(ripple(&mut t, 1, t24(1.0), t24(0.0)), ErrorKind::CannotComputeAvailableRange);
    assert_eq!(t, before);
}

fn check_clone_cannot_fail() {
    upstream_regression_slice_fails_gracefully();
    upstream_regression_overwrite_fails_gracefully();
    upstream_regression_insert_fails_gracefully();
    upstream_regression_fill_fails_gracefully();
}

// ---------------------------------------------------------------------------------------------
// Ours: documented behaviour, no upstream reference.

#[test]
fn ours_overwrite_across_a_transition() {
    let make = || {
        track(vec![
            py_clip("A", 24.0, 0.0),
            transition("T", t24(6.0), t24(6.0)),
            py_clip("B", 24.0, 0.0),
        ])
    };
    // The transition (18 to 30) meets the range: removed.
    let mut t = make();
    overwrite(&mut t, py_clip("C", 8.0, 0.0), r24(20.0, 8.0), true, None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 20.0), ("C", 0.0, 8.0), ("B", 4.0, 20.0)]));
    assert_eq!(t.duration().unwrap(), t24(48.0));
    // Kept: it stays where it was in the list, after the new item.
    let mut t = make();
    overwrite(&mut t, py_clip("C", 8.0, 0.0), r24(20.0, 8.0), false, None).unwrap();
    assert_eq!(names(&t), vec!["A", "C", "T", "B"]);
}

#[test]
fn ours_insert_at_a_transition() {
    let mut t = track(vec![
        py_clip("A", 24.0, 0.0),
        transition("T", t24(6.0), t24(6.0)),
        py_clip("B", 24.0, 0.0),
    ]);
    insert(&mut t, py_clip("C", 4.0, 0.0), t24(24.0), true, None).unwrap();
    assert_eq!(names(&t), vec!["A", "C", "B"]);
}

#[test]
fn ours_slice_keeping_a_transition_is_refused() {
    let mut t = track(vec![
        py_clip("A", 24.0, 0.0),
        transition("T", t24(6.0), t24(6.0)),
        py_clip("B", 24.0, 0.0),
    ]);
    let before = t.clone();
    refused(slice(&mut t, t24(22.0), false), ErrorKind::CannotTrimTransition);
    assert_eq!(t, before);
    // Away from the transition, keeping it is fine.
    slice(&mut t, t24(10.0), false).unwrap();
    assert_eq!(names(&t), vec!["A", "A", "T", "B"]);
}

#[test]
fn ours_edits_at_either_end() {
    // Overwrite starting exactly at the end: appended, no gap.
    let mut t = py_track(&[10.0]);
    overwrite(&mut t, py_clip("C", 4.0, 0.0), r24(10.0, 4.0), true, None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 10.0), ("C", 0.0, 4.0)]));
    // Overwrite from the start.
    let mut t = py_track(&[10.0]);
    overwrite(&mut t, py_clip("C", 4.0, 0.0), r24(0.0, 4.0), true, None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("C", 0.0, 4.0), ("A", 4.0, 6.0)]));
    // Insert past the end, with a fill template for the hole (placed as it is).
    let mut t = py_track(&[10.0]);
    insert(&mut t, py_clip("C", 4.0, 0.0), t24(15.0), true, Some(py_clip("F", 99.0, 0.0))).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 0.0, 10.0), ("F", 0.0, 99.0), ("C", 0.0, 4.0)]));
    // Remove the first and the last without filling.
    let mut t = py_track(&[10.0, 10.0, 10.0]);
    remove(&mut t, t24(0.0), false, None).unwrap();
    remove(&mut t, t24(19.0), false, None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("B", 0.0, 10.0)]));
    // Trim the first item's start: it moves freely, no fill.
    let mut t = py_track(&[10.0, 10.0]);
    trim(&mut t, 0, t24(2.0), t24(0.0), None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 2.0, 8.0), ("B", 0.0, 10.0)]));
    // A later end for the last item is ignored, as one pushing into a clip is.
    trim(&mut t, 1, t24(0.0), t24(5.0), None).unwrap();
    assert_eq!(py_ranges(&t), want(&[("A", 2.0, 8.0), ("B", 0.0, 10.0)]));
}

#[test]
fn ours_trim_fill_template_used_once() {
    // The template fills the first hole (the end); a gap fills the second (the start).
    let mut t = py_track(&[10.0, 20.0, 10.0]);
    trim(&mut t, 1, t24(3.0), t24(-5.0), Some(py_clip("F", 5.0, 0.0))).unwrap();
    assert_eq!(
        py_ranges(&t),
        want(&[("A", 0.0, 10.0), ("Gap", 0.0, 3.0), ("B", 3.0, 12.0), ("F", 0.0, 5.0), ("C", 0.0, 10.0)])
    );
    assert_eq!(t.duration().unwrap(), t24(40.0));
}

#[test]
fn ours_mixed_rates() {
    // A 30 fps clip into a 24 fps one: it splits at the 24 fps frame, the second half in 24 fps.
    let mut t = track(vec![clip("A", r24(0.0, 48.0))]);
    insert(&mut t, clip("C", tr(0.0, 30.0, 30.0)), t24(12.0), true, None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 12.0), tr(0.0, 30.0, 30.0), r24(12.0, 36.0)]);
    assert_eq!(t.duration().unwrap(), t24(72.0));
    // Remove the 30 fps clip at a 30 fps time.
    remove(&mut t, rt(16.0, 30.0), true, None).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 12.0), tr(0.0, 30.0, 30.0), r24(12.0, 36.0)]);
    assert!(matches!(t.children[1], Composable::Gap(_)));
}

#[test]
fn ours_clamps_to_available_media() {
    // Slip clamps at the media's end; ripple's later end clamps to the media's duration.
    let media = r24(0.0, 30.0);
    let mut t = track(vec![clip_with_media("A", media, r24(10.0, 10.0)), py_clip("B", 10.0, 0.0)]);
    slip(&mut t, 0, t24(50.0)).unwrap();
    assert_eq!(clip_ranges(&t)[0], r24(20.0, 10.0));
    ripple(&mut t, 0, t24(0.0), t24(100.0)).unwrap();
    assert_eq!(clip_ranges(&t)[0], r24(20.0, 30.0));
    // Roll's earlier start clamps to the media's start.
    let mut t = track(vec![py_clip("A", 10.0, 0.0), clip_with_media("B", r24(3.0, 30.0), r24(5.0, 10.0))]);
    roll(&mut t, 1, t24(-4.0), t24(0.0)).unwrap();
    assert_eq!(clip_ranges(&t), vec![r24(0.0, 6.0), r24(3.0, 12.0)]);
}

#[test]
fn ours_refusals() {
    let original = py_track(&[10.0, 10.0]);
    let mut t = original.clone();
    // A child index the track does not have.
    refused(slip(&mut t, 2, t24(1.0)), ErrorKind::NotAChild);
    refused(trim(&mut t, 7, t24(1.0), t24(0.0), None), ErrorKind::NotAChild);
    // A transition to place, or as a fill template.
    let tr_ = transition("T", t24(1.0), t24(1.0));
    refused(overwrite(&mut t, tr_.clone(), r24(0.0, 2.0), true, None), ErrorKind::NotAnItem);
    refused(insert(&mut t, tr_.clone(), t24(0.0), true, None), ErrorKind::NotAnItem);
    refused(remove(&mut t, t24(0.0), true, Some(tr_.clone())), ErrorKind::NotAnItem);
    refused(fill(&mut t, tr_, t24(0.0), ReferencePoint::Source), ErrorKind::NotAnItem);
    assert_eq!(t, original);
    // A transition's index.
    let mut t = track(vec![
        py_clip("A", 24.0, 0.0),
        transition("T", t24(6.0), t24(6.0)),
        py_clip("B", 24.0, 0.0),
    ]);
    refused(ripple(&mut t, 1, t24(1.0), t24(0.0)), ErrorKind::NotAnItem);
}

#[test]
fn ours_stack_and_timeline() {
    // Edits work on a stack: remove the longer of two layered clips.
    let mut s = Stack::new("layers");
    s.children = vec![py_clip("A", 10.0, 0.0), py_clip("B", 20.0, 0.0)];
    remove(&mut s, t24(15.0), true, None).unwrap();
    assert_eq!(s.children[1].schema_name(), "Gap");
    assert_eq!(s.children[1].trimmed_range().unwrap(), r24(0.0, 20.0));

    // A timeline read from a file, edited through its track, written and read back.
    let text = r#"{"OTIO_SCHEMA": "Timeline.1", "name": "cut", "tracks": {"OTIO_SCHEMA": "Stack.1",
      "children": [{"OTIO_SCHEMA": "Track.1", "kind": "Video", "children": [
        {"OTIO_SCHEMA": "Clip.2", "name": "a", "active_media_reference_key": "DEFAULT_MEDIA",
         "media_references": {"DEFAULT_MEDIA": {"OTIO_SCHEMA": "MissingReference.1"}},
         "source_range": {"OTIO_SCHEMA": "TimeRange.1",
           "start_time": {"OTIO_SCHEMA": "RationalTime.1", "value": 100, "rate": 24},
           "duration": {"OTIO_SCHEMA": "RationalTime.1", "value": 48, "rate": 24}}}]}]}}"#;
    let mut tl = timeline_from_json_str(text).unwrap();
    let Composable::Track(v1) = &mut tl.tracks.children[0] else {
        panic!("a track")
    };
    insert(v1, py_clip("C", 12.0, 0.0), t24(24.0), true, None).unwrap();
    assert_eq!(tl.duration().unwrap(), t24(60.0));
    let written = to_json_string(&Object::Timeline(Box::new(tl.clone())), &WriteOptions::default());
    let back = timeline_from_json_str(&written).unwrap();
    assert_eq!(back, tl);
    assert_eq!(back.tracks.children[0].as_track().unwrap().children.len(), 3);
}
