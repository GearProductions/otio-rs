# otio-rs

[OpenTimelineIO](https://opentimeline.io) in pure Rust: read, query, change and write `.otio`
timelines with no Python and no C++. The crate is `otio`; it has no dependencies.

This is an independent implementation, not affiliated with the OpenTimelineIO project or the
Academy Software Foundation. It follows **OpenTimelineIO 0.18.1**: the same file read and written
again comes out as OpenTimelineIO writes it, byte for byte, and the same timing questions get the
same answers. Tests check this against answers OpenTimelineIO itself gave (below).

```toml
[dependencies]
otio = { git = "https://github.com/GearProductions/otio-rs", tag = "v0.1.0" }
```

```rust
use otio::{Composition, RationalTime};

let timeline = otio::timeline_from_json_str(&std::fs::read_to_string("cut.otio")?)?;
let frame = RationalTime::new(247.0, 24.0);
// What plays at frame 247 of the cut, and which frame of its media.
let path = timeline.tracks.child_at_time(frame, false)?;
let clip = timeline.get(&path).unwrap();
let source = otio::transformed_time(&timeline.tracks, &[], &path, frame)?;
println!("{} frame {}", clip.name(), source.value());
```

## What it does

- **Time** (`time`): `RationalTime`, `TimeRange`, `TimeTransform`; arithmetic across rates; SMPTE
  timecode in and out, drop frame included; time strings.
- **Documents** (`schema`, `serial`): Timeline, Stack, Track, Clip (several media references),
  Gap, Transition, Marker, Effect, LinearTimeWarp, FreezeFrame, the four media references,
  SerializableCollection, Color, Box2d. Every schema version 0.18.1 reads (`Clip.1`, `Marker.1`,
  `Filler`, `Sequence` are upgraded), and `Marker.3` from OpenTimelineIO's main branch. Metadata
  and fields this library does not know are kept and written back where OTIO puts them; objects
  of an unknown schema are kept whole. `WriteOptions::for_release("0.14.0")` writes `Clip.1` for
  older readers.
- **Timing** (`compose`): each child's range in its track or stack (trimmed or not), visible
  ranges under transitions, a time mapped from any item to any other, what plays at a time, the
  clips in a range, a track or timeline trimmed to a range, a stack flattened to one track.
  Items are addressed by a path of child indices from the timeline's `tracks` stack.
- **Errors** carry a kind with a stable code (`key_not_found`, `unknown_schema` …) and a message
  that names the object and field.

Not yet: OTIO's editing algorithms (overwrite, insert, slip, slide, ripple, roll), the CMX 3600
EDL adapter, `.otioz` and `.otiod` bundles. Each is planned as its own change.

## Checked against OpenTimelineIO

`tests/fixtures/upstream` holds OpenTimelineIO's own sample timelines; `tests/fixtures/extra` adds
old schemas, unknown fields and schemas, NaN, layered tracks, transitions, nested stacks, time
warps, image sequences and mixed rates. `scripts/make_fixtures.py` asked OpenTimelineIO 0.18.1
for the text it writes (indented, compact, as `Clip.1`) and for the timing of every item, and
committed the answers to `tests/fixtures/expected`. `cargo test` compares; it needs no Python.

To add a fixture: put the `.otio` in `tests/fixtures/extra`, then run the script once with
OpenTimelineIO 0.18.1 (`pip install opentimelineio==0.18.1`), and commit what it writes.

Where this library deliberately answers differently, the test lists the case and why (`KNOWN`
in `tests/conformance.rs`):

- **Exact numbers.** OTIO's JSON reader is fast but not exact: a long decimal such as
  `1.1899998188018799`, or an integer above 64 bits, comes back a few units in the last place
  off. This library reads and writes numbers exactly. An integer above `i64::MAX` is kept as an
  unsigned integer (OTIO wraps it to a different number).
- **`find_clips` in a range inside nested compositions.** OTIO moves the search range into the
  first nested composition and keeps the moved range for the next one. Here each is searched at
  its own time.
- **More is read.** `Marker.3`, unknown effect and media reference schemas, and the `Inf` token
  are read; OTIO 0.18.1 refuses them. A marker read as `Marker.3` is written as `Marker.2`, as
  OTIO's downgrade does.

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE): the timing rules and test samples come
from OpenTimelineIO, under the same licence.
