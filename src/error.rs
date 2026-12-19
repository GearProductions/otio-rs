//! Errors: a kind with a stable code, and a message that names what failed.

use std::fmt;

/// What went wrong. [`ErrorKind::code`] gives a stable snake_case name for scripts and agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// The text is not JSON.
    Json,
    /// A required field is missing.
    KeyNotFound,
    /// A field holds the wrong type.
    TypeMismatch,
    /// A schema version this library cannot read or write.
    UnsupportedSchemaVersion,
    /// An object's schema has no timing this library understands.
    UnknownSchema,
    /// The operation does not apply to this object.
    NotImplemented,
    IllegalIndex,
    /// A path that does not lead to an object.
    NotAChild,
    InvalidTimecodeRate,
    InvalidTimecodeString,
    TimecodeRateMismatch,
    InvalidRateForDropFrameTimecode,
    NegativeValue,
    InvalidTimeString,
    InvalidTimeRange,
    CannotComputeAvailableRange,
    CannotTrimTransition,
    /// An edit that would leave the timeline in a state OTIO cannot represent.
    InvalidEdit,
    /// An edit found no item where it needed one: nothing plays at the time, or a transition
    /// does. OTIO's `NOT_AN_ITEM`.
    NotAnItem,
    /// A fill found no gap at the time. OTIO's `NOT_A_GAP`.
    NotAGap,
    Io,
}

impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            ErrorKind::Json => "json",
            ErrorKind::KeyNotFound => "key_not_found",
            ErrorKind::TypeMismatch => "type_mismatch",
            ErrorKind::UnsupportedSchemaVersion => "unsupported_schema_version",
            ErrorKind::UnknownSchema => "unknown_schema",
            ErrorKind::NotImplemented => "not_implemented",
            ErrorKind::IllegalIndex => "illegal_index",
            ErrorKind::NotAChild => "not_a_child",
            ErrorKind::InvalidTimecodeRate => "invalid_timecode_rate",
            ErrorKind::InvalidTimecodeString => "invalid_timecode_string",
            ErrorKind::TimecodeRateMismatch => "timecode_rate_mismatch",
            ErrorKind::InvalidRateForDropFrameTimecode => "invalid_rate_for_drop_frame_timecode",
            ErrorKind::NegativeValue => "negative_value",
            ErrorKind::InvalidTimeString => "invalid_time_string",
            ErrorKind::InvalidTimeRange => "invalid_time_range",
            ErrorKind::CannotComputeAvailableRange => "cannot_compute_available_range",
            ErrorKind::CannotTrimTransition => "cannot_trim_transition",
            ErrorKind::InvalidEdit => "invalid_edit",
            ErrorKind::NotAnItem => "not_an_item",
            ErrorKind::NotAGap => "not_a_gap",
            ErrorKind::Io => "io",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Error {
            kind,
            message: message.into(),
        }
    }

    /// The same error, its message prefixed with where it happened.
    pub fn at(mut self, place: impl fmt::Display) -> Self {
        self.message = format!("{place}: {}", self.message);
        self
    }

    pub fn code(&self) -> &'static str {
        self.kind.code()
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message, self.kind.code())
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
