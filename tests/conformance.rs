//! The answers of OpenTimelineIO 0.18.1 for every fixture (made by `scripts/make_fixtures.py`):
//! the text written back, and the timing of every item.

use std::path::{Path, PathBuf};

use otio::value::{self, Value};
use otio::*;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures")
}

fn load(path: &Path) -> Value {
    value::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn time_of(v: &Value) -> Option<RationalTime> {
    let a = v.as_array()?;
    Some(RationalTime::new(a[0].as_f64()?, a[1].as_f64()?))
}

fn range_of(v: &Value) -> Option<TimeRange> {
    let a = v.as_array()?;
    Some(TimeRange::new(time_of(&a[0])?, time_of(&a[1])?))
}

fn path_of(v: &Value) -> Vec<usize> {
    v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap() as usize).collect()
}

fn same_time(got: RationalTime, want: RationalTime) -> bool {
    got.strictly_equal(want)
}

fn same_range(got: Option<TimeRange>, want: Option<TimeRange>) -> bool {
    match (got, want) {
        (None, None) => true,
        (Some(g), Some(w)) => same_time(g.start_time(), w.start_time()) && same_time(g.duration(), w.duration()),
        _ => false,
    }
}

/// Checks a `{"ok": …}` / `{"error": …}` answer against a result.
struct Check {
    failures: Vec<String>,
}

impl Check {
    fn answer<T: std::fmt::Debug>(&mut self, what: String, want: &Value, got: Result<T>, same: impl Fn(&T, &Value) -> bool) {
        let d = want.as_object().unwrap();
        match (d.get("ok"), got) {
            (Some(w), Ok(g)) => {
                if !same(&g, w) {
                    self.failures.push(format!("{what}: got {g:?}, OTIO {w:?}"));
                }
            }
            (None, Err(_)) => {}
            (Some(w), Err(e)) => self.failures.push(format!("{what}: refused ({e}), OTIO {w:?}")),
            (None, Ok(g)) => self.failures.push(format!("{what}: got {g:?}, OTIO refused ({:?})", d.get("error"))),
        }
    }
}

fn summary(track: &Track) -> Vec<(String, String, Option<TimeRange>)> {
    track
        .children
        .iter()
        .map(|c| {
            let r = if matches!(c, Composable::Transition(_)) {
                None
            } else {
                c.trimmed_range().ok()
            };
            (c.schema_name().to_string(), c.name().to_string(), r)
        })
        .collect()
}

#[allow(clippy::ptr_arg)]
fn same_summary(got: &Vec<(String, String, Option<TimeRange>)>, want: &Value) -> bool {
    let w = want.as_array().unwrap();
    got.len() == w.len()
        && got.iter().zip(w).all(|(g, w)| {
            let w = w.as_array().unwrap();
            g.0 == w[0].as_str().unwrap() && g.1 == w[1].as_str().unwrap() && same_range(g.2, range_of(&w[2]))
        })
}

fn check_timeline(tl: &Timeline, ans: &Value, c: &mut Check) {
    let ans = ans.as_object().unwrap();
    let root = &tl.tracks;
    c.answer("duration".into(), &ans["duration"], tl.duration(), |g, w| {
        same_time(*g, time_of(w).unwrap())
    });
    for item in ans["items"].as_array().unwrap() {
        let item = item.as_object().unwrap();
        let path = path_of(&item["path"]);
        let node = resolve(root, &path).unwrap().composable().unwrap();
        assert_eq!(node.schema_name(), item["schema"].as_str().unwrap(), "{path:?}");
        let at = |k: &str| format!("{path:?} {k}");
        c.answer(at("range_in_parent"), &item["range_in_parent"], range_in_parent(root, &path), |g, w| {
            same_range(Some(*g), range_of(w))
        });
        c.answer(
            at("trimmed_range_in_parent"),
            &item["trimmed_range_in_parent"],
            trimmed_range_in_parent(root, &path),
            |g, w| same_range(*g, range_of(w)),
        );
        c.answer(at("duration"), &item["duration"], node.duration(), |g, w| {
            same_time(*g, time_of(w).unwrap())
        });
        if let Some(w) = item.get("trimmed_range") {
            c.answer(at("trimmed_range"), w, node.trimmed_range(), |g, w| same_range(Some(*g), range_of(w)));
            c.answer(at("visible_range"), &item["visible_range"], visible_range(root, &path), |g, w| {
                same_range(Some(*g), range_of(w))
            });
            c.answer(at("available_range"), &item["available_range"], node.available_range(), |g, w| {
                same_range(Some(*g), range_of(w))
            });
        }
    }
    let Some(cats) = ans.get("child_at_time") else { return };
    for q in cats.as_array().unwrap() {
        let q = q.as_object().unwrap();
        let t = RationalTime::new(q["frame"].as_f64().unwrap(), q["rate"].as_f64().unwrap());
        let shallow = q["shallow"].as_bool().unwrap();
        c.answer(
            format!("child_at_time {t:?} shallow {shallow}"),
            &q["result"],
            root.child_at_time(t, shallow),
            |g, w| {
                if w.is_null() { g.is_empty() } else { *g == path_of(w) }
            },
        );
    }
    let paths = |w: &Value| w.as_array().unwrap().iter().map(path_of).collect::<Vec<_>>();
    c.answer("find_clips".into(), &ans["find_clips"], root.find_clips(None, false), |g, w| {
        *g == paths(w)
    });
    let fr = ans["find_clips_range"].as_object().unwrap();
    let span = range_of(&fr["range"]).unwrap();
    c.answer(
        format!("find_clips in {span:?}"),
        &fr["result"],
        root.find_clips(Some(span), false),
        |g, w| *g == paths(w),
    );
    for q in ans["transformed_time"].as_array().unwrap() {
        let q = q.as_object().unwrap();
        if let Some(to) = q.get("to") {
            let to = path_of(to);
            let t = RationalTime::new(q["frame"].as_f64().unwrap(), q["rate"].as_f64().unwrap());
            c.answer(
                format!("transformed_time {t:?} to {to:?}"),
                &q["result"],
                transformed_time(root, &[], &to, t),
                |g, w| same_time(*g, time_of(w).unwrap()),
            );
        } else {
            let from = path_of(&q["from"]);
            let t = RationalTime::new(q["value"].as_f64().unwrap(), q["rate"].as_f64().unwrap());
            c.answer(
                format!("transformed_time {t:?} from {from:?}"),
                &q["result"],
                transformed_time(root, &from, &[], t),
                |g, w| same_time(*g, time_of(w).unwrap()),
            );
        }
    }
    c.answer("flatten".into(), &ans["flatten"], flatten_stack(root).map(|t| summary(&t)), same_summary);
    for q in ans["trimmed"].as_array().unwrap() {
        let q = q.as_object().unwrap();
        let k = q["track"].as_i64().unwrap() as usize;
        let span = range_of(&q["range"]).unwrap();
        let track = root.children[k].as_track().unwrap();
        c.answer(
            format!("track {k} trimmed to {span:?}"),
            &q["result"],
            track_trimmed_to_range(track, span).map(|t| summary(&t)),
            same_summary,
        );
    }
}

#[test]
fn every_fixture_reads_writes_and_times_as_otio() {
    let mut c = Check { failures: Vec::new() };
    let mut count = 0;
    for entry in std::fs::read_dir(fixtures().join("expected")).unwrap() {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let Some((dir, name)) = stem.split_once("__") else { continue };
        count += 1;
        let input = std::fs::read_to_string(fixtures().join(dir).join(format!("{name}.otio"))).unwrap();
        let want = load(&path);
        let want = want.as_object().unwrap();
        let read = from_json_str(&input);
        if want.contains_key("read") {
            if read.is_ok() {
                c.failures.push(format!("{stem}: read, OTIO refused it"));
            }
            continue;
        }
        let obj = match read {
            Ok(o) => o,
            Err(e) => {
                c.failures.push(format!("{stem}: refused ({e})"));
                continue;
            }
        };
        let compact = WriteOptions {
            indent: 0,
            ..WriteOptions::default()
        };
        let clip1 = WriteOptions::for_release("0.14.0").unwrap();
        for (key, opts) in [
            ("written", WriteOptions::default()),
            ("written_compact", compact),
            ("written_clip1", clip1),
        ] {
            if want.contains_key("written_skipped") {
                break;
            }
            let got = to_json_string(&obj, &opts);
            let w = want[key].as_str().unwrap();
            if got != w && LONG_DECIMALS.contains(&stem.as_str()) && same_but_last_digits(&got, w) {
                c.failures.push(format!("{stem} {key}: the same but for long decimals"));
            } else if got != w {
                let at = got.bytes().zip(w.bytes()).position(|(a, b)| a != b).unwrap_or(got.len().min(w.len()));
                let lo = at.saturating_sub(120);
                c.failures.push(format!(
                    "{stem} {key}: differs at byte {at}\n--- ours\n{}\n--- OTIO\n{}",
                    &got[lo..(at + 120).min(got.len())],
                    &w[lo..(at + 120).min(w.len())]
                ));
            }
        }
        if let (Some(ans), Object::Timeline(tl)) = (want.get("answers"), &obj) {
            let before = c.failures.len();
            check_timeline(tl, ans, &mut c);
            for f in c.failures[before..].iter_mut() {
                *f = format!("{stem}: {f}");
            }
        }
    }
    assert!(count >= 15, "only {count} fixtures");
    // The known differences, each still there.
    for (stem, start, why) in KNOWN {
        let before = c.failures.len();
        c.failures.retain(|f| !(f.starts_with(&stem.to_string()) && f.contains(start)));
        assert!(
            c.failures.len() < before,
            "known difference gone, remove it from KNOWN: {stem} {start} ({why})"
        );
    }
    assert!(
        c.failures.is_empty(),
        "{} differences from OTIO:\n{}",
        c.failures.len(),
        c.failures.join("\n")
    );
}

/// Where this library deliberately answers differently from OpenTimelineIO 0.18.1.
const KNOWN: &[(&str, &str, &str)] = &[
    (
        "upstream__effects",
        "the same but for long decimals",
        "OTIO's JSON reader is not exact: it reads 1.1899998188018799 one unit in the last place off and \
         writes 1.18999981880188. This library reads and writes the number unchanged.",
    ),
    (
        "upstream__big_int",
        "the same but for long decimals",
        "Integers too long for 64 bits: OTIO reads 2^127 as 1.7014118346046935e38; it is \
         1.7014118346046923e38, which this library writes.",
    ),
    (
        "upstream__nested_example",
        "find_clips in",
        "OTIO's find_clips moves the search range into each nested composition and keeps the moved range \
         for the next sibling, so later nested tracks are searched at the wrong time. This library moves it \
         for each child alone.",
    ),
];

/// Fixtures with decimals OTIO reads inexactly.
const LONG_DECIMALS: &[&str] = &["upstream__effects", "upstream__big_int"];

/// The same text but for numbers within a few units in the last place.
fn same_but_last_digits(a: &str, b: &str) -> bool {
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()) || (x - y).abs() <= 4.0 * f64::EPSILON * x.abs().max(y.abs()),
            (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
            (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().zip(y).all(|((k, x), (l, y))| k == l && same(x, y)),
            (x, y) => x == y,
        }
    }
    a.lines().count() == b.lines().count() && same(&value::parse(a).unwrap(), &value::parse(b).unwrap())
}

#[test]
fn time_as_otio() {
    let want = load(&fixtures().join("expected").join("time.json"));
    let want = want.as_object().unwrap();
    let mut c = Check { failures: Vec::new() };
    for q in want["nearest"].as_array().unwrap() {
        let q = q.as_array().unwrap();
        let rate = q[0].as_f64().unwrap();
        assert_eq!(RationalTime::nearest_smpte_timecode_rate(rate), q[1].as_f64().unwrap(), "{rate}");
        assert_eq!(RationalTime::is_smpte_timecode_rate(rate), q[2].as_bool().unwrap(), "{rate}");
    }
    for q in want["to_timecode"].as_array().unwrap() {
        let q = q.as_object().unwrap();
        let t = RationalTime::new(q["value"].as_f64().unwrap(), q["rate"].as_f64().unwrap());
        let drop = match q["drop"].as_i64().unwrap() {
            -1 => DropFrame::InferFromRate,
            0 => DropFrame::ForceNo,
            _ => DropFrame::ForceYes,
        };
        c.answer(
            format!("to_timecode {t:?} {drop:?}"),
            &q["result"],
            t.to_timecode(t.rate(), drop),
            |g, w| g == w.as_str().unwrap(),
        );
    }
    for q in want["to_time_string"].as_array().unwrap() {
        let q = q.as_object().unwrap();
        let t = RationalTime::new(q["value"].as_f64().unwrap(), q["rate"].as_f64().unwrap());
        let got = t.to_time_string();
        if got != q["result"].as_str().unwrap() {
            c.failures
                .push(format!("to_time_string {t:?}: {got} , OTIO {}", q["result"].as_str().unwrap()));
        }
    }
    for q in want["from_timecode"].as_array().unwrap() {
        let q = q.as_object().unwrap();
        let tc = q["timecode"].as_str().unwrap();
        let rate = q["rate"].as_f64().unwrap();
        c.answer(
            format!("from_timecode {tc} {rate}"),
            &q["result"],
            RationalTime::from_timecode(tc, rate),
            |g, w| same_time(*g, time_of(w).unwrap()),
        );
    }
    for q in want["from_time_string"].as_array().unwrap() {
        let q = q.as_object().unwrap();
        let ts = q["text"].as_str().unwrap();
        let rate = q["rate"].as_f64().unwrap();
        c.answer(
            format!("from_time_string {ts} {rate}"),
            &q["result"],
            RationalTime::from_time_string(ts, rate),
            |g, w| {
                let w = time_of(w).unwrap();
                g.rate() == w.rate() && (g.value() - w.value()).abs() <= 1e-9 * w.value().abs().max(1.0)
            },
        );
    }
    assert!(
        c.failures.is_empty(),
        "{} differences from OTIO:\n{}",
        c.failures.len(),
        c.failures.join("\n")
    );
}
