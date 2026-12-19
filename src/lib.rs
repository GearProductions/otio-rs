//! OpenTimelineIO in pure Rust.
//!
//! Read, query, change and write `.otio` timelines with no Python or C++. The time arithmetic,
//! the timing of tracks and stacks and the JSON written are those of OpenTimelineIO 0.18.1: a file
//! read and written again comes out as OpenTimelineIO writes it, and the same questions get the
//! same answers. This is an independent implementation, not affiliated with the OpenTimelineIO
//! project.
//!
//! ```
//! use otio::{Composition, RationalTime};
//!
//! let text = r#"{"OTIO_SCHEMA": "Timeline.1", "name": "cut", "tracks": {"OTIO_SCHEMA": "Stack.1",
//!   "children": [{"OTIO_SCHEMA": "Track.1", "kind": "Video", "children": [
//!     {"OTIO_SCHEMA": "Clip.2", "name": "a", "active_media_reference_key": "DEFAULT_MEDIA",
//!      "media_references": {"DEFAULT_MEDIA": {"OTIO_SCHEMA": "MissingReference.1"}},
//!      "source_range": {"OTIO_SCHEMA": "TimeRange.1",
//!        "start_time": {"OTIO_SCHEMA": "RationalTime.1", "value": 100, "rate": 24},
//!        "duration": {"OTIO_SCHEMA": "RationalTime.1", "value": 48, "rate": 24}}}]}]}}"#;
//! let timeline = otio::timeline_from_json_str(text).unwrap();
//! assert_eq!(timeline.duration().unwrap().value(), 48.0);
//! // The clip playing at frame 10 of the cut, and the frame of its media shown there.
//! let path = timeline.tracks.child_at_time(RationalTime::new(10.0, 24.0), false).unwrap();
//! assert_eq!(path, vec![0, 0]);
//! let source = otio::transformed_time(&timeline.tracks, &[], &path, RationalTime::new(10.0, 24.0)).unwrap();
//! assert_eq!(source.value(), 110.0);
//! ```

// Comparisons are written as OpenTimelineIO writes them (`!(a < b)` is not `a >= b` for NaN).
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod compose;
pub mod edit;
pub mod error;
pub mod schema;
pub mod serial;
pub mod time;
pub mod value;

pub use compose::{
    Composition, Node, flatten_stack, flatten_tracks, range_in_parent, range_of_child, resolve, timeline_trimmed_to_range, track_trimmed_to_range,
    transformed_time, transformed_time_range, trimmed_range_in_parent, trimmed_range_of_child, visible_range,
};
pub use edit::{CompositionMut, ReferencePoint, fill, insert, overwrite, remove, ripple, roll, slice, slide, slip, trim};
pub use error::{Error, ErrorKind, Result};
pub use schema::*;
pub use serial::{WriteOptions, from_json_file, from_json_str, timeline_from_json_str, to_json_file, to_json_string};
pub use time::{DEFAULT_EPSILON_S, DropFrame, RationalTime, TimeRange, TimeTransform};
pub use value::{Dict, Value};

/// The OpenTimelineIO release whose behaviour this library follows.
pub const OTIO_REFERENCE_VERSION: &str = "0.18.1";
