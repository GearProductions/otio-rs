//! JSON values as OpenTimelineIO keeps them, read and written the way its C++ core does.
//!
//! Dictionaries are sorted by key (OTIO's `AnyDictionary` is a `std::map`). Integers stay
//! integers and floats stay floats. `NaN`, `Infinity` and `-Infinity` (and `Inf`) are read, and
//! written as bare tokens, as the reference writer does. Numbers are read exactly (OTIO's reader
//! can be one unit in the last place off on long decimals). Numbers are formatted like RapidJSON's writer:
//! `24.0`, `0.00001`, `3e-7`, `1e21`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::error::{Error, ErrorKind, Result};

/// A dictionary sorted by key, as OTIO's `AnyDictionary`.
pub type Dict = BTreeMap<String, Value>;

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    /// An integer above `i64::MAX`.
    UInt(u64),
    Float(f64),
    String(String),
    Array(Vec<Value>),
    Object(Dict),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Any number as a float.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::UInt(u) => Some(*u as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// An integer, or a float holding a whole number that fits.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::UInt(u) => i64::try_from(*u).ok(),
            Value::Float(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < 9.2e18 => Some(*f as i64),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&Dict> {
        match self {
            Value::Object(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// The `OTIO_SCHEMA` of an object, if it has one.
    pub fn schema(&self) -> Option<&str> {
        self.as_object().and_then(|d| d.get("OTIO_SCHEMA")).and_then(Value::as_str)
    }

    /// A short name of the value's type, for error messages.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) | Value::UInt(_) => "integer",
            Value::Float(_) => "float",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::Int(v as i64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::String(v.to_string())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::String(v)
    }
}
impl From<Dict> for Value {
    fn from(v: Dict) -> Self {
        Value::Object(v)
    }
}
impl From<Vec<Value>> for Value {
    fn from(v: Vec<Value>) -> Self {
        Value::Array(v)
    }
}

// ---------------------------------------------------------------------------------------------
// Reading

const MAX_DEPTH: usize = 512;

/// Parses JSON text, accepting the `NaN`, `Infinity` and `-Infinity` tokens OTIO writes. A UTF-8
/// byte order mark is skipped.
pub fn parse(text: &str) -> Result<Value> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut p = Parser {
        s: text.as_bytes(),
        i: 0,
        line: 1,
    };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(p.err("text after the end of the document"));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    line: usize,
}

impl Parser<'_> {
    fn err(&self, what: &str) -> Error {
        Error::new(ErrorKind::Json, format!("{what} (line {})", self.line))
    }

    fn ws(&mut self) {
        while let Some(&c) = self.s.get(self.i) {
            match c {
                b'\n' => self.line += 1,
                b' ' | b'\t' | b'\r' => {}
                _ => break,
            }
            self.i += 1;
        }
    }

    fn eat(&mut self, lit: &str) -> bool {
        if self.s[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err(self.err("nested too deeply"));
        }
        match self.s.get(self.i) {
            None => Err(self.err("unexpected end of the document")),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b't') if self.eat("true") => Ok(Value::Bool(true)),
            Some(b'f') if self.eat("false") => Ok(Value::Bool(false)),
            Some(b'n') if self.eat("null") => Ok(Value::Null),
            Some(b'N') if self.eat("NaN") => Ok(Value::Float(f64::NAN)),
            Some(b'I') if self.eat("Infinity") || self.eat("Inf") => Ok(Value::Float(f64::INFINITY)),
            Some(b'-') if self.eat("-Infinity") || self.eat("-Inf") => Ok(Value::Float(f64::NEG_INFINITY)),
            Some(b'-') if self.eat("-NaN") => Ok(Value::Float(f64::NAN)),
            Some(c) if *c == b'-' || c.is_ascii_digit() => self.number(),
            Some(_) => Err(self.err("expected a value")),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value> {
        self.i += 1;
        let mut d = Dict::new();
        self.ws();
        if self.eat("}") {
            return Ok(Value::Object(d));
        }
        loop {
            self.ws();
            if self.s.get(self.i) != Some(&b'"') {
                return Err(self.err("expected a key in quotes"));
            }
            let k = self.string()?;
            self.ws();
            if !self.eat(":") {
                return Err(self.err("expected ':' after a key"));
            }
            self.ws();
            let v = self.value(depth + 1)?;
            d.insert(k, v);
            self.ws();
            if self.eat(",") {
                continue;
            }
            if self.eat("}") {
                return Ok(Value::Object(d));
            }
            return Err(self.err("expected ',' or '}' in an object"));
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value> {
        self.i += 1;
        let mut a = Vec::new();
        self.ws();
        if self.eat("]") {
            return Ok(Value::Array(a));
        }
        loop {
            self.ws();
            a.push(self.value(depth + 1)?);
            self.ws();
            if self.eat(",") {
                continue;
            }
            if self.eat("]") {
                return Ok(Value::Array(a));
            }
            return Err(self.err("expected ',' or ']' in an array"));
        }
    }

    fn hex4(&mut self) -> Result<u32> {
        let h = self.s.get(self.i..self.i + 4).ok_or_else(|| self.err("short \\u escape"))?;
        let h = std::str::from_utf8(h).map_err(|_| self.err("bad \\u escape"))?;
        let v = u32::from_str_radix(h, 16).map_err(|_| self.err("bad \\u escape"))?;
        self.i += 4;
        Ok(v)
    }

    fn string(&mut self) -> Result<String> {
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else {
                return Err(self.err("unterminated string"));
            };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else {
                        return Err(self.err("unterminated escape"));
                    };
                    self.i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) {
                                if !self.eat("\\u") {
                                    return Err(self.err("lone high surrogate"));
                                }
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err(self.err("bad low surrogate"));
                                }
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                            } else if (0xDC00..0xE000).contains(&cp) {
                                return Err(self.err("lone low surrogate"));
                            }
                            let ch = char::from_u32(cp).ok_or_else(|| self.err("bad code point"))?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err(self.err("unknown escape")),
                    }
                }
                b'\n' => return Err(self.err("newline inside a string")),
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| self.err("string is not UTF-8"))
    }

    fn number(&mut self) -> Result<Value> {
        let start = self.i;
        if self.s[self.i] == b'-' {
            self.i += 1;
        }
        let digits = |p: &mut Self| {
            let a = p.i;
            while p.s.get(p.i).is_some_and(u8::is_ascii_digit) {
                p.i += 1;
            }
            p.i - a
        };
        if digits(self) == 0 {
            return Err(self.err("expected digits"));
        }
        let mut float = false;
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            float = true;
            if digits(self) == 0 {
                return Err(self.err("expected digits after '.'"));
            }
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            float = true;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if digits(self) == 0 {
                return Err(self.err("expected digits in an exponent"));
            }
        }
        let text = std::str::from_utf8(&self.s[start..self.i]).expect("ascii");
        if !float {
            if let Ok(i) = text.parse::<i64>() {
                return Ok(Value::Int(i));
            }
            if let Ok(u) = text.parse::<u64>() {
                return Ok(Value::UInt(u));
            }
        }
        text.parse::<f64>().map(Value::Float).map_err(|_| self.err("bad number"))
    }
}

// ---------------------------------------------------------------------------------------------
// Writing

/// A JSON tree whose objects keep the order their keys were written in: OTIO writes a schema's
/// fields in a fixed order, and sorts plain dictionaries.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    String(String),
    Array(Vec<Out>),
    Object(Vec<(String, Out)>),
}

impl Out {
    /// Sorts every object's keys, recursively: how OTIO writes an object it had to downgrade.
    pub fn sorted(self) -> Out {
        match self {
            Out::Array(a) => Out::Array(a.into_iter().map(Out::sorted).collect()),
            Out::Object(mut o) => {
                o.sort_by(|a, b| a.0.cmp(&b.0));
                Out::Object(o.into_iter().map(|(k, v)| (k, v.sorted())).collect())
            }
            v => v,
        }
    }

    /// Back to a plain value (objects sorted).
    pub fn into_value(self) -> Value {
        match self {
            Out::Null => Value::Null,
            Out::Bool(b) => Value::Bool(b),
            Out::Int(i) => Value::Int(i),
            Out::UInt(u) => Value::UInt(u),
            Out::Float(f) => Value::Float(f),
            Out::String(s) => Value::String(s),
            Out::Array(a) => Value::Array(a.into_iter().map(Out::into_value).collect()),
            Out::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, v.into_value())).collect()),
        }
    }
}

/// Writes `v` as JSON. `indent` 0 writes it compact, on one line; otherwise each level is
/// indented by that many spaces (OTIO's default is 4). No newline at the end, as OTIO.
pub fn write(v: &Out, indent: usize) -> String {
    let mut s = String::new();
    write_into(&mut s, v, indent, 0);
    s
}

fn newline(s: &mut String, indent: usize, level: usize) {
    s.push('\n');
    for _ in 0..indent * level {
        s.push(' ');
    }
}

fn write_into(s: &mut String, v: &Out, indent: usize, level: usize) {
    match v {
        Out::Null => s.push_str("null"),
        Out::Bool(b) => s.push_str(if *b { "true" } else { "false" }),
        Out::Int(i) => {
            let _ = write!(s, "{i}");
        }
        Out::UInt(u) => {
            let _ = write!(s, "{u}");
        }
        Out::Float(f) => s.push_str(&format_double(*f)),
        Out::String(t) => write_string(s, t),
        Out::Array(a) => {
            s.push('[');
            for (n, x) in a.iter().enumerate() {
                if n > 0 {
                    s.push(',');
                }
                if indent > 0 {
                    newline(s, indent, level + 1);
                }
                write_into(s, x, indent, level + 1);
            }
            if indent > 0 && !a.is_empty() {
                newline(s, indent, level);
            }
            s.push(']');
        }
        Out::Object(o) => {
            s.push('{');
            for (n, (k, x)) in o.iter().enumerate() {
                if n > 0 {
                    s.push(',');
                }
                if indent > 0 {
                    newline(s, indent, level + 1);
                }
                write_string(s, k);
                s.push(':');
                if indent > 0 {
                    s.push(' ');
                }
                write_into(s, x, indent, level + 1);
            }
            if indent > 0 && !o.is_empty() {
                newline(s, indent, level);
            }
            s.push('}');
        }
    }
}

/// A string as RapidJSON escapes it: quotes, backslashes and control characters only; control
/// characters without a short escape as `\u00XX` in upper case.
fn write_string(s: &mut String, t: &str) {
    s.push('"');
    for c in t.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\u{8}' => s.push_str("\\b"),
            '\u{c}' => s.push_str("\\f"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(s, "\\u{:04X}", c as u32);
            }
            c => s.push(c),
        }
    }
    s.push('"');
}

/// A double as RapidJSON's writer formats it: the shortest digits that read back the same, laid
/// out by its `Prettify` (always with a decimal point or an exponent).
pub fn format_double(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let mut out = String::new();
    if v < 0.0 {
        out.push('-');
    }
    // Rust's `{:e}` gives the shortest round-tripping digits: "1.2345e20", "3e-7".
    let e = format!("{:e}", v.abs());
    let (mant, exp) = e.split_once('e').expect("exponent");
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let exp: i32 = exp.parse().expect("exponent digits");
    let length = digits.len() as i32;
    let kk = exp + 1; // 10^(kk-1) <= v < 10^kk
    let k = kk - length;
    if (0..).contains(&k) && kk <= 21 {
        out.push_str(&digits);
        for _ in 0..k {
            out.push('0');
        }
        out.push_str(".0");
    } else if 0 < kk && kk <= 21 {
        out.push_str(&digits[..kk as usize]);
        out.push('.');
        out.push_str(&digits[kk as usize..]);
    } else if -6 < kk && kk <= 0 {
        out.push_str("0.");
        for _ in 0..-kk {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        out.push_str(&digits[..1]);
        if length > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        let _ = write!(out, "{}", kk - 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_as_rapidjson() {
        for (v, s) in [
            (24.0, "24.0"),
            (0.1, "0.1"),
            (1e-5, "0.00001"),
            (3e-7, "3e-7"),
            (1e21, "1e21"),
            (123456789012345680000.0, "123456789012345680000.0"),
            (1e300, "1e300"),
            (-0.0, "-0.0"),
            (0.0, "0.0"),
            (12345.678, "12345.678"),
            (24000.0 / 1001.0, "23.976023976023978"),
            (-2.5, "-2.5"),
            (1.5e-10, "1.5e-10"),
            (f64::NAN, "NaN"),
            (f64::NEG_INFINITY, "-Infinity"),
        ] {
            assert_eq!(format_double(v), s, "{v}");
        }
    }

    #[test]
    fn parse_and_write_back() {
        let v = parse(r#"{"b": [1, 2.5, null, true, "é\u0001/\""], "a": NaN, "c": -Infinity, "d": 18446744073709551615}"#).unwrap();
        let d = v.as_object().unwrap();
        assert_eq!(d.keys().collect::<Vec<_>>(), ["a", "b", "c", "d"]);
        assert!(d["a"].as_f64().unwrap().is_nan());
        assert_eq!(d["d"], Value::UInt(u64::MAX));
        let s = write(&Out::String("é\u{1}/\"\n".into()), 4);
        assert_eq!(s, r#""é\u0001/\"\n""#);
    }

    #[test]
    fn layout() {
        let o = Out::Object(vec![
            ("a".into(), Out::Array(vec![])),
            ("b".into(), Out::Array(vec![Out::Int(1)])),
            ("c".into(), Out::Object(vec![])),
        ]);
        assert_eq!(write(&o, 4), "{\n    \"a\": [],\n    \"b\": [\n        1\n    ],\n    \"c\": {}\n}");
        assert_eq!(write(&o, 0), r#"{"a":[],"b":[1],"c":{}}"#);
    }

    #[test]
    fn refuses_bad_json() {
        for bad in ["", "{", "[1,]", "{\"a\" 1}", "01x", "\"\\q\"", "[1] 2"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
