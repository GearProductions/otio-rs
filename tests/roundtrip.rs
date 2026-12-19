//! What this library does beyond OpenTimelineIO 0.18.1's answers: newer schemas, building and
//! changing documents in code, refusals.

use otio::*;

fn rt(v: f64) -> RationalTime {
    RationalTime::new(v, 24.0)
}

#[test]
fn marker3_from_otio_main_is_written_as_marker2() {
    let text = r#"{"OTIO_SCHEMA": "Marker.3", "name": "m", "comment": "c",
        "color": {"OTIO_SCHEMA": "Color.1", "r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0, "name": "red"},
        "marked_range": {"OTIO_SCHEMA": "TimeRange.1",
            "start_time": {"OTIO_SCHEMA": "RationalTime.1", "value": 1, "rate": 24},
            "duration": {"OTIO_SCHEMA": "RationalTime.1", "value": 0, "rate": 24}}}"#;
    let obj = from_json_str(text).unwrap();
    let Object::Marker(m) = &obj else { panic!("{obj:?}") };
    assert!(matches!(&m.color, MarkerColor::Color(c) if c.r == 1.0 && c.name == "red"));
    let out = to_json_string(
        &obj,
        &WriteOptions {
            indent: 0,
            ..Default::default()
        },
    );
    // OTIO's downgrade: the colour by name in upper case, every key sorted.
    assert!(
        out.starts_with(r#"{"OTIO_SCHEMA":"Marker.2","color":"RED","comment":"c","marked_range":"#),
        "{out}"
    );
}

#[test]
fn built_in_code_reads_back_the_same() {
    let mut tl = Timeline::new("cut");
    tl.global_start_time = Some(rt(86400.0));
    let mut v1 = Track::new("V1", track_kind::VIDEO);
    let mut clip = Clip::new(
        "a",
        MediaReference::external("file:///a.mov", Some(TimeRange::from_frames(0.0, 100.0, 24.0))),
        Some(TimeRange::from_frames(10.0, 20.0, 24.0)),
    );
    clip.item.metadata.insert(
        "gear".into(),
        Value::Object(Dict::from([
            ("graph".to_string(), Value::from("a.adam")),
            ("graph_start".to_string(), Value::from(60)),
        ])),
    );
    clip.item.markers.push(Marker::new("note", TimeRange::from_frames(12.0, 0.0, 24.0)));
    clip.item.effects.push(Effect::linear_time_warp(2.0));
    v1.children.push(Composable::Clip(clip));
    v1.children
        .push(Composable::Transition(Transition::new("SMPTE_Dissolve", rt(2.0), rt(3.0))));
    v1.children.push(Composable::Gap(Gap::new(rt(5.0))));
    tl.tracks.children.push(Composable::Track(v1));
    let obj = Object::Timeline(Box::new(tl));
    let text = to_json_string(&obj, &WriteOptions::default());
    let back = from_json_str(&text).unwrap();
    assert_eq!(back, obj);
    assert_eq!(to_json_string(&back, &WriteOptions::default()), text);
    assert_eq!(back.as_timeline().unwrap().duration().unwrap().value(), 25.0);
}

#[test]
fn refusals_name_what_is_wrong() {
    let missing_kind = r#"{"OTIO_SCHEMA": "Track.1", "children": []}"#;
    let e = from_json_str(missing_kind).unwrap_err();
    assert_eq!(e.kind, ErrorKind::KeyNotFound);
    assert!(e.message.contains("'kind'"), "{e}");

    let too_new = r#"{"OTIO_SCHEMA": "Clip.9", "name": "x"}"#;
    assert_eq!(from_json_str(too_new).unwrap_err().kind, ErrorKind::UnsupportedSchemaVersion);

    let bad_type = r#"{"OTIO_SCHEMA": "Gap.1", "enabled": "yes"}"#;
    assert_eq!(from_json_str(bad_type).unwrap_err().kind, ErrorKind::TypeMismatch);

    // An unknown child is kept, but the track's timing is refused, naming it.
    let unknown_child = r#"{"OTIO_SCHEMA": "Track.1", "kind": "Video", "children": [{"OTIO_SCHEMA": "Wibble.2", "name": "w"}]}"#;
    let Object::Composable(Composable::Track(t)) = from_json_str(unknown_child).unwrap() else {
        panic!()
    };
    let e = t.range_of_all_children().unwrap_err();
    assert_eq!(e.kind, ErrorKind::UnknownSchema);
    assert!(e.message.contains("Wibble.2"), "{e}");
    let again = to_json_string(
        &Object::Composable(Composable::Track(t)),
        &WriteOptions {
            indent: 0,
            ..Default::default()
        },
    );
    assert!(again.contains(r#"{"OTIO_SCHEMA":"Wibble.2","name":"w"}"#), "{again}");
}
