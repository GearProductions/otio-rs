//! Editing: overwrite, insert, trim, slice, slip, slide, ripple, roll, fill and remove. Ported
//! from OpenTimelineIO's `algo/editAlgorithm` as it stands on OpenTimelineIO's main branch at
//! 8d601ce, before 0.19: no released OpenTimelineIO has these algorithms yet. The results are
//! those upstream's own tests expect (`tests/edit.rs` carries every one of them).
//!
//! Each edit changes a track or stack in place. An item inside it is named by its child index.
//! An edit that is refused returns an error and leaves the composition as it was.
//!
//! Where this differs from upstream (each is listed in `KNOWN` in `tests/edit.rs`):
//! - An edit that finds nothing to work on returns an error instead of doing nothing: no item at
//!   the time, no gap to fill, the first item asked to slide, a slide that would use up the item
//!   before it, a time that falls inside a nested track or stack.
//! - Slide and roll refuse to lengthen or shorten a transition next to the item (upstream
//!   dereferences a null item there).
//! - `fill` with [`ReferencePoint::Fit`] is refused.
//! - An edit that would give an item a negative duration is refused.
//! - An item whose range cannot be computed (no source range and no available range) is refused;
//!   upstream carries on with an empty range.

use crate::compose::{Composition, trimmed_range_of_child};
use crate::error::{Error, ErrorKind, Result};
use crate::schema::*;
use crate::time::{RationalTime, TimeRange};

/// How [`fill`] fits an item to the gap it fills (a 3 or 4 point edit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ReferencePoint {
    /// The item keeps its own duration, and overwrites past the gap's end when it is longer.
    #[default]
    Source,
    /// The item is trimmed to the gap: its source range cut to the gap's source range and to the
    /// time left in the gap after the fill time.
    Sequence,
    /// Upstream fits the item to the gap with a time warp. Refused here: see [`fill`].
    Fit,
}

/// A track or stack an edit can change.
pub trait CompositionMut: Composition + Clone {
    fn child_list_mut(&mut self) -> &mut Vec<Composable>;
}

impl CompositionMut for Track {
    fn child_list_mut(&mut self) -> &mut Vec<Composable> {
        &mut self.children
    }
}

impl CompositionMut for Stack {
    fn child_list_mut(&mut self) -> &mut Vec<Composable> {
        &mut self.children
    }
}

// ---------------------------------------------------------------------------------------------
// Helpers

/// Upstream's `isEqual(x, 0.0)`: the smallest step resolvable at a million seconds.
const DOUBLE_EPSILON: f64 = 5.82077e-11;

fn is_zero(v: f64) -> bool {
    v.abs() <= DOUBLE_EPSILON
}

fn show(t: RationalTime) -> String {
    format!("{}@{}", t.value(), t.rate())
}

fn show_range(r: TimeRange) -> String {
    format!("{} for {}", show(r.start_time()), show(r.duration()))
}

fn describe(c: &Composable) -> String {
    format!("{} '{}'", c.schema_name(), c.name())
}

fn edit_error(kind: ErrorKind, op: &str, message: impl std::fmt::Display) -> Error {
    Error::new(kind, format!("{op}: {message}"))
}

/// Runs an edit on a copy, and keeps the copy only when the edit succeeds.
fn atomically<C: CompositionMut>(composition: &mut C, edit: impl FnOnce(&mut C) -> Result<()>) -> Result<()> {
    let mut work = composition.clone();
    edit(&mut work)?;
    *composition = work;
    Ok(())
}

/// Refuses anything but an item (a transition or an object of unknown schema).
fn check_item(c: &Composable, op: &str, role: &str) -> Result<()> {
    if c.item().is_none() {
        return Err(edit_error(ErrorKind::NotAnItem, op, format!("{role} is {}, not an item", describe(c))));
    }
    Ok(())
}

/// The child at `index`, which must be an item.
fn item_child<'a, C: Composition>(c: &'a C, index: usize, op: &str) -> Result<&'a Composable> {
    let children = c.child_list();
    let child = children.get(index).ok_or_else(|| {
        edit_error(
            ErrorKind::NotAChild,
            op,
            format!("there is no child {index} (the composition has {})", children.len()),
        )
    })?;
    check_item(child, op, &format!("child {index}"))?;
    Ok(child)
}

/// Sets an item's source range; a negative duration is refused.
fn set_range(child: &mut Composable, range: TimeRange, op: &str) -> Result<()> {
    if range.duration().value() < 0.0 {
        return Err(edit_error(
            ErrorKind::InvalidEdit,
            op,
            format!("{} would last {}, a negative duration", describe(child), show(range.duration())),
        ));
    }
    let what = describe(child);
    child
        .item_mut()
        .ok_or_else(|| edit_error(ErrorKind::NotAnItem, op, format!("{what} is not an item")))?
        .source_range = Some(range);
    Ok(())
}

/// What the item offers; an empty range when it cannot say (as upstream, which asks without an
/// error status).
fn available_or_empty(c: &Composable) -> TimeRange {
    c.available_range().unwrap_or_default()
}

/// A gap whose source range is `range`.
fn gap(range: TimeRange) -> Composable {
    let mut g = Gap::new(range.duration());
    g.item.source_range = Some(range);
    Composable::Gap(g)
}

/// A gap of `duration` starting at 0.
fn gap_of(duration: RationalTime) -> Composable {
    gap(TimeRange::new(RationalTime::new(0.0, duration.rate()), duration))
}

fn is_gap(c: &Composable) -> bool {
    matches!(c, Composable::Gap(_))
}

/// Carries a linear time warp (a freeze frame is one).
fn has_time_warp(c: &Composable) -> bool {
    c.item().is_some_and(|d| {
        d.effects.iter().any(|e| {
            matches!(
                e,
                Effect::Known(EffectData {
                    kind: EffectKind::LinearTimeWarp | EffectKind::FreezeFrame,
                    ..
                })
            )
        })
    })
}

/// Child `index`'s range in the composition, cut to its source range.
fn range_in<C: Composition>(c: &C, index: usize, op: &str) -> Result<TimeRange> {
    trimmed_range_of_child(c, index)?.ok_or_else(|| {
        edit_error(
            ErrorKind::InvalidTimeRange,
            op,
            format!("{} is outside the composition's source range", describe(&c.child_list()[index])),
        )
    })
}

/// What plays at a time, by upstream's deep `child_at_time`, which must land on a child.
enum AtTime {
    Item(usize),
    NotAnItem(usize),
    Nothing,
}

fn at_time<C: Composition>(c: &C, time: RationalTime, op: &str) -> Result<AtTime> {
    match c.child_at_time(time, false)?.as_slice() {
        [] => Ok(AtTime::Nothing),
        [i] if c.child_list()[*i].item().is_some() => Ok(AtTime::Item(*i)),
        [i] => Ok(AtTime::NotAnItem(*i)),
        [i, ..] => Err(edit_error(
            ErrorKind::NotAChild,
            op,
            format!(
                "what plays at {} is inside {} (child {i}); edit that composition instead",
                show(time),
                describe(&c.child_list()[*i])
            ),
        )),
    }
}

fn no_item<C: Composition>(c: &C, at: AtTime, time: RationalTime, op: &str) -> Error {
    let what = match at {
        AtTime::NotAnItem(i) => format!("{} (child {i}) plays at {}, not an item", describe(&c.child_list()[i]), show(time)),
        _ => match c.trimmed_range() {
            Ok(r) => format!("no item plays at {} (the composition runs {})", show(time), show_range(r)),
            Err(_) => format!("no item plays at {}", show(time)),
        },
    };
    edit_error(ErrorKind::NotAnItem, op, what)
}

/// Removes the transitions whose range meets `range`.
fn remove_transitions_in<C: CompositionMut>(c: &mut C, range: TimeRange) -> Result<()> {
    let found: Vec<usize> = c
        .children_in_range(range)?
        .into_iter()
        .filter(|&i| matches!(c.child_list()[i], Composable::Transition(_)))
        .collect();
    for &i in found.iter().rev() {
        c.child_list_mut().remove(i);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Edits

/// Overwrites `range` of the composition (in its time) with `item`.
///
/// ```text
/// | A | B |  ->  |A| C |B|
///   ^   ^
///   | C |
/// ```
///
/// Items partly in the range are trimmed and items wholly in it are removed; the item is cut to
/// the range's duration. A range inside a single item splits it in two around the new item; there
/// the new item keeps its own duration when it is shorter than the range, and keeps it in any case
/// when it carries a linear time warp and replaces a gap. A range that starts at or after the end
/// appends the item, after a fill (`fill_template`, else a gap) for the hole; a range that ends
/// before the start puts it first, before a fill for the hole. With `remove_transitions`, the
/// transitions meeting the range are removed first. Refuses an item or fill template that is not
/// an item, and a range in which no item plays.
pub fn overwrite<C: CompositionMut>(
    composition: &mut C,
    item: Composable,
    range: TimeRange,
    remove_transitions: bool,
    fill_template: Option<Composable>,
) -> Result<()> {
    const OP: &str = "overwrite";
    check_item(&item, OP, "the item to place")?;
    if let Some(f) = &fill_template {
        check_item(f, OP, "the fill template")?;
    }
    atomically(composition, |c| overwrite_in(c, item, range, remove_transitions, fill_template))
}

fn overwrite_in<C: CompositionMut>(
    c: &mut C,
    mut item: Composable,
    range: TimeRange,
    remove_transitions: bool,
    fill_template: Option<Composable>,
) -> Result<()> {
    const OP: &str = "overwrite";
    let composition_range = c.trimmed_range()?;
    let start_time = range.start_time();
    if start_time >= composition_range.end_time_exclusive() {
        // Past the end: a fill for the hole, then the item.
        let fill_duration = start_time - composition_range.end_time_exclusive();
        if !is_zero(fill_duration.value()) {
            c.child_list_mut().push(fill_template.unwrap_or_else(|| gap_of(fill_duration)));
        }
        c.child_list_mut().push(item);
        return Ok(());
    }
    if start_time < composition_range.start_time() && range.end_time_exclusive() < composition_range.start_time() {
        // Before the start: the item, then a fill for the hole.
        let fill_duration = composition_range.start_time() - start_time - range.duration();
        if !is_zero(fill_duration.value()) {
            c.child_list_mut().insert(0, fill_template.unwrap_or_else(|| gap_of(fill_duration)));
        }
        c.child_list_mut().insert(0, item);
        return Ok(());
    }

    if remove_transitions {
        remove_transitions_in(c, range)?;
    }
    let mut items: Vec<usize> = c
        .children_in_range(range)?
        .into_iter()
        .filter(|&i| c.child_list()[i].item().is_some())
        .collect();
    let Some(&front) = items.first() else {
        return Err(edit_error(ErrorKind::NotAnItem, OP, format!("no item plays in {}", show_range(range))));
    };
    let item_range = range_in(c, front, OP)?;

    if items.len() == 1 && item_range.contains_range(range, 0.0) {
        // Inside one item: split it around the new one.
        let first_item = c.child_list()[front].clone();
        let is_fill_fit = is_gap(&first_item) && has_time_warp(&item);
        let first_duration = range.start_time() - item_range.start_time();
        let second_duration = item_range.duration() - range.duration() - first_duration;
        let trimmed = first_item.trimmed_range()?;
        let mut insert_index = front;
        if is_zero(first_duration.value()) {
            c.child_list_mut().remove(front);
        } else {
            set_range(&mut c.child_list_mut()[front], TimeRange::new(trimmed.start_time(), first_duration), OP)?;
            insert_index += 1;
        }
        let own = item.trimmed_range()?;
        if range.duration() < own.duration() && !is_fill_fit {
            set_range(&mut item, TimeRange::new(own.start_time(), range.duration()), OP)?;
        }
        c.child_list_mut().insert(insert_index, item);
        if !is_zero(second_duration.value()) {
            let mut second = first_item;
            let start = trimmed.start_time() + first_duration + range.duration();
            set_range(&mut second, TimeRange::new(start, second_duration), OP)?;
            c.child_list_mut().insert(insert_index + 1, second);
        }
        return Ok(());
    }

    // Across items: trim the first and last where partly overwritten, remove the rest.
    let mut insert_index = front;
    let mut first_partial = None;
    if item_range.start_time() < range.start_time() {
        let trimmed = c.child_list()[front].trimmed_range()?;
        first_partial = Some(TimeRange::new(trimmed.start_time(), range.start_time() - item_range.start_time()));
        insert_index += 1;
    }
    let back = *items.last().expect("not empty");
    let item_range = range_in(c, back, OP)?;
    let mut last_partial = None;
    if item_range.end_time_inclusive() > range.end_time_inclusive() {
        let trimmed = c.child_list()[back].trimmed_range()?;
        last_partial = Some(if items.len() == 1 {
            let mut duration = item_range.end_time_inclusive() - range.end_time_inclusive();
            duration += range.start_time();
            TimeRange::new(trimmed.start_time() + range.duration(), duration)
        } else {
            let overwritten = range.end_time_exclusive() - item_range.start_time();
            TimeRange::new(trimmed.start_time() + overwritten, trimmed.duration() - overwritten)
        });
    }
    if let Some(r) = first_partial {
        set_range(&mut c.child_list_mut()[front], r, OP)?;
        items.remove(0);
    }
    if let Some(r) = last_partial {
        // Upstream reads past an empty list here (one item, trimmed at both ends); refused.
        let Some(back) = items.pop() else {
            return Err(edit_error(
                ErrorKind::InvalidEdit,
                OP,
                format!("{} would be trimmed at both ends without being split", show_range(range)),
            ));
        };
        set_range(&mut c.child_list_mut()[back], r, OP)?;
    }
    for &i in items.iter().rev() {
        c.child_list_mut().remove(i);
    }
    let own = item.trimmed_range()?;
    set_range(&mut item, TimeRange::new(own.start_time(), range.duration()), OP)?;
    c.child_list_mut().insert(insert_index, item);
    Ok(())
}

/// Inserts `item` at `time` (the composition's time), splitting the item playing there; the
/// composition becomes longer by the item's duration.
///
/// ```text
/// |     A     | B |  ->  | A | C | A | B |
///       ^
///     | C |
/// ```
///
/// At the start of an item, the new one goes before it. A time at or after the end appends the
/// item, after a fill (`fill_template`, else a gap) for any hole; a time before the start puts it
/// first. With `remove_transitions`, the transitions meeting the frame at `time` are removed
/// first. Refuses an item or fill template that is not an item, a time inside the composition at
/// which no item plays (a transition kept there), and a time inside a nested track or stack.
pub fn insert<C: CompositionMut>(
    composition: &mut C,
    item: Composable,
    time: RationalTime,
    remove_transitions: bool,
    fill_template: Option<Composable>,
) -> Result<()> {
    const OP: &str = "insert";
    check_item(&item, OP, "the item to insert")?;
    if let Some(f) = &fill_template {
        check_item(f, OP, "the fill template")?;
    }
    atomically(composition, |c| {
        if remove_transitions {
            remove_transitions_in(c, TimeRange::new(time, RationalTime::new(1.0, time.rate())))?;
        }
        let composition_range = c.trimmed_range()?;
        let index = match at_time(c, time, OP)? {
            AtTime::Item(i) => i,
            at => {
                if time >= composition_range.end_time_exclusive() {
                    let fill_duration = time - composition_range.end_time_exclusive();
                    if !is_zero(fill_duration.value()) {
                        c.child_list_mut().push(fill_template.unwrap_or_else(|| gap_of(fill_duration)));
                    }
                    c.child_list_mut().push(item);
                    return Ok(());
                }
                if time < composition_range.start_time() {
                    c.child_list_mut().insert(0, item);
                    return Ok(());
                }
                return Err(no_item(c, at, time, OP));
            }
        };
        let range = c.trimmed_range_of_child_at_index(index)?;
        let original = c.child_list()[index].clone();
        let first = TimeRange::new(original.trimmed_range()?.start_time(), time - range.start_time());
        let split = !is_zero(first.duration().value());
        let mut insert_index = index;
        if split {
            set_range(&mut c.child_list_mut()[index], first, OP)?;
            insert_index += 1;
        }
        c.child_list_mut().insert(insert_index, item);
        if split {
            let second_range = TimeRange::new(first.end_time_exclusive(), range.end_time_exclusive() - time);
            if !is_zero(second_range.duration().value()) {
                let mut second = original;
                set_range(&mut second, second_range, OP)?;
                c.child_list_mut().insert(insert_index + 1, second);
            }
        }
        Ok(())
    })
}

/// Moves the start of child `index` by `delta_in` and its end by `delta_out` (source time),
/// without moving any other item.
///
/// ```text
/// |    A    | B | C |  ->  |  A  |FILL| B | C |
///        <--*
/// ```
///
/// A gap next to the item gives or takes the time. Otherwise, time the item gives up is filled
/// (`fill_template` the first time, a gap after that), and a delta that would push into the
/// neighbouring item is ignored, as is a later end for the last item. The first item's start
/// moves freely. Refuses an index that is not an item, and a trim that would leave the item or a
/// neighbouring gap with a negative duration.
pub fn trim<C: CompositionMut>(
    composition: &mut C,
    index: usize,
    delta_in: RationalTime,
    delta_out: RationalTime,
    fill_template: Option<Composable>,
) -> Result<()> {
    const OP: &str = "trim";
    item_child(composition, index, OP)?;
    if let Some(f) = &fill_template {
        check_item(f, OP, "the fill template")?;
    }
    atomically(composition, |c| {
        let mut template = fill_template;
        let range = c.child_list()[index].trimmed_range()?;
        let mut start_time = range.start_time();
        let mut end_time_exclusive = range.end_time_exclusive();
        let mut index_now = index;
        if delta_out.value() != 0.0 {
            let next = index + 1;
            if next < c.child_list().len() {
                if is_gap(&c.child_list()[next]) {
                    end_time_exclusive += delta_out;
                    let gap_range = c.child_list()[next].trimmed_range()?;
                    let r = TimeRange::new(gap_range.start_time(), gap_range.duration() - delta_out);
                    set_range(&mut c.child_list_mut()[next], r, OP)?;
                } else if delta_out.value() < 0.0 {
                    end_time_exclusive += delta_out;
                    let fill = template.take().unwrap_or_else(|| gap_of(-delta_out));
                    c.child_list_mut().insert(next, fill);
                }
            }
        }
        // The start after the end, since a fill before the item moves its index.
        if delta_in.value() != 0.0 {
            let previous_is_gap = index > 0 && is_gap(&c.child_list()[index - 1]);
            if previous_is_gap {
                start_time += delta_in;
                let gap_range = c.child_list()[index - 1].trimmed_range()?;
                let r = TimeRange::new(gap_range.start_time(), gap_range.duration() + delta_in);
                set_range(&mut c.child_list_mut()[index - 1], r, OP)?;
            } else if index > 0 && delta_in.value() > 0.0 {
                start_time += delta_in;
                let fill = template.take().unwrap_or_else(|| gap_of(delta_in));
                c.child_list_mut().insert(index, fill);
                index_now += 1;
            } else if index == 0 {
                start_time += delta_in;
            }
        }
        let new_range = TimeRange::range_from_start_end_time(start_time, end_time_exclusive);
        set_range(&mut c.child_list_mut()[index_now], new_range, OP)
    })
}

/// Cuts the item playing at `time` (the composition's time) in two.
///
/// ```text
/// | A | B |  ->  |A|A| B |
///   ^
/// ```
///
/// A time at the start of an item changes nothing (the cut is already there). In a track, a
/// transition next to the item that spans the time is removed with `remove_transitions`, and the
/// slice is refused without it. Refuses a time at which no item plays (past the end, or on a
/// transition) and a time inside a nested track or stack.
pub fn slice<C: CompositionMut>(composition: &mut C, time: RationalTime, remove_transitions: bool) -> Result<()> {
    const OP: &str = "slice";
    atomically(composition, |c| {
        let mut index = match at_time(c, time, OP)? {
            AtTime::Item(i) => i,
            at => return Err(no_item(c, at, time, OP)),
        };
        let range = c.trimmed_range_of_child_at_index(index)?;
        let duration = time - range.start_time();
        if is_zero(duration.value()) {
            return Ok(());
        }
        // The transitions either side that the cut falls in (after it first, as upstream).
        let mut transitions = Vec::new();
        if c.is_track() {
            for n in [Some(index + 1), index.checked_sub(1)].into_iter().flatten() {
                if matches!(c.child_list().get(n), Some(Composable::Transition(_))) && range_in(c, n, OP)?.contains(time) {
                    transitions.push(n);
                }
            }
        }
        if let Some(&n) = transitions.first() {
            if !remove_transitions {
                return Err(edit_error(
                    ErrorKind::CannotTrimTransition,
                    OP,
                    format!("{} falls inside {}", show(time), describe(&c.child_list()[n])),
                ));
            }
            transitions.sort_unstable_by(|a, b| b.cmp(a));
            for n in transitions {
                c.child_list_mut().remove(n);
                // Upstream keeps the old index here, which would put the second half one place
                // too far. It cannot happen: a time inside the transition before the item finds
                // that transition, not the item. Kept right regardless.
                if n < index {
                    index -= 1;
                }
            }
        }
        let first = TimeRange::new(c.child_list()[index].trimmed_range()?.start_time(), duration);
        set_range(&mut c.child_list_mut()[index], first, OP)?;
        let second_range = TimeRange::new(first.start_time() + first.duration(), range.duration() - first.duration());
        if !is_zero(second_range.duration().value()) {
            let mut second = c.child_list()[index].clone();
            set_range(&mut second, second_range, OP)?;
            c.child_list_mut().insert(index + 1, second);
        }
        Ok(())
    })
}

/// Moves which part of its media child `index` shows by `delta`, without changing its duration
/// or any other item.
///
/// ```text
/// |   A   |
///  <----->
/// ```
///
/// The source range is clamped to the media's available range when there is one. Refuses an
/// index that is not an item.
pub fn slip<C: CompositionMut>(composition: &mut C, index: usize, delta: RationalTime) -> Result<()> {
    const OP: &str = "slip";
    let child = item_child(composition, index, OP)?;
    let range = child.trimmed_range()?;
    let mut start_time = range.start_time() + delta;
    let available_range = available_or_empty(child);
    if !is_zero(available_range.duration().value()) {
        if start_time < available_range.start_time() {
            start_time = available_range.start_time();
        } else if start_time + range.duration() > available_range.end_time_exclusive() {
            let end_diff = start_time + range.duration() - available_range.end_time_exclusive();
            start_time -= end_diff;
        }
    }
    set_range(&mut composition.child_list_mut()[index], TimeRange::new(start_time, range.duration()), OP)
}

/// Moves child `index` later by `delta` (earlier when negative) by lengthening or shortening the
/// item before it; the items after it move with it.
///
/// ```text
/// | A | B | C |  ->  | A     | B | C |
///     *--->
/// ```
///
/// The item before is clamped to its media's available range when there is one. A delta of zero
/// changes nothing. Refuses an index that is not an item, the first item (nothing before it to
/// change), an item after a transition, and a delta that would use up the item before.
pub fn slide<C: CompositionMut>(composition: &mut C, index: usize, delta: RationalTime) -> Result<()> {
    const OP: &str = "slide";
    item_child(composition, index, OP)?;
    if delta.value() == 0.0 {
        return Ok(());
    }
    if index == 0 {
        return Err(edit_error(
            ErrorKind::InvalidEdit,
            OP,
            "child 0 is the first in the composition: there is no item before it to lengthen or shorten",
        ));
    }
    let previous = &composition.child_list()[index - 1];
    if previous.item().is_none() {
        return Err(edit_error(
            ErrorKind::InvalidEdit,
            OP,
            format!("child {index} follows {}, which cannot be lengthened or shortened", describe(previous)),
        ));
    }
    let range = previous.trimmed_range()?;
    let available_range = available_or_empty(previous);
    let mut offset = delta;
    if delta.value() < 0.0 {
        if range.duration() <= -delta {
            return Err(edit_error(
                ErrorKind::InvalidEdit,
                OP,
                format!(
                    "{} would leave {} (lasting {}) no duration",
                    show(delta),
                    describe(previous),
                    show(range.duration())
                ),
            ));
        }
    } else if !is_zero(available_range.duration().value()) && range.duration() + delta > available_range.duration() {
        offset = available_range.duration() - range.duration();
    }
    let new_range = TimeRange::new(range.start_time(), range.duration() + offset);
    set_range(&mut composition.child_list_mut()[index - 1], new_range, OP)
}

/// Moves the start of child `index` by `delta_in` and its end by `delta_out` (source time); the
/// items after it move with its end.
///
/// ```text
/// |   A   |   B   |  ->  | A |   B   |
///      <--*
/// ```
///
/// The start is clamped between 0 and one frame before the end; a later end is clamped to the
/// media's available duration when there is one. Refuses an index that is not an item, and an
/// end moved back past the start.
pub fn ripple<C: CompositionMut>(composition: &mut C, index: usize, delta_in: RationalTime, delta_out: RationalTime) -> Result<()> {
    const OP: &str = "ripple";
    let child = item_child(composition, index, OP)?;
    let range = child.trimmed_range()?;
    let mut start_time = range.start_time();
    let mut end_time_exclusive = range.end_time_exclusive();
    if delta_in.value() != 0.0 {
        let mut in_offset = delta_in;
        if start_time + delta_in < RationalTime::new(0.0, start_time.rate()) {
            in_offset = -start_time;
        } else if start_time + delta_in >= end_time_exclusive {
            in_offset = end_time_exclusive - start_time - RationalTime::new(1.0, start_time.rate());
        }
        start_time += in_offset;
    }
    if delta_out.value() != 0.0 {
        let mut out_offset = delta_out;
        if delta_out.value() > 0.0 {
            let available_range = available_or_empty(child);
            if !is_zero(available_range.duration().value()) && range.duration() + delta_out > available_range.duration() {
                out_offset = available_range.duration() - range.duration();
            }
        }
        end_time_exclusive += out_offset;
    }
    let new_range = TimeRange::range_from_start_end_time(start_time, end_time_exclusive);
    set_range(&mut composition.child_list_mut()[index], new_range, OP)
}

/// Moves the start of child `index` by `delta_in` and its end by `delta_out` (source time),
/// changing the items either side to fit, so that nothing else moves and no item is added.
///
/// ```text
/// |   A   |   B   |  ->  | A |  B      |
///      <--*
/// ```
///
/// The start is clamped to 0, to leaving the item before one frame, and to the media's available
/// start; the end to leaving the item after one frame and to its media's available start. Refuses
/// an index that is not an item, and a delta that would change a transition beside the item.
pub fn roll<C: CompositionMut>(composition: &mut C, index: usize, delta_in: RationalTime, delta_out: RationalTime) -> Result<()> {
    const OP: &str = "roll";
    item_child(composition, index, OP)?;
    atomically(composition, |c| {
        let child = &c.child_list()[index];
        let range = child.trimmed_range()?;
        let available_range = available_or_empty(child);
        let mut start_time = range.start_time();
        let mut end_time_exclusive = range.end_time_exclusive();
        if delta_in.value() != 0.0 {
            let available_start_time = available_range.start_time();
            let mut in_offset = delta_in;
            if -in_offset > start_time {
                in_offset = -start_time;
            }
            if index > 0 {
                let previous = &c.child_list()[index - 1];
                neighbour_item(previous, index, "before", OP)?;
                let previous_range = previous.trimmed_range()?;
                let duration = previous_range.duration();
                // Leave the item before one frame.
                if duration <= -in_offset {
                    in_offset = RationalTime::new(1.0, duration.rate()) - duration;
                }
                let r = TimeRange::new(previous_range.start_time(), previous_range.duration() + in_offset);
                set_range(&mut c.child_list_mut()[index - 1], r, OP)?;
            }
            start_time += in_offset;
            if !is_zero(available_range.duration().value()) && start_time < available_start_time {
                start_time = available_start_time;
            }
        }
        if delta_out.value() != 0.0 {
            let next_index = index + 1;
            if next_index < c.child_list().len() {
                let next = &c.child_list()[next_index];
                neighbour_item(next, index, "after", OP)?;
                let next_range = next.trimmed_range()?;
                let next_available_range = available_or_empty(next);
                let mut next_start_time = next_range.start_time();
                let mut out_offset = delta_out;
                let mut next_available_start_time = RationalTime::new(0.0, next_start_time.rate());
                if !is_zero(next_available_range.duration().value()) {
                    next_available_start_time = next_available_range.start_time();
                }
                if next_start_time + out_offset < next_available_start_time {
                    out_offset = next_available_start_time - next_start_time;
                }
                // Leave the item after one frame.
                let next_duration = next_range.duration();
                if out_offset >= next_duration {
                    out_offset = next_duration - RationalTime::new(1.0, next_duration.rate());
                }
                end_time_exclusive += out_offset;
                next_start_time += out_offset;
                let r = TimeRange::new(next_start_time, next_duration - out_offset);
                set_range(&mut c.child_list_mut()[next_index], r, OP)?;
            }
        }
        let new_range = TimeRange::range_from_start_end_time(start_time, end_time_exclusive);
        set_range(&mut c.child_list_mut()[index], new_range, OP)
    })
}

fn neighbour_item(neighbour: &Composable, index: usize, side: &str, op: &str) -> Result<()> {
    if neighbour.item().is_none() {
        return Err(edit_error(
            ErrorKind::InvalidEdit,
            op,
            format!(
                "the child {side} child {index} is {}, which cannot be lengthened or shortened",
                describe(neighbour)
            ),
        ));
    }
    Ok(())
}

/// Places `item` into the gap playing at `track_time` (a 3 or 4 point edit), by overwriting from
/// `track_time`; transitions in the way are removed.
///
/// ```text
/// | A |GAP| B |  ->  | A | C | B |
///     ^   ^
///  C--| C |--C
/// ```
///
/// [`ReferencePoint::Source`] places the item whole: a longer item overwrites what follows the
/// gap. [`ReferencePoint::Sequence`] places it trimmed to the gap. Refuses an item that is not an
/// item, a time at which no gap plays, and [`ReferencePoint::Fit`]: upstream fits the item to the
/// gap by placing a new bare `Item` carrying a `LinearTimeWarp`, an object an OTIO file has no
/// schema for (and whose duration in the track ignores the warp), so this library does not
/// emulate it.
pub fn fill<C: CompositionMut>(composition: &mut C, item: Composable, track_time: RationalTime, reference_point: ReferencePoint) -> Result<()> {
    const OP: &str = "fill";
    check_item(&item, OP, "the item to place")?;
    if reference_point == ReferencePoint::Fit {
        return Err(edit_error(
            ErrorKind::NotImplemented,
            OP,
            "ReferencePoint::Fit places a bare Item with a LinearTimeWarp, which an OTIO file cannot hold; use Source or Sequence",
        ));
    }
    atomically(composition, |c| {
        let gap_index = match c.child_at_time(track_time, true)?.first() {
            Some(&i) if is_gap(&c.child_list()[i]) => i,
            Some(&i) => {
                return Err(edit_error(
                    ErrorKind::NotAGap,
                    OP,
                    format!("{} (child {i}) plays at {}, not a gap", describe(&c.child_list()[i]), show(track_time)),
                ));
            }
            None => return Err(edit_error(ErrorKind::NotAGap, OP, format!("nothing plays at {}", show(track_time)))),
        };
        let clip_range = item.trimmed_range()?;
        let gap_range = c.child_list()[gap_index].trimmed_range()?;
        let gap_track_range = range_in(c, gap_index, OP)?;
        let mut duration = clip_range.duration();
        if reference_point == ReferencePoint::Sequence {
            let mut start_time = clip_range.start_time();
            let gap_start_time = gap_range.start_time();
            let mut track_item = item;
            // Trim the start and end to the gap's.
            if start_time < gap_start_time {
                duration -= gap_start_time - start_time;
                start_time = gap_start_time;
            }
            if clip_range.end_time_exclusive() > gap_range.end_time_exclusive() {
                duration = gap_range.end_time_exclusive() - start_time;
            }
            set_range(&mut track_item, TimeRange::new(start_time, duration), OP)?;
            if duration > gap_track_range.end_time_exclusive() - track_time {
                duration = gap_track_range.end_time_exclusive() - track_time;
            }
            return overwrite_in(c, track_item, TimeRange::new(track_time, duration), true, None);
        }
        overwrite_in(c, item, TimeRange::new(track_time, duration), true, None)
    })
}

/// Removes the item playing at `time` (the composition's time). With `fill`, its place is taken
/// by `fill_template`, else by a gap with the removed item's source range; without it, the items
/// after move up.
///
/// ```text
/// | A | C | B |  ->  | A |GAP| B |
///       ^
/// ```
///
/// Refuses a fill template that is not an item, a time at which no item plays (outside the
/// composition, or on a transition), and a time inside a nested track or stack.
pub fn remove<C: CompositionMut>(composition: &mut C, time: RationalTime, fill: bool, fill_template: Option<Composable>) -> Result<()> {
    const OP: &str = "remove";
    if let Some(f) = &fill_template {
        check_item(f, OP, "the fill template")?;
    }
    let index = match at_time(composition, time, OP)? {
        AtTime::Item(i) => i,
        at => return Err(no_item(composition, at, time, OP)),
    };
    let item_range = composition.child_list()[index].trimmed_range()?;
    let children = composition.child_list_mut();
    children.remove(index);
    if fill {
        children.insert(index, fill_template.unwrap_or_else(|| gap(item_range)));
    }
    Ok(())
}
