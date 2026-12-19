//! Reading and writing OTIO's JSON (`.otio`).
//!
//! Reading accepts every schema version OpenTimelineIO 0.18 reads (`Clip.1` and `Marker.1` are
//! upgraded) plus `Marker.3`, and the old names `Filler`, `Sequence` and
//! `SerializeableCollection`. Writing gives what OpenTimelineIO 0.18.1 writes for the same
//! document, byte for byte: the same schema versions, field order, sorted dictionaries, number
//! formatting and 4-space indent. Fields this library does not know are kept and written back
//! where OTIO puts them (straight after `OTIO_SCHEMA`, sorted).

use std::collections::BTreeMap;

use crate::error::{Error, ErrorKind, Result};
use crate::schema::*;
use crate::time::{RationalTime, TimeRange, TimeTransform};
use crate::value::{self, Dict, Out, Value};

// ---------------------------------------------------------------------------------------------
// Options

/// How to write.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteOptions {
    /// Spaces per level; 0 writes it compact, on one line.
    pub indent: usize,
    /// The schema versions to write, by name (`Clip` → 1 to write `Clip.1`). A schema not listed
    /// is written at its current version.
    pub schema_versions: BTreeMap<String, u32>,
}

impl Default for WriteOptions {
    fn default() -> Self {
        WriteOptions {
            indent: 4,
            schema_versions: BTreeMap::new(),
        }
    }
}

impl WriteOptions {
    /// The versions an OpenTimelineIO release reads, from `0.14.0` on: for a file another
    /// application will open with that release.
    pub fn for_release(label: &str) -> Result<Self> {
        let clip = match label {
            "0.14.0" => 1,
            "0.15.0" | "0.16.0" | "0.17.0" | "0.18.0" | "0.18.1" => 2,
            _ => {
                return Err(Error::new(
                    ErrorKind::UnsupportedSchemaVersion,
                    format!("no schema versions known for OpenTimelineIO {label}: 0.14.0 to 0.18.1"),
                ));
            }
        };
        Ok(WriteOptions {
            indent: 4,
            schema_versions: BTreeMap::from([("Clip".to_string(), clip)]),
        })
    }

    fn version(&self, schema: &str, current: u32) -> u32 {
        self.schema_versions.get(schema).copied().unwrap_or(current)
    }
}

// ---------------------------------------------------------------------------------------------
// Entry points

/// Reads a document from `.otio` text.
pub fn from_json_str(text: &str) -> Result<Object> {
    let v = value::parse(text)?;
    read_object(&v, "document")
}

/// Reads a document whose top is a timeline.
pub fn timeline_from_json_str(text: &str) -> Result<Timeline> {
    match from_json_str(text)? {
        Object::Timeline(t) => Ok(*t),
        other => Err(Error::new(
            ErrorKind::TypeMismatch,
            format!("expected a Timeline at the top of the document, found {}", object_kind(&other)),
        )),
    }
}

/// Reads a `.otio` file.
pub fn from_json_file(path: impl AsRef<std::path::Path>) -> Result<Object> {
    let path = path.as_ref();
    let text = std::fs::read_to_string(path).map_err(|e| Error::new(ErrorKind::Io, format!("{}: {e}", path.display())))?;
    from_json_str(&text).map_err(|e| e.at(path.display()))
}

/// The document as `.otio` text.
pub fn to_json_string(object: &Object, options: &WriteOptions) -> String {
    value::write(&write_object(object, options), options.indent)
}

/// Writes a `.otio` file (as OTIO, with no newline at the end).
pub fn to_json_file(object: &Object, path: impl AsRef<std::path::Path>, options: &WriteOptions) -> Result<()> {
    let path = path.as_ref();
    std::fs::write(path, to_json_string(object, options)).map_err(|e| Error::new(ErrorKind::Io, format!("{}: {e}", path.display())))
}

fn object_kind(o: &Object) -> String {
    match o {
        Object::Timeline(_) => "a Timeline".into(),
        Object::Collection(_) => "a SerializableCollection".into(),
        Object::Composable(c) => format!("a {}", c.schema_name()),
        Object::Marker(_) => "a Marker".into(),
        Object::Effect(_) => "an Effect".into(),
        Object::MediaReference(_) => "a media reference".into(),
        Object::Unknown(u) => format!("an object of schema {}", u.schema),
    }
}

// ---------------------------------------------------------------------------------------------
// Reading

/// The fields of one object, taken one by one; what is left is the object's `extra`.
struct Fields<'a> {
    d: Dict,
    at: &'a str,
}

fn mismatch(at: &str, key: &str, want: &str, got: &Value) -> Error {
    Error::new(
        ErrorKind::TypeMismatch,
        format!("{at}: '{key}' should be {want}, found {}", got.type_name()),
    )
}

impl<'a> Fields<'a> {
    fn new(d: &Dict, at: &'a str) -> Self {
        let mut d = d.clone();
        d.remove("OTIO_SCHEMA");
        Fields { d, at }
    }

    fn required(&mut self, key: &str) -> Result<Value> {
        self.d
            .remove(key)
            .ok_or_else(|| Error::new(ErrorKind::KeyNotFound, format!("{}: missing '{key}'", self.at)))
    }

    /// Present and not null.
    fn optional(&mut self, key: &str) -> Option<Value> {
        self.d.remove(key).filter(|v| !v.is_null())
    }

    fn string(&mut self, key: &str) -> Result<String> {
        match self.optional(key) {
            None => Ok(String::new()),
            Some(Value::String(s)) => Ok(s),
            Some(v) => Err(mismatch(self.at, key, "a string", &v)),
        }
    }

    fn req_string(&mut self, key: &str) -> Result<String> {
        match self.required(key)? {
            Value::String(s) => Ok(s),
            v => Err(mismatch(self.at, key, "a string", &v)),
        }
    }

    fn bool_or(&mut self, key: &str, default: bool) -> Result<bool> {
        match self.optional(key) {
            None => Ok(default),
            Some(Value::Bool(b)) => Ok(b),
            Some(v) => Err(mismatch(self.at, key, "true or false", &v)),
        }
    }

    fn req_f64(&mut self, key: &str) -> Result<f64> {
        let v = self.required(key)?;
        v.as_f64().ok_or_else(|| mismatch(self.at, key, "a number", &v))
    }

    fn req_i64(&mut self, key: &str) -> Result<i64> {
        let v = self.required(key)?;
        v.as_i64().ok_or_else(|| mismatch(self.at, key, "an integer", &v))
    }

    fn dict(&mut self, key: &str) -> Result<Dict> {
        match self.optional(key) {
            None => Ok(Dict::new()),
            Some(Value::Object(d)) => Ok(d),
            Some(v) => Err(mismatch(self.at, key, "a dictionary", &v)),
        }
    }

    fn req_dict(&mut self, key: &str) -> Result<Dict> {
        match self.required(key)? {
            Value::Object(d) => Ok(d),
            v => Err(mismatch(self.at, key, "a dictionary", &v)),
        }
    }

    fn time(&mut self, key: &str) -> Result<RationalTime> {
        let v = self.required(key)?;
        read_time(&v, &format!("{}.{key}", self.at))
    }

    fn opt_time(&mut self, key: &str) -> Result<Option<RationalTime>> {
        self.optional(key).map(|v| read_time(&v, &format!("{}.{key}", self.at))).transpose()
    }

    fn range(&mut self, key: &str) -> Result<TimeRange> {
        let v = self.required(key)?;
        read_range(&v, &format!("{}.{key}", self.at))
    }

    fn opt_range(&mut self, key: &str) -> Result<Option<TimeRange>> {
        self.optional(key).map(|v| read_range(&v, &format!("{}.{key}", self.at))).transpose()
    }

    fn opt_color(&mut self, key: &str) -> Result<Option<Color>> {
        self.optional(key).map(|v| read_color(&v, &format!("{}.{key}", self.at))).transpose()
    }

    fn opt_box(&mut self, key: &str) -> Result<Option<Box2d>> {
        self.optional(key).map(|v| read_box(&v, &format!("{}.{key}", self.at))).transpose()
    }

    fn list(&mut self, key: &str, required: bool) -> Result<Vec<Value>> {
        let v = if required { Some(self.required(key)?) } else { self.optional(key) };
        match v {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(a)) => Ok(a),
            Some(v) => Err(mismatch(self.at, key, "a list", &v)),
        }
    }

    fn rest(self) -> Dict {
        self.d
    }
}

fn expect_schema<'v>(v: &'v Value, want: &str, at: &str) -> Result<&'v Dict> {
    let d = v
        .as_object()
        .ok_or_else(|| Error::new(ErrorKind::TypeMismatch, format!("{at}: expected a {want}, found {}", v.type_name())))?;
    let schema = d.get("OTIO_SCHEMA").and_then(Value::as_str).unwrap_or("");
    if schema.split('.').next() != Some(want) {
        return Err(Error::new(ErrorKind::TypeMismatch, format!("{at}: expected a {want}, found '{schema}'")));
    }
    Ok(d)
}

fn num(d: &Dict, key: &str, at: &str) -> Result<f64> {
    let v = d
        .get(key)
        .ok_or_else(|| Error::new(ErrorKind::KeyNotFound, format!("{at}: missing '{key}'")))?;
    v.as_f64().ok_or_else(|| mismatch(at, key, "a number", v))
}

pub(crate) fn read_time(v: &Value, at: &str) -> Result<RationalTime> {
    let d = expect_schema(v, "RationalTime", at)?;
    Ok(RationalTime::new(num(d, "value", at)?, num(d, "rate", at)?))
}

pub(crate) fn read_range(v: &Value, at: &str) -> Result<TimeRange> {
    let d = expect_schema(v, "TimeRange", at)?;
    let get = |k: &str| d.get(k).ok_or_else(|| Error::new(ErrorKind::KeyNotFound, format!("{at}: missing '{k}'")));
    Ok(TimeRange::new(
        read_time(get("start_time")?, &format!("{at}.start_time"))?,
        read_time(get("duration")?, &format!("{at}.duration"))?,
    ))
}

fn read_transform(v: &Value, at: &str) -> Result<TimeTransform> {
    let d = expect_schema(v, "TimeTransform", at)?;
    let offset = d
        .get("offset")
        .ok_or_else(|| Error::new(ErrorKind::KeyNotFound, format!("{at}: missing 'offset'")))?;
    Ok(TimeTransform::new(
        read_time(offset, &format!("{at}.offset"))?,
        num(d, "scale", at)?,
        num(d, "rate", at)?,
    ))
}

fn read_color(v: &Value, at: &str) -> Result<Color> {
    let d = expect_schema(v, "Color", at)?;
    let name = d.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    Ok(Color {
        r: num(d, "r", at)?,
        g: num(d, "g", at)?,
        b: num(d, "b", at)?,
        a: num(d, "a", at)?,
        name,
    })
}

fn read_v2d(v: &Value, at: &str) -> Result<V2d> {
    let d = expect_schema(v, "V2d", at)?;
    Ok(V2d {
        x: num(d, "x", at)?,
        y: num(d, "y", at)?,
    })
}

fn read_box(v: &Value, at: &str) -> Result<Box2d> {
    let d = expect_schema(v, "Box2d", at)?;
    let get = |k: &str| d.get(k).ok_or_else(|| Error::new(ErrorKind::KeyNotFound, format!("{at}: missing '{k}'")));
    Ok(Box2d {
        min: read_v2d(get("min")?, &format!("{at}.min"))?,
        max: read_v2d(get("max")?, &format!("{at}.max"))?,
    })
}

/// The name and version of a schema string, old names mapped to their current ones.
fn split_schema(schema: &str) -> (String, u32) {
    let (name, ver) = schema.rsplit_once('.').unwrap_or((schema, "1"));
    let name = match name {
        "Filler" => "Gap",
        "Sequence" => "Track",
        "SerializeableCollection" => "SerializableCollection",
        n => n,
    };
    (name.to_string(), ver.parse().unwrap_or(0))
}

fn check_version(name: &str, version: u32, max: u32, at: &str) -> Result<()> {
    if version == 0 || version > max {
        return Err(Error::new(
            ErrorKind::UnsupportedSchemaVersion,
            format!("{at}: schema {name}.{version} is not one this library reads (up to {name}.{max})"),
        ));
    }
    Ok(())
}

fn label(at: &str, name: &str, d: &Dict) -> String {
    match d.get("name").and_then(Value::as_str) {
        Some(n) if !n.is_empty() => format!("{at} ({name} '{n}')"),
        _ => format!("{at} ({name})"),
    }
}

/// Any object, by its `OTIO_SCHEMA`.
pub fn read_object(v: &Value, at: &str) -> Result<Object> {
    let d = v
        .as_object()
        .ok_or_else(|| Error::new(ErrorKind::TypeMismatch, format!("{at}: expected an object, found {}", v.type_name())))?;
    let schema = d
        .get("OTIO_SCHEMA")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::new(ErrorKind::KeyNotFound, format!("{at}: missing 'OTIO_SCHEMA'")))?;
    let (name, version) = split_schema(schema);
    let place = label(at, &name, d);
    let at = place.as_str();
    let obj = match name.as_str() {
        "Timeline" => {
            check_version(&name, version, 1, at)?;
            let mut f = Fields::new(d, at);
            let metadata = f.dict("metadata")?;
            let name = f.string("name")?;
            let global_start_time = f.opt_time("global_start_time")?;
            let tracks_v = f.required("tracks")?;
            let tracks = match read_composable(&tracks_v, &format!("{at}.tracks"))? {
                Composable::Stack(s) => s,
                other => {
                    return Err(Error::new(
                        ErrorKind::TypeMismatch,
                        format!("{at}: 'tracks' should be a Stack, found a {}", other.schema_name()),
                    ));
                }
            };
            Object::Timeline(Box::new(Timeline {
                name,
                metadata,
                global_start_time,
                tracks,
                extra: f.rest(),
            }))
        }
        "SerializableCollection" => {
            check_version(&name, version, 1, at)?;
            let mut f = Fields::new(d, at);
            let metadata = f.dict("metadata")?;
            let name = f.string("name")?;
            let children = f
                .list("children", true)?
                .iter()
                .enumerate()
                .map(|(i, c)| read_object(c, &format!("{at}.children[{i}]")))
                .collect::<Result<_>>()?;
            Object::Collection(SerializableCollection {
                name,
                metadata,
                children,
                extra: f.rest(),
            })
        }
        "Clip" | "Gap" | "Transition" | "Track" | "Stack" => Object::Composable(read_known_composable(&name, version, d, at)?),
        "Marker" => Object::Marker(read_marker(version, d, at)?),
        "Effect" | "LinearTimeWarp" | "FreezeFrame" => Object::Effect(Effect::Known(read_effect(&name, version, d, at)?)),
        "ExternalReference" | "ImageSequenceReference" | "GeneratorReference" | "MissingReference" => {
            Object::MediaReference(MediaReference::Known(read_media(&name, version, d, at)?))
        }
        _ => {
            let mut fields = d.clone();
            fields.remove("OTIO_SCHEMA");
            Object::Unknown(Unknown {
                schema: schema.to_string(),
                fields,
            })
        }
    };
    Ok(obj)
}

fn read_composable(v: &Value, at: &str) -> Result<Composable> {
    match read_object(v, at)? {
        Object::Composable(c) => Ok(c),
        Object::Unknown(u) => Ok(Composable::Unknown(u)),
        other => Err(Error::new(
            ErrorKind::TypeMismatch,
            format!("{at}: expected a clip, gap, transition, track or stack, found {}", object_kind(&other)),
        )),
    }
}

fn read_item(f: &mut Fields) -> Result<ItemData> {
    let at = f.at.to_string();
    let metadata = f.dict("metadata")?;
    let name = f.string("name")?;
    let source_range = f.opt_range("source_range")?;
    let effects = f
        .list("effects", false)?
        .iter()
        .enumerate()
        .map(|(i, e)| match read_object(e, &format!("{at}.effects[{i}]"))? {
            Object::Effect(e) => Ok(e),
            Object::Unknown(u) => Ok(Effect::Unknown(u)),
            other => Err(Error::new(
                ErrorKind::TypeMismatch,
                format!("{at}.effects[{i}]: expected an effect, found {}", object_kind(&other)),
            )),
        })
        .collect::<Result<_>>()?;
    let markers = f
        .list("markers", false)?
        .iter()
        .enumerate()
        .map(|(i, m)| match read_object(m, &format!("{at}.markers[{i}]"))? {
            Object::Marker(m) => Ok(m),
            other => Err(Error::new(
                ErrorKind::TypeMismatch,
                format!("{at}.markers[{i}]: expected a Marker, found {}", object_kind(&other)),
            )),
        })
        .collect::<Result<_>>()?;
    let enabled = f.bool_or("enabled", true)?;
    let color = f.opt_color("color")?;
    Ok(ItemData {
        name,
        metadata,
        source_range,
        effects,
        markers,
        enabled,
        color,
        extra: Dict::new(),
    })
}

fn read_children(f: &mut Fields) -> Result<Vec<Composable>> {
    let at = f.at.to_string();
    f.list("children", true)?
        .iter()
        .enumerate()
        .map(|(i, c)| read_composable(c, &format!("{at}.children[{i}]")))
        .collect()
}

fn read_known_composable(name: &str, version: u32, d: &Dict, at: &str) -> Result<Composable> {
    let mut f = Fields::new(d, at);
    let c = match name {
        "Clip" => {
            check_version(name, version, 2, at)?;
            let (media_references, active_media_reference_key) = if version == 1 {
                let r = f.d.remove("media_reference");
                let media = match r {
                    Some(v @ Value::Object(_)) => read_media_value(&v, &format!("{at}.media_reference"))?,
                    _ => MediaReference::missing(),
                };
                (BTreeMap::from([(DEFAULT_MEDIA_KEY.to_string(), media)]), DEFAULT_MEDIA_KEY.to_string())
            } else {
                let refs = f.req_dict("media_references")?;
                let mut out = BTreeMap::new();
                for (k, v) in &refs {
                    let m = if v.is_null() {
                        MediaReference::missing()
                    } else {
                        read_media_value(v, &format!("{at}.media_references.{k}"))?
                    };
                    out.insert(k.clone(), m);
                }
                (out, f.req_string("active_media_reference_key")?)
            };
            let mut item = read_item(&mut f)?;
            item.extra = f.rest();
            Composable::Clip(Clip {
                item,
                media_references,
                active_media_reference_key,
            })
        }
        "Gap" => {
            check_version(name, version, 1, at)?;
            let mut item = read_item(&mut f)?;
            item.extra = f.rest();
            Composable::Gap(Gap { item })
        }
        "Track" => {
            check_version(name, version, 1, at)?;
            let kind = f.req_string("kind")?;
            let children = read_children(&mut f)?;
            let mut item = read_item(&mut f)?;
            item.extra = f.rest();
            Composable::Track(Track { item, kind, children })
        }
        "Stack" => {
            check_version(name, version, 1, at)?;
            let children = read_children(&mut f)?;
            let mut item = read_item(&mut f)?;
            item.extra = f.rest();
            Composable::Stack(Stack { item, children })
        }
        "Transition" => {
            check_version(name, version, 1, at)?;
            let in_offset = f.time("in_offset")?;
            let out_offset = f.time("out_offset")?;
            let transition_type = f.req_string("transition_type")?;
            let metadata = f.dict("metadata")?;
            let name = f.string("name")?;
            Composable::Transition(Transition {
                name,
                metadata,
                transition_type,
                in_offset,
                out_offset,
                extra: f.rest(),
            })
        }
        _ => unreachable!("dispatched on known names"),
    };
    Ok(c)
}

fn read_media_value(v: &Value, at: &str) -> Result<MediaReference> {
    match read_object(v, at)? {
        Object::MediaReference(m) => Ok(m),
        Object::Unknown(u) => Ok(MediaReference::Unknown(u)),
        other => Err(Error::new(
            ErrorKind::TypeMismatch,
            format!("{at}: expected a media reference, found {}", object_kind(&other)),
        )),
    }
}

fn read_marker(version: u32, d: &Dict, at: &str) -> Result<Marker> {
    check_version("Marker", version, 3, at)?;
    let mut f = Fields::new(d, at);
    if version == 1
        && let Some(r) = f.d.remove("range")
    {
        f.d.insert("marked_range".into(), r);
    }
    let color = match f.optional("color") {
        None => MarkerColor::Name("GREEN".into()),
        Some(Value::String(s)) => MarkerColor::Name(s),
        Some(v @ Value::Object(_)) => MarkerColor::Color(read_color(&v, &format!("{at}.color"))?),
        Some(v) => return Err(mismatch(at, "color", "a colour name", &v)),
    };
    let marked_range = f.range("marked_range")?;
    let comment = f.string("comment")?;
    let metadata = f.dict("metadata")?;
    let name = f.string("name")?;
    Ok(Marker {
        name,
        metadata,
        color,
        marked_range,
        comment,
        extra: f.rest(),
    })
}

fn read_effect(name: &str, version: u32, d: &Dict, at: &str) -> Result<EffectData> {
    check_version(name, version, 1, at)?;
    let mut f = Fields::new(d, at);
    let (kind, time_scalar) = match name {
        "LinearTimeWarp" => (EffectKind::LinearTimeWarp, f.req_f64("time_scalar")?),
        "FreezeFrame" => (EffectKind::FreezeFrame, f.req_f64("time_scalar")?),
        _ => (EffectKind::Plain, 1.0),
    };
    let effect_name = f.req_string("effect_name")?;
    let enabled = f.bool_or("enabled", true)?;
    let metadata = f.dict("metadata")?;
    let name = f.string("name")?;
    Ok(EffectData {
        kind,
        name,
        metadata,
        effect_name,
        enabled,
        time_scalar,
        extra: f.rest(),
    })
}

fn read_media(name: &str, version: u32, d: &Dict, at: &str) -> Result<MediaReferenceData> {
    check_version(name, version, 1, at)?;
    let mut f = Fields::new(d, at);
    let kind = match name {
        "ExternalReference" => MediaKind::External {
            target_url: f.req_string("target_url")?,
        },
        "GeneratorReference" => MediaKind::Generator {
            generator_kind: f.req_string("generator_kind")?,
            parameters: f.req_dict("parameters")?,
        },
        "MissingReference" => MediaKind::Missing,
        "ImageSequenceReference" => {
            let target_url_base = f.req_string("target_url_base")?;
            let name_prefix = f.req_string("name_prefix")?;
            let name_suffix = f.req_string("name_suffix")?;
            let start_frame = f.req_i64("start_frame")?;
            let frame_step = f.req_i64("frame_step")?;
            let rate = f.req_f64("rate")?;
            let frame_zero_padding = f.req_i64("frame_zero_padding")?;
            let policy = f.req_string("missing_frame_policy")?;
            let missing_frame_policy = match policy.as_str() {
                "error" => MissingFramePolicy::Error,
                "hold" => MissingFramePolicy::Hold,
                "black" => MissingFramePolicy::Black,
                p => return Err(Error::new(ErrorKind::Json, format!("{at}: Unknown missing_frame_policy: {p}"))),
            };
            MediaKind::ImageSequence(ImageSequence {
                target_url_base,
                name_prefix,
                name_suffix,
                start_frame,
                frame_step,
                rate,
                frame_zero_padding,
                missing_frame_policy,
            })
        }
        _ => unreachable!("dispatched on known names"),
    };
    let available_range = f.opt_range("available_range")?;
    let available_image_bounds = f.opt_box("available_image_bounds")?;
    let metadata = f.dict("metadata")?;
    let name = f.string("name")?;
    Ok(MediaReferenceData {
        kind,
        name,
        metadata,
        available_range,
        available_image_bounds,
        extra: f.rest(),
    })
}

// ---------------------------------------------------------------------------------------------
// Writing

struct Obj(Vec<(String, Out)>);

impl Obj {
    fn new(schema: &str, extra: &Dict, o: &WriteOptions) -> Self {
        let mut v = vec![("OTIO_SCHEMA".to_string(), Out::String(schema.to_string()))];
        for (k, x) in extra {
            v.push((k.clone(), canon(x, o)));
        }
        Obj(v)
    }

    fn put(&mut self, k: &str, v: Out) -> &mut Self {
        self.0.push((k.to_string(), v));
        self
    }

    fn done(self) -> Out {
        Out::Object(self.0)
    }
}

fn s(x: &str) -> Out {
    Out::String(x.to_string())
}

pub(crate) fn write_time(t: RationalTime) -> Out {
    Out::Object(vec![
        ("OTIO_SCHEMA".into(), s("RationalTime.1")),
        ("rate".into(), Out::Float(t.rate())),
        ("value".into(), Out::Float(t.value())),
    ])
}

pub(crate) fn write_range(r: TimeRange) -> Out {
    Out::Object(vec![
        ("OTIO_SCHEMA".into(), s("TimeRange.1")),
        ("duration".into(), write_time(r.duration())),
        ("start_time".into(), write_time(r.start_time())),
    ])
}

fn write_transform(t: TimeTransform) -> Out {
    Out::Object(vec![
        ("OTIO_SCHEMA".into(), s("TimeTransform.1")),
        ("offset".into(), write_time(t.offset())),
        ("rate".into(), Out::Float(t.rate())),
        ("scale".into(), Out::Float(t.scale())),
    ])
}

fn write_color(c: &Color) -> Out {
    Out::Object(vec![
        ("OTIO_SCHEMA".into(), s("Color.1")),
        ("r".into(), Out::Float(c.r)),
        ("g".into(), Out::Float(c.g)),
        ("b".into(), Out::Float(c.b)),
        ("a".into(), Out::Float(c.a)),
        ("name".into(), s(&c.name)),
    ])
}

fn write_v2d(v: V2d) -> Out {
    Out::Object(vec![
        ("OTIO_SCHEMA".into(), s("V2d.1")),
        ("x".into(), Out::Float(v.x)),
        ("y".into(), Out::Float(v.y)),
    ])
}

fn write_box(b: &Box2d) -> Out {
    Out::Object(vec![
        ("OTIO_SCHEMA".into(), s("Box2d.1")),
        ("min".into(), write_v2d(b.min)),
        ("max".into(), write_v2d(b.max)),
    ])
}

fn opt<T>(v: &Option<T>, f: impl Fn(&T) -> Out) -> Out {
    v.as_ref().map(f).unwrap_or(Out::Null)
}

/// A value OTIO keeps as it is (metadata, unknown fields, parameters), as OTIO writes it back:
/// dictionaries sorted, OTIO objects inside it in their own layout.
fn canon(v: &Value, o: &WriteOptions) -> Out {
    match v {
        Value::Null => Out::Null,
        Value::Bool(b) => Out::Bool(*b),
        Value::Int(i) => Out::Int(*i),
        Value::UInt(u) => Out::UInt(*u),
        Value::Float(f) => Out::Float(*f),
        Value::String(t) => Out::String(t.clone()),
        Value::Array(a) => Out::Array(a.iter().map(|x| canon(x, o)).collect()),
        Value::Object(d) => {
            if let Some(schema) = d.get("OTIO_SCHEMA").and_then(Value::as_str) {
                let (name, _) = split_schema(schema);
                let typed = match name.as_str() {
                    "RationalTime" => read_time(v, "").map(write_time).ok(),
                    "TimeRange" => read_range(v, "").map(write_range).ok(),
                    "TimeTransform" => read_transform(v, "").map(write_transform).ok(),
                    "Color" => read_color(v, "").map(|c| write_color(&c)).ok(),
                    "V2d" => read_v2d(v, "").map(write_v2d).ok(),
                    "Box2d" => read_box(v, "").map(|b| write_box(&b)).ok(),
                    _ => read_object(v, "").map(|obj| write_object(&obj, o)).ok(),
                };
                if let Some(out) = typed {
                    return out;
                }
            }
            Out::Object(d.iter().map(|(k, x)| (k.clone(), canon(x, o))).collect())
        }
    }
}

fn canon_dict(d: &Dict, o: &WriteOptions) -> Out {
    Out::Object(d.iter().map(|(k, x)| (k.clone(), canon(x, o))).collect())
}

fn with_metadata(ob: &mut Obj, metadata: &Dict, name: &str, o: &WriteOptions) {
    ob.put("metadata", canon_dict(metadata, o)).put("name", s(name));
}

fn write_item(ob: &mut Obj, item: &ItemData, o: &WriteOptions) {
    with_metadata(ob, &item.metadata, &item.name, o);
    ob.put("source_range", opt(&item.source_range, |r| write_range(*r)))
        .put("effects", Out::Array(item.effects.iter().map(|e| write_effect(e, o)).collect()))
        .put("markers", Out::Array(item.markers.iter().map(|m| write_marker(m, o)).collect()))
        .put("enabled", Out::Bool(item.enabled))
        .put("color", opt(&item.color, write_color));
}

fn write_unknown(u: &Unknown, o: &WriteOptions) -> Out {
    let mut v = vec![("OTIO_SCHEMA".to_string(), s(&u.schema))];
    v.extend(u.fields.iter().map(|(k, x)| (k.clone(), canon(x, o))));
    Out::Object(v)
}

/// Any object as OTIO writes it.
pub fn write_object(object: &Object, o: &WriteOptions) -> Out {
    match object {
        Object::Timeline(t) => {
            let mut ob = Obj::new("Timeline.1", &t.extra, o);
            with_metadata(&mut ob, &t.metadata, &t.name, o);
            ob.put("global_start_time", opt(&t.global_start_time, |t| write_time(*t)));
            ob.put("tracks", write_stack(&t.tracks, o));
            ob.done()
        }
        Object::Collection(c) => {
            let mut ob = Obj::new("SerializableCollection.1", &c.extra, o);
            with_metadata(&mut ob, &c.metadata, &c.name, o);
            ob.put("children", Out::Array(c.children.iter().map(|x| write_object(x, o)).collect()));
            ob.done()
        }
        Object::Composable(c) => write_composable(c, o),
        Object::Marker(m) => write_marker(m, o),
        Object::Effect(e) => write_effect(e, o),
        Object::MediaReference(m) => write_media(m, o),
        Object::Unknown(u) => write_unknown(u, o),
    }
}

fn write_stack(st: &Stack, o: &WriteOptions) -> Out {
    let mut ob = Obj::new("Stack.1", &st.item.extra, o);
    write_item(&mut ob, &st.item, o);
    ob.put("children", Out::Array(st.children.iter().map(|c| write_composable(c, o)).collect()));
    ob.done()
}

pub fn write_composable(c: &Composable, o: &WriteOptions) -> Out {
    match c {
        Composable::Stack(st) => write_stack(st, o),
        Composable::Track(t) => {
            let mut ob = Obj::new("Track.1", &t.item.extra, o);
            write_item(&mut ob, &t.item, o);
            ob.put("children", Out::Array(t.children.iter().map(|c| write_composable(c, o)).collect()));
            ob.put("kind", s(&t.kind));
            ob.done()
        }
        Composable::Gap(g) => {
            let mut ob = Obj::new("Gap.1", &g.item.extra, o);
            write_item(&mut ob, &g.item, o);
            ob.done()
        }
        Composable::Transition(t) => {
            let mut ob = Obj::new("Transition.1", &t.extra, o);
            with_metadata(&mut ob, &t.metadata, &t.name, o);
            ob.put("in_offset", write_time(t.in_offset))
                .put("out_offset", write_time(t.out_offset))
                .put("transition_type", s(&t.transition_type));
            ob.done()
        }
        Composable::Clip(c) => {
            let mut ob = Obj::new("Clip.2", &c.item.extra, o);
            write_item(&mut ob, &c.item, o);
            let refs = c.media_references.iter().map(|(k, m)| (k.clone(), write_media(m, o))).collect();
            ob.put("media_references", Out::Object(refs))
                .put("active_media_reference_key", s(&c.active_media_reference_key));
            let out = ob.done();
            if o.version("Clip", 2) == 1 { downgrade_clip(out) } else { out }
        }
        Composable::Unknown(u) => write_unknown(u, o),
    }
}

/// `Clip.2` to `Clip.1`: the active media reference alone, every key sorted, as OTIO's
/// downgrade does.
fn downgrade_clip(out: Out) -> Out {
    let Out::Object(mut fields) = out else { return out };
    let mut refs = None;
    let mut key = None;
    fields.retain(|(k, v)| match k.as_str() {
        "media_references" => {
            refs = Some(v.clone());
            false
        }
        "active_media_reference_key" => {
            key = Some(v.clone());
            false
        }
        _ => true,
    });
    if let (Some(Out::Object(refs)), Some(Out::String(key))) = (refs, key)
        && let Some((_, m)) = refs.into_iter().find(|(k, _)| *k == key)
    {
        fields.push(("media_reference".into(), m));
    }
    for f in fields.iter_mut() {
        if f.0 == "OTIO_SCHEMA" {
            f.1 = s("Clip.1");
        }
    }
    Out::Object(fields).sorted()
}

fn write_marker(m: &Marker, o: &WriteOptions) -> Out {
    let mut ob = Obj::new("Marker.2", &m.extra, o);
    with_metadata(&mut ob, &m.metadata, &m.name, o);
    let mut downgraded = false;
    let color = match &m.color {
        MarkerColor::Name(n) => s(n),
        MarkerColor::Color(c) => {
            // Read from a Marker.3: written as OTIO 0.18's downgrade does, by name.
            downgraded = true;
            if c.name.is_empty() {
                write_color(c)
            } else {
                let upper = c.name.to_uppercase();
                const KNOWN: [&str; 12] = [
                    "RED",
                    "GREEN",
                    "BLUE",
                    "YELLOW",
                    "CYAN",
                    "MAGENTA",
                    "PINK",
                    "ORANGE",
                    "PURPLE",
                    "BLACK",
                    "WHITE",
                    "TRANSPARENT",
                ];
                if KNOWN.contains(&upper.as_str()) { s(&upper) } else { s(&c.name) }
            }
        }
    };
    ob.put("color", color)
        .put("marked_range", write_range(m.marked_range))
        .put("comment", s(&m.comment));
    if downgraded { ob.done().sorted() } else { ob.done() }
}

fn write_effect(e: &Effect, o: &WriteOptions) -> Out {
    match e {
        Effect::Unknown(u) => write_unknown(u, o),
        Effect::Known(e) => {
            let schema = match e.kind {
                EffectKind::Plain => "Effect.1",
                EffectKind::LinearTimeWarp => "LinearTimeWarp.1",
                EffectKind::FreezeFrame => "FreezeFrame.1",
            };
            let mut ob = Obj::new(schema, &e.extra, o);
            with_metadata(&mut ob, &e.metadata, &e.name, o);
            ob.put("effect_name", s(&e.effect_name)).put("enabled", Out::Bool(e.enabled));
            if e.kind != EffectKind::Plain {
                ob.put("time_scalar", Out::Float(e.time_scalar));
            }
            ob.done()
        }
    }
}

fn write_media(m: &MediaReference, o: &WriteOptions) -> Out {
    match m {
        MediaReference::Unknown(u) => write_unknown(u, o),
        MediaReference::Known(m) => {
            let schema = match m.kind {
                MediaKind::External { .. } => "ExternalReference.1",
                MediaKind::ImageSequence(_) => "ImageSequenceReference.1",
                MediaKind::Generator { .. } => "GeneratorReference.1",
                MediaKind::Missing => "MissingReference.1",
            };
            let mut ob = Obj::new(schema, &m.extra, o);
            with_metadata(&mut ob, &m.metadata, &m.name, o);
            ob.put("available_range", opt(&m.available_range, |r| write_range(*r)));
            ob.put("available_image_bounds", opt(&m.available_image_bounds, write_box));
            match &m.kind {
                MediaKind::External { target_url } => {
                    ob.put("target_url", s(target_url));
                }
                MediaKind::Generator { generator_kind, parameters } => {
                    ob.put("generator_kind", s(generator_kind)).put("parameters", canon_dict(parameters, o));
                }
                MediaKind::ImageSequence(q) => {
                    ob.put("target_url_base", s(&q.target_url_base))
                        .put("name_prefix", s(&q.name_prefix))
                        .put("name_suffix", s(&q.name_suffix))
                        .put("start_frame", Out::Int(q.start_frame))
                        .put("frame_step", Out::Int(q.frame_step))
                        .put("rate", Out::Float(q.rate))
                        .put("frame_zero_padding", Out::Int(q.frame_zero_padding))
                        .put("missing_frame_policy", s(q.missing_frame_policy.as_str()));
                }
                MediaKind::Missing => {}
            }
            ob.done()
        }
    }
}
