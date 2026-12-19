//! The objects of an OTIO document.
//!
//! Each object keeps its `metadata` and any fields this library does not know (`extra`), so a
//! file read and written again keeps everything another application put in it. Objects of an
//! unknown schema are kept whole as [`Unknown`].

use std::collections::BTreeMap;

use crate::time::{RationalTime, TimeRange};
use crate::value::Dict;

/// The key of a clip's media reference when it has only one.
pub const DEFAULT_MEDIA_KEY: &str = "DEFAULT_MEDIA";

/// An object of a schema this library does not model, kept as read.
#[derive(Clone, Debug, PartialEq)]
pub struct Unknown {
    /// `Name.version`, as in the file.
    pub schema: String,
    /// Every field but `OTIO_SCHEMA`.
    pub fields: Dict,
}

impl Unknown {
    pub fn name(&self) -> &str {
        self.fields.get("name").and_then(|v| v.as_str()).unwrap_or("")
    }
}

/// A colour, components from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct V2d {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2d {
    pub min: V2d,
    pub max: V2d,
}

/// A marker's colour: a name in `Marker.2` (`"RED"`, `"GREEN"` …), a colour in `Marker.3`.
#[derive(Clone, Debug, PartialEq)]
pub enum MarkerColor {
    Name(String),
    Color(Color),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub name: String,
    pub metadata: Dict,
    pub color: MarkerColor,
    /// In the time of the item it is on (its source time).
    pub marked_range: TimeRange,
    pub comment: String,
    pub extra: Dict,
}

impl Marker {
    pub fn new(name: impl Into<String>, marked_range: TimeRange) -> Self {
        Marker {
            name: name.into(),
            metadata: Dict::new(),
            color: MarkerColor::Name("RED".into()),
            marked_range,
            comment: String::new(),
            extra: Dict::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    /// `Effect.1`: anything that does not change time.
    Plain,
    /// `LinearTimeWarp.1`: the media plays `time_scalar` times as fast.
    LinearTimeWarp,
    /// `FreezeFrame.1`: a time warp of 0, the first frame held.
    FreezeFrame,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectData {
    pub kind: EffectKind,
    pub name: String,
    pub metadata: Dict,
    pub effect_name: String,
    pub enabled: bool,
    /// For the time warps: 2 plays twice as fast, 0 holds a frame.
    pub time_scalar: f64,
    pub extra: Dict,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Known(EffectData),
    /// An effect of a schema this library does not model (OTIO's own reader refuses these).
    Unknown(Unknown),
}

impl Effect {
    pub fn linear_time_warp(time_scalar: f64) -> Self {
        Effect::Known(EffectData {
            kind: EffectKind::LinearTimeWarp,
            name: String::new(),
            metadata: Dict::new(),
            effect_name: "LinearTimeWarp".into(),
            enabled: true,
            time_scalar,
            extra: Dict::new(),
        })
    }

    pub fn freeze_frame() -> Self {
        Effect::Known(EffectData {
            kind: EffectKind::FreezeFrame,
            name: String::new(),
            metadata: Dict::new(),
            effect_name: "FreezeFrame".into(),
            enabled: true,
            time_scalar: 0.0,
            extra: Dict::new(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MissingFramePolicy {
    #[default]
    Error,
    Hold,
    Black,
}

impl MissingFramePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            MissingFramePolicy::Error => "error",
            MissingFramePolicy::Hold => "hold",
            MissingFramePolicy::Black => "black",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageSequence {
    pub target_url_base: String,
    pub name_prefix: String,
    pub name_suffix: String,
    pub start_frame: i64,
    pub frame_step: i64,
    pub rate: f64,
    pub frame_zero_padding: i64,
    pub missing_frame_policy: MissingFramePolicy,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaKind {
    /// `ExternalReference.1`: a file or URL.
    External { target_url: String },
    /// `ImageSequenceReference.1`: numbered images.
    ImageSequence(ImageSequence),
    /// `GeneratorReference.1`: media made by a generator (bars, a solid colour …).
    Generator { generator_kind: String, parameters: Dict },
    /// `MissingReference.1`: no media.
    Missing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaReferenceData {
    pub kind: MediaKind,
    pub name: String,
    pub metadata: Dict,
    pub available_range: Option<TimeRange>,
    pub available_image_bounds: Option<Box2d>,
    pub extra: Dict,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum MediaReference {
    Known(MediaReferenceData),
    Unknown(Unknown),
}

impl MediaReference {
    pub fn missing() -> Self {
        Self::with_kind(MediaKind::Missing, None)
    }

    pub fn external(target_url: impl Into<String>, available_range: Option<TimeRange>) -> Self {
        Self::with_kind(
            MediaKind::External {
                target_url: target_url.into(),
            },
            available_range,
        )
    }

    pub fn with_kind(kind: MediaKind, available_range: Option<TimeRange>) -> Self {
        MediaReference::Known(MediaReferenceData {
            kind,
            name: String::new(),
            metadata: Dict::new(),
            available_range,
            available_image_bounds: None,
            extra: Dict::new(),
        })
    }

    pub fn available_range(&self) -> Option<TimeRange> {
        match self {
            MediaReference::Known(m) => m.available_range,
            MediaReference::Unknown(_) => None,
        }
    }
}

/// The fields every item has: clips, gaps, tracks and stacks.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemData {
    pub name: String,
    pub metadata: Dict,
    /// The part of the item used: in its own (source) time. None: all of it.
    pub source_range: Option<TimeRange>,
    pub effects: Vec<Effect>,
    pub markers: Vec<Marker>,
    pub enabled: bool,
    pub color: Option<Color>,
    pub extra: Dict,
}

impl ItemData {
    pub fn named(name: impl Into<String>) -> Self {
        ItemData {
            name: name.into(),
            metadata: Dict::new(),
            source_range: None,
            effects: Vec::new(),
            markers: Vec::new(),
            enabled: true,
            color: None,
            extra: Dict::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub item: ItemData,
    /// By key; the active one is the clip's media.
    pub media_references: BTreeMap<String, MediaReference>,
    pub active_media_reference_key: String,
}

impl Clip {
    pub fn new(name: impl Into<String>, media: MediaReference, source_range: Option<TimeRange>) -> Self {
        let mut item = ItemData::named(name);
        item.source_range = source_range;
        Clip {
            item,
            media_references: BTreeMap::from([(DEFAULT_MEDIA_KEY.to_string(), media)]),
            active_media_reference_key: DEFAULT_MEDIA_KEY.into(),
        }
    }

    /// The active media reference.
    pub fn media_reference(&self) -> Option<&MediaReference> {
        self.media_references.get(&self.active_media_reference_key)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    pub item: ItemData,
}

impl Gap {
    /// A gap of `duration`, its source range starting at 0.
    pub fn new(duration: RationalTime) -> Self {
        let mut item = ItemData::named("");
        item.source_range = Some(TimeRange::new(RationalTime::new(0.0, duration.rate()), duration));
        Gap { item }
    }
}

/// A transition between the two items either side of it on a track. It overlaps them: it takes
/// no time of its own in the track.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub name: String,
    pub metadata: Dict,
    /// `SMPTE_Dissolve` or `Custom_Transition` in files from OTIO's adapters.
    pub transition_type: String,
    /// How far it reaches back into the item before the cut.
    pub in_offset: RationalTime,
    /// How far it reaches into the item after the cut.
    pub out_offset: RationalTime,
    pub extra: Dict,
}

impl Transition {
    pub fn new(transition_type: impl Into<String>, in_offset: RationalTime, out_offset: RationalTime) -> Self {
        Transition {
            name: String::new(),
            metadata: Dict::new(),
            transition_type: transition_type.into(),
            in_offset,
            out_offset,
            extra: Dict::new(),
        }
    }
}

/// `Video` or `Audio`, by OTIO's convention; any other string is kept.
pub mod track_kind {
    pub const VIDEO: &str = "Video";
    pub const AUDIO: &str = "Audio";
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub item: ItemData,
    pub kind: String,
    /// One after another in time.
    pub children: Vec<Composable>,
}

impl Track {
    pub fn new(name: impl Into<String>, kind: impl Into<String>) -> Self {
        Track {
            item: ItemData::named(name),
            kind: kind.into(),
            children: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub item: ItemData,
    /// Layered: all start at the same time, the last on top.
    pub children: Vec<Composable>,
}

impl Stack {
    pub fn new(name: impl Into<String>) -> Self {
        Stack {
            item: ItemData::named(name),
            children: Vec::new(),
        }
    }
}

/// What a track or stack holds.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Composable {
    Clip(Clip),
    Gap(Gap),
    Transition(Transition),
    Track(Track),
    Stack(Stack),
    /// A child of a schema this library does not model. Its timing is unknown, so asking for
    /// the timing of the track that holds it is refused.
    Unknown(Unknown),
}

impl Composable {
    /// The item fields (not for transitions and unknown objects).
    pub fn item(&self) -> Option<&ItemData> {
        match self {
            Composable::Clip(c) => Some(&c.item),
            Composable::Gap(g) => Some(&g.item),
            Composable::Track(t) => Some(&t.item),
            Composable::Stack(s) => Some(&s.item),
            Composable::Transition(_) | Composable::Unknown(_) => None,
        }
    }

    pub fn item_mut(&mut self) -> Option<&mut ItemData> {
        match self {
            Composable::Clip(c) => Some(&mut c.item),
            Composable::Gap(g) => Some(&mut g.item),
            Composable::Track(t) => Some(&mut t.item),
            Composable::Stack(s) => Some(&mut s.item),
            Composable::Transition(_) | Composable::Unknown(_) => None,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Composable::Transition(t) => &t.name,
            Composable::Unknown(u) => u.name(),
            c => &c.item().expect("item").name,
        }
    }

    pub fn metadata(&self) -> Option<&Dict> {
        match self {
            Composable::Transition(t) => Some(&t.metadata),
            Composable::Unknown(_) => None,
            c => Some(&c.item().expect("item").metadata),
        }
    }

    /// The schema's name, without its version: `Clip`, `Gap`, `Track` …
    pub fn schema_name(&self) -> &str {
        match self {
            Composable::Clip(_) => "Clip",
            Composable::Gap(_) => "Gap",
            Composable::Transition(_) => "Transition",
            Composable::Track(_) => "Track",
            Composable::Stack(_) => "Stack",
            Composable::Unknown(u) => u.schema.split('.').next().unwrap_or(&u.schema),
        }
    }

    /// Children, for a track or a stack.
    pub fn children(&self) -> Option<&Vec<Composable>> {
        match self {
            Composable::Track(t) => Some(&t.children),
            Composable::Stack(s) => Some(&s.children),
            _ => None,
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<Composable>> {
        match self {
            Composable::Track(t) => Some(&mut t.children),
            Composable::Stack(s) => Some(&mut s.children),
            _ => None,
        }
    }

    pub fn is_composition(&self) -> bool {
        matches!(self, Composable::Track(_) | Composable::Stack(_))
    }

    /// Shown: enabled, and not a gap. A transition counts as visible.
    pub fn visible(&self) -> bool {
        match self {
            Composable::Gap(_) => false,
            Composable::Transition(_) => true,
            Composable::Unknown(_) => false,
            c => c.item().expect("item").enabled,
        }
    }

    /// Overlaps its neighbours instead of following them: transitions.
    pub fn overlapping(&self) -> bool {
        matches!(self, Composable::Transition(_))
    }

    pub fn as_clip(&self) -> Option<&Clip> {
        match self {
            Composable::Clip(c) => Some(c),
            _ => None,
        }
    }

    pub fn as_track(&self) -> Option<&Track> {
        match self {
            Composable::Track(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_stack(&self) -> Option<&Stack> {
        match self {
            Composable::Stack(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_transition(&self) -> Option<&Transition> {
        match self {
            Composable::Transition(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub name: String,
    pub metadata: Dict,
    /// Where the timeline starts on the clock (its first frame's record timecode).
    pub global_start_time: Option<RationalTime>,
    pub tracks: Stack,
    pub extra: Dict,
}

impl Timeline {
    pub fn new(name: impl Into<String>) -> Self {
        Timeline {
            name: name.into(),
            metadata: Dict::new(),
            global_start_time: None,
            tracks: Stack::new("tracks"),
            extra: Dict::new(),
        }
    }

    pub fn video_tracks(&self) -> impl Iterator<Item = &Track> {
        self.tracks
            .children
            .iter()
            .filter_map(Composable::as_track)
            .filter(|t| t.kind == track_kind::VIDEO)
    }

    pub fn audio_tracks(&self) -> impl Iterator<Item = &Track> {
        self.tracks
            .children
            .iter()
            .filter_map(Composable::as_track)
            .filter(|t| t.kind == track_kind::AUDIO)
    }
}

/// A list of anything: timelines, clips, other collections (a bin).
#[derive(Clone, Debug, PartialEq)]
pub struct SerializableCollection {
    pub name: String,
    pub metadata: Dict,
    pub children: Vec<Object>,
    pub extra: Dict,
}

/// Anything an OTIO file can hold at its top.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Object {
    Timeline(Box<Timeline>),
    Collection(SerializableCollection),
    Composable(Composable),
    Marker(Marker),
    Effect(Effect),
    MediaReference(MediaReference),
    Unknown(Unknown),
}

impl Object {
    pub fn as_timeline(&self) -> Option<&Timeline> {
        match self {
            Object::Timeline(t) => Some(t),
            _ => None,
        }
    }

    pub fn into_timeline(self) -> Option<Timeline> {
        match self {
            Object::Timeline(t) => Some(*t),
            _ => None,
        }
    }
}
