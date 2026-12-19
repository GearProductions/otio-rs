//! Timing: where each item sits in its track or stack, how a time maps from one item to another,
//! what plays at a time, and the flatten and trim algorithms. Ported from OpenTimelineIO's
//! `Item`, `Composition`, `Track`, `Stack`, `stackAlgorithm` and `trackAlgorithm`, with the
//! same results.
//!
//! Items are addressed by a path of child indices from a root track or stack: `[1, 3]` is the
//! fourth child of the root's second child. A timeline's root is its `tracks` stack.

use crate::error::{Error, ErrorKind, Result};
use crate::schema::*;
use crate::time::{DEFAULT_EPSILON_S, RationalTime, TimeRange, max_time, min_time};

fn unknown_timing(u: &Unknown) -> Error {
    Error::new(
        ErrorKind::UnknownSchema,
        format!("'{}' ({}) has no timing this library knows", u.name(), u.schema),
    )
}

// ---------------------------------------------------------------------------------------------
// Items

impl ItemData {
    /// The part of the item used: its source range, else what is available.
    fn trimmed_or(&self, available: impl FnOnce() -> Result<TimeRange>) -> Result<TimeRange> {
        match self.source_range {
            Some(r) => Ok(r),
            None => available(),
        }
    }
}

impl Clip {
    /// The media's available range (refused when the active reference has none).
    pub fn available_range(&self) -> Result<TimeRange> {
        let media = self.media_reference().ok_or_else(|| {
            Error::new(
                ErrorKind::CannotComputeAvailableRange,
                format!("clip '{}': No media reference set on clip", self.item.name),
            )
        })?;
        media.available_range().ok_or_else(|| {
            Error::new(
                ErrorKind::CannotComputeAvailableRange,
                format!("clip '{}': No available_range set on media reference on clip", self.item.name),
            )
        })
    }

    pub fn trimmed_range(&self) -> Result<TimeRange> {
        self.item.trimmed_or(|| self.available_range())
    }
}

impl Composable {
    /// What the item has to offer: a clip's media, a track's children end to end, a stack's
    /// longest child.
    pub fn available_range(&self) -> Result<TimeRange> {
        match self {
            Composable::Clip(c) => c.available_range(),
            Composable::Track(t) => t.available_range(),
            Composable::Stack(s) => s.available_range(),
            Composable::Gap(g) => Err(Error::new(
                ErrorKind::NotImplemented,
                format!("gap '{}' has no available range", g.item.name),
            )),
            Composable::Transition(t) => Err(Error::new(
                ErrorKind::NotImplemented,
                format!("transition '{}' has no available range", t.name),
            )),
            Composable::Unknown(u) => Err(unknown_timing(u)),
        }
    }

    /// The part used: the source range, else the available range. A transition's runs from its
    /// in offset before the cut to its out offset after it.
    pub fn trimmed_range(&self) -> Result<TimeRange> {
        match self {
            Composable::Transition(t) => Ok(TimeRange::new(RationalTime::new(0.0, t.in_offset.rate()), t.in_offset + t.out_offset)),
            Composable::Unknown(u) => Err(unknown_timing(u)),
            c => c.item().expect("item").trimmed_or(|| c.available_range()),
        }
    }

    /// How long it lasts in its parent.
    pub fn duration(&self) -> Result<RationalTime> {
        match self {
            Composable::Transition(t) => Ok(t.in_offset + t.out_offset),
            c => Ok(c.trimmed_range()?.duration()),
        }
    }

    /// The track or stack, to ask about its children.
    pub fn as_composition(&self) -> Option<&dyn Composition> {
        match self {
            Composable::Track(t) => Some(t),
            Composable::Stack(s) => Some(s),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Compositions

/// A track or a stack: an item with children placed in its time.
pub trait Composition {
    fn item_data(&self) -> &ItemData;
    fn child_list(&self) -> &[Composable];
    /// Where child `index` sits in this composition's time, untrimmed.
    fn range_of_child_at_index(&self, index: usize) -> Result<TimeRange>;
    /// Where child `index` sits, cut to this composition's source range.
    fn trimmed_range_of_child_at_index(&self, index: usize) -> Result<TimeRange>;
    /// The range of every child, by index.
    fn range_of_all_children(&self) -> Result<Vec<TimeRange>>;
    fn available_range(&self) -> Result<TimeRange>;
    /// Children whose range meets `search_range`, by index.
    fn children_in_range(&self, search_range: TimeRange) -> Result<Vec<usize>>;
    /// How far the transitions either side of child `index` reach into it.
    fn handles_of_child(&self, _index: usize) -> (Option<RationalTime>, Option<RationalTime>) {
        (None, None)
    }
    fn is_track(&self) -> bool;

    fn trimmed_range(&self) -> Result<TimeRange> {
        self.item_data().trimmed_or(|| self.available_range())
    }

    fn duration(&self) -> Result<RationalTime> {
        Ok(self.trimmed_range()?.duration())
    }

    /// A child's range cut to this composition's source range; None when it falls outside.
    fn trim_child_range(&self, mut child_range: TimeRange) -> Option<TimeRange> {
        let Some(sr) = self.item_data().source_range else {
            return Some(child_range);
        };
        let past_end_time = sr.start_time() >= child_range.end_time_exclusive();
        let before_start_time = sr.end_time_exclusive() <= child_range.start_time();
        if past_end_time || before_start_time {
            return None;
        }
        if child_range.start_time() < sr.start_time() {
            child_range = TimeRange::range_from_start_end_time(sr.start_time(), child_range.end_time_exclusive());
        }
        if child_range.end_time_exclusive() > sr.end_time_exclusive() {
            child_range = TimeRange::range_from_start_end_time(child_range.start_time(), sr.end_time_exclusive());
        }
        Some(child_range)
    }

    /// The child playing at `t` (this composition's time): its index, and below it, unless
    /// `shallow`, the item playing inside it. An empty path: nothing plays there.
    fn child_at_time(&self, t: RationalTime, shallow: bool) -> Result<Vec<usize>> {
        let ranges = self.range_of_all_children()?;
        let children = self.child_list();
        // The first child that has not ended, then the first that starts after t.
        let first = ranges.partition_point(|r| r.end_time_exclusive() < t);
        let last = first + ranges[first..].partition_point(|r| !(t < r.start_time()));
        let Some(found) = (first..last).find(|&i| ranges[i].overlaps(t)) else {
            return Ok(Vec::new());
        };
        let mut path = vec![found];
        if shallow {
            return Ok(path);
        }
        if let Some(comp) = children[found].as_composition() {
            // This composition's time to the child's.
            let child_t = t - ranges[found].start_time() + comp.trimmed_range()?.start_time();
            // (Nothing inside the composition at that time: nothing, as OTIO answers.)
            let below = comp.child_at_time(child_t, false)?;
            if below.is_empty() {
                return Ok(Vec::new());
            }
            path.extend(below);
        }
        Ok(path)
    }

    /// The clips in this composition, in order, as paths from it; only those meeting
    /// `search_range` when given, and only direct children when `shallow`.
    fn find_clips(&self, search_range: Option<TimeRange>, shallow: bool) -> Result<Vec<Vec<usize>>> {
        let indices: Vec<usize> = match search_range {
            Some(r) => self.children_in_range(r)?,
            None => (0..self.child_list().len()).collect(),
        };
        let mut out = Vec::new();
        for i in indices {
            let child = &self.child_list()[i];
            if matches!(child, Composable::Clip(_)) {
                out.push(vec![i]);
            }
            if shallow {
                continue;
            }
            if let Some(comp) = child.as_composition() {
                let child_range = match search_range {
                    Some(r) => {
                        let start = r.start_time() - self.range_of_child_at_index(i)?.start_time() + comp.trimmed_range()?.start_time();
                        Some(TimeRange::new(start, r.duration()))
                    }
                    None => None,
                };
                for mut p in comp.find_clips(child_range, false)? {
                    p.insert(0, i);
                    out.push(p);
                }
            }
        }
        Ok(out)
    }
}

impl Composition for Track {
    fn item_data(&self) -> &ItemData {
        &self.item
    }

    fn child_list(&self) -> &[Composable] {
        &self.children
    }

    fn is_track(&self) -> bool {
        true
    }

    fn range_of_child_at_index(&self, index: usize) -> Result<TimeRange> {
        let child = self.children.get(index).ok_or_else(|| illegal_index(index, self.children.len()))?;
        let child_duration = child.duration()?;
        let mut start = RationalTime::new(0.0, child_duration.rate());
        for c in &self.children[..index] {
            if !c.overlapping() {
                start += c.duration()?;
            }
        }
        if let Composable::Transition(t) = child {
            start -= t.in_offset;
        }
        Ok(TimeRange::new(start, child_duration))
    }

    fn trimmed_range_of_child_at_index(&self, index: usize) -> Result<TimeRange> {
        let r = self.range_of_child_at_index(index)?;
        self.trim_child_range(r)
            .ok_or_else(|| Error::new(ErrorKind::InvalidTimeRange, format!("child {index} is outside the track's source range")))
    }

    fn range_of_all_children(&self) -> Result<Vec<TimeRange>> {
        let Some(first) = self.children.first() else {
            return Ok(Vec::new());
        };
        let rate = match first {
            Composable::Transition(t) => t.in_offset.rate(),
            c => c.trimmed_range()?.duration().rate(),
        };
        let mut last_end = RationalTime::new(0.0, rate);
        let mut out = Vec::with_capacity(self.children.len());
        for c in &self.children {
            match c {
                Composable::Transition(t) => out.push(TimeRange::new(last_end - t.in_offset, t.out_offset + t.in_offset)),
                Composable::Unknown(u) => return Err(unknown_timing(u)),
                c => {
                    let r = TimeRange::new(last_end, c.trimmed_range()?.duration());
                    last_end = r.end_time_exclusive();
                    out.push(r);
                }
            }
        }
        Ok(out)
    }

    fn available_range(&self) -> Result<TimeRange> {
        let mut duration = RationalTime::default();
        for c in &self.children {
            match c {
                Composable::Transition(_) => {}
                Composable::Unknown(u) => return Err(unknown_timing(u)),
                c => duration += c.duration()?,
            }
        }
        if let Some(Composable::Transition(t)) = self.children.first() {
            duration += t.in_offset;
        }
        if let Some(Composable::Transition(t)) = self.children.last() {
            duration += t.out_offset;
        }
        Ok(TimeRange::new(RationalTime::new(0.0, duration.rate()), duration))
    }

    fn children_in_range(&self, search_range: TimeRange) -> Result<Vec<usize>> {
        let ranges = self.range_of_all_children()?;
        let first = ranges.partition_point(|r| r.end_time_inclusive() < search_range.start_time());
        let end = search_range.end_time_inclusive();
        let last = first + ranges[first..].partition_point(|r| !(end < r.start_time()));
        Ok((first..last).collect())
    }

    fn handles_of_child(&self, index: usize) -> (Option<RationalTime>, Option<RationalTime>) {
        let head = index
            .checked_sub(1)
            .and_then(|i| self.children.get(i))
            .and_then(Composable::as_transition)
            .map(|t| t.in_offset);
        let tail = self.children.get(index + 1).and_then(Composable::as_transition).map(|t| t.out_offset);
        (head, tail)
    }
}

impl Composition for Stack {
    fn item_data(&self) -> &ItemData {
        &self.item
    }

    fn child_list(&self) -> &[Composable] {
        &self.children
    }

    fn is_track(&self) -> bool {
        false
    }

    fn range_of_child_at_index(&self, index: usize) -> Result<TimeRange> {
        let child = self.children.get(index).ok_or_else(|| illegal_index(index, self.children.len()))?;
        let d = child.duration()?;
        Ok(TimeRange::new(RationalTime::new(0.0, d.rate()), d))
    }

    fn trimmed_range_of_child_at_index(&self, index: usize) -> Result<TimeRange> {
        let r = self.range_of_child_at_index(index)?;
        match self.item.source_range {
            None => Ok(r),
            Some(sr) => Ok(TimeRange::new(sr.start_time(), min_time(r.duration(), sr.duration()))),
        }
    }

    fn range_of_all_children(&self) -> Result<Vec<TimeRange>> {
        (0..self.children.len()).map(|i| self.range_of_child_at_index(i)).collect()
    }

    fn available_range(&self) -> Result<TimeRange> {
        let Some(first) = self.children.first() else {
            return Ok(TimeRange::default());
        };
        let mut duration = first.duration()?;
        for c in &self.children[1..] {
            duration = max_time(duration, c.duration()?);
        }
        Ok(TimeRange::new(RationalTime::new(0.0, duration.rate()), duration))
    }

    fn children_in_range(&self, search_range: TimeRange) -> Result<Vec<usize>> {
        let mut out = Vec::new();
        for (i, c) in self.children.iter().enumerate() {
            if c.item().is_none() {
                continue;
            }
            if let Some(r) = trimmed_range_of_child(self, i)?
                && r.intersects(search_range, DEFAULT_EPSILON_S)
            {
                out.push(i);
            }
        }
        Ok(out)
    }
}

fn illegal_index(index: usize, len: usize) -> Error {
    Error::new(ErrorKind::IllegalIndex, format!("child {index} of {len}"))
}

/// A child's range in its parent, trimmed by the parent's source range; None when it is cut
/// away. OTIO's `trimmed_range_in_parent`.
pub fn trimmed_range_of_child(parent: &dyn Composition, index: usize) -> Result<Option<TimeRange>> {
    let r = parent.trimmed_range_of_child_at_index(index)?;
    let Some(sr) = parent.item_data().source_range else {
        return Ok(Some(r));
    };
    let new_start = max_time(sr.start_time(), r.start_time());
    if new_start > r.end_time_exclusive() {
        return Ok(None);
    }
    let new_duration = min_time(r.end_time_exclusive(), sr.end_time_exclusive()) - new_start;
    if new_duration.value() < 0.0 {
        return Ok(None);
    }
    Ok(Some(TimeRange::new(new_start, new_duration)))
}

// ---------------------------------------------------------------------------------------------
// Paths

/// What a path leads to: the root itself or one of its descendants.
#[derive(Clone, Copy)]
pub enum Node<'a> {
    Root(&'a dyn Composition),
    Child(&'a Composable),
}

impl<'a> Node<'a> {
    pub fn trimmed_range(&self) -> Result<TimeRange> {
        match self {
            Node::Root(c) => c.trimmed_range(),
            Node::Child(c) => c.trimmed_range(),
        }
    }

    pub fn as_composition(&self) -> Option<&'a dyn Composition> {
        match self {
            Node::Root(c) => Some(*c),
            Node::Child(c) => c.as_composition(),
        }
    }

    pub fn composable(&self) -> Option<&'a Composable> {
        match self {
            Node::Root(_) => None,
            Node::Child(c) => Some(c),
        }
    }
}

/// The object at `path` below `root`.
pub fn resolve<'a>(root: &'a dyn Composition, path: &[usize]) -> Result<Node<'a>> {
    let mut node = Node::Root(root);
    for (depth, &i) in path.iter().enumerate() {
        let comp = node.as_composition().ok_or_else(|| {
            Error::new(
                ErrorKind::NotAChild,
                format!("path {:?}: {:?} is not a track or stack", path, &path[..depth]),
            )
        })?;
        let child = comp
            .child_list()
            .get(i)
            .ok_or_else(|| Error::new(ErrorKind::NotAChild, format!("path {:?}: no child {i} at {:?}", path, &path[..depth])))?;
        node = Node::Child(child);
    }
    Ok(node)
}

fn parent_of<'a>(root: &'a dyn Composition, path: &[usize]) -> Result<(&'a dyn Composition, usize)> {
    let (&last, up) = path
        .split_last()
        .ok_or_else(|| Error::new(ErrorKind::NotAChild, "the root has no parent"))?;
    let parent = resolve(root, up)?.as_composition().expect("a node with children is a composition");
    Ok((parent, last))
}

/// Where the item at `path` sits in its parent, untrimmed. OTIO's `range_in_parent`.
pub fn range_in_parent(root: &dyn Composition, path: &[usize]) -> Result<TimeRange> {
    let (parent, i) = parent_of(root, path)?;
    parent.range_of_child_at_index(i)
}

/// Where the item at `path` sits in its parent, cut to the parent's source range; None when it
/// is cut away. OTIO's `trimmed_range_in_parent`.
pub fn trimmed_range_in_parent(root: &dyn Composition, path: &[usize]) -> Result<Option<TimeRange>> {
    let (parent, i) = parent_of(root, path)?;
    trimmed_range_of_child(parent, i)
}

/// Where the item at `path` sits in `root`'s time. OTIO's `range_of_child`.
pub fn range_of_child(root: &dyn Composition, path: &[usize]) -> Result<TimeRange> {
    let mut result: Option<TimeRange> = None;
    for depth in (1..=path.len()).rev() {
        let r = range_in_parent(root, &path[..depth])?;
        result = Some(match result {
            None => r,
            Some(acc) => TimeRange::new(acc.start_time() + r.start_time(), acc.duration()),
        });
    }
    result.ok_or_else(|| Error::new(ErrorKind::NotAChild, "the root is not its own child"))
}

/// The range the item at `path` shows, its handles under neighbouring transitions included.
pub fn visible_range(root: &dyn Composition, path: &[usize]) -> Result<TimeRange> {
    let node = resolve(root, path)?;
    let mut result = node.trimmed_range()?;
    if path.is_empty() {
        return Ok(result);
    }
    let (parent, i) = parent_of(root, path)?;
    let (head, tail) = parent.handles_of_child(i);
    if let Some(h) = head {
        result = TimeRange::new(result.start_time() - h, result.duration() + h);
    }
    if let Some(t) = tail {
        result = TimeRange::new(result.start_time(), result.duration() + t);
    }
    Ok(result)
}

/// `t`, in the time of the item at `from`, as a time of the item at `to`. OTIO's
/// `transformed_time`: each item's time is its trimmed range (a clip's: its media's frames).
pub fn transformed_time(root: &dyn Composition, from: &[usize], to: &[usize], t: RationalTime) -> Result<RationalTime> {
    let mut result = t;
    let mut item = from.to_vec();
    while !item.is_empty() && item != to {
        result -= resolve(root, &item)?.trimmed_range()?.start_time();
        result += range_in_parent(root, &item)?.start_time();
        item.pop();
    }
    let ancestor = item;
    let mut item = to.to_vec();
    while !item.is_empty() && item != ancestor {
        result += resolve(root, &item)?.trimmed_range()?.start_time();
        result -= range_in_parent(root, &item)?.start_time();
        item.pop();
    }
    if item != ancestor {
        return Err(Error::new(ErrorKind::NotAChild, format!("{from:?} and {to:?} have no common ancestor")));
    }
    Ok(result)
}

/// A range moved as [`transformed_time`] moves its start; the duration kept.
pub fn transformed_time_range(root: &dyn Composition, from: &[usize], to: &[usize], r: TimeRange) -> Result<TimeRange> {
    Ok(TimeRange::new(transformed_time(root, from, to, r.start_time())?, r.duration()))
}

// ---------------------------------------------------------------------------------------------
// Algorithms

/// The track cut to `trim_range` (in its own time): children outside it removed, those across
/// its ends trimmed. Refused when an end falls inside a transition.
pub fn track_trimmed_to_range(track: &Track, trim_range: TimeRange) -> Result<Track> {
    let mut new_track = track.clone();
    let ranges = new_track.range_of_all_children()?;
    for i in (0..new_track.children.len()).rev() {
        let child_range = ranges[i];
        if !trim_range.intersects(child_range, DEFAULT_EPSILON_S) {
            new_track.children.remove(i);
        } else if !trim_range.contains_range(child_range, DEFAULT_EPSILON_S) {
            let child = &mut new_track.children[i];
            if matches!(child, Composable::Transition(_)) {
                return Err(Error::new(ErrorKind::CannotTrimTransition, "Cannot trim in the middle of a transition"));
            }
            let mut src = child.trimmed_range()?;
            let item = child
                .item_mut()
                .ok_or_else(|| Error::new(ErrorKind::TypeMismatch, format!("child {i} is not an item")))?;
            if trim_range.start_time() > child_range.start_time() {
                let amount = trim_range.start_time() - child_range.start_time();
                src = TimeRange::new(src.start_time() + amount, src.duration() - amount);
            }
            let (trim_end, child_end) = (trim_range.end_time_exclusive(), child_range.end_time_exclusive());
            if trim_end < child_end {
                let amount = child_end - trim_end;
                src = TimeRange::new(src.start_time(), src.duration() - amount);
            }
            item.source_range = Some(src);
        }
    }
    Ok(new_track)
}

/// The timeline cut to `trim_range` (in its time), each track trimmed.
pub fn timeline_trimmed_to_range(timeline: &Timeline, trim_range: TimeRange) -> Result<Timeline> {
    let mut out = timeline.clone();
    for c in out.tracks.children.iter_mut() {
        if let Composable::Track(t) = c {
            *t = track_trimmed_to_range(t, trim_range)?;
        }
    }
    Ok(out)
}

/// The stack's enabled tracks as one: at each time, the top track's visible item; where that is
/// a gap or disabled, what the tracks below show. Every track is first padded with a gap to the
/// longest.
pub fn flatten_stack(stack: &Stack) -> Result<Track> {
    let mut tracks = Vec::new();
    for c in &stack.children {
        match c {
            Composable::Track(t) => {
                if t.item.enabled {
                    tracks.push(t.clone());
                }
            }
            other => {
                return Err(Error::new(
                    ErrorKind::TypeMismatch,
                    format!("expected item of type Track*, found a {}", other.schema_name()),
                ));
            }
        }
    }
    flatten_tracks(tracks)
}

/// [`flatten_stack`] on a list of tracks (the last on top).
pub fn flatten_tracks(mut tracks: Vec<Track>) -> Result<Track> {
    let mut duration = RationalTime::default();
    for t in &tracks {
        duration = max_time(duration, t.duration()?);
    }
    for t in tracks.iter_mut() {
        let d = t.duration()?;
        if d < duration {
            t.children.push(Composable::Gap(Gap::new(duration - d)));
        }
    }
    let mut flat = Track::new("Flattened", track_kind::VIDEO);
    if let Some(top) = tracks.len().checked_sub(1) {
        flatten_next(&mut flat.children, &tracks, top, None)?;
    }
    Ok(flat)
}

fn flatten_next(flat: &mut Vec<Composable>, tracks: &[Track], index: usize, trim_range: Option<TimeRange>) -> Result<()> {
    let track = match trim_range {
        Some(r) => track_trimmed_to_range(&tracks[index], r)?,
        None => tracks[index].clone(),
    };
    let ranges = track.range_of_all_children()?;
    for (i, child) in track.children.iter().enumerate() {
        let is_item = child.item().is_some();
        if !is_item && !matches!(child, Composable::Transition(_)) {
            return Err(Error::new(ErrorKind::TypeMismatch, "expected item of type Item* || Transition*"));
        }
        if !is_item || child.visible() || index == 0 {
            flat.push(child.clone());
        } else {
            let mut trim = ranges[i];
            if let Some(r) = trim_range {
                trim = TimeRange::new(trim.start_time() + r.start_time(), trim.duration());
            }
            flatten_next(flat, tracks, index - 1, Some(trim))?;
        }
    }
    Ok(())
}

impl Timeline {
    /// How long the timeline lasts: its tracks stack's duration.
    pub fn duration(&self) -> Result<RationalTime> {
        self.tracks.duration()
    }

    /// The clips, as paths from the tracks stack.
    pub fn find_clips(&self, search_range: Option<TimeRange>, shallow: bool) -> Result<Vec<Vec<usize>>> {
        self.tracks.find_clips(search_range, shallow)
    }

    /// The item at `path` from the tracks stack.
    pub fn get(&self, path: &[usize]) -> Option<&Composable> {
        resolve(&self.tracks, path).ok().and_then(|n| n.composable())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str, start: f64, dur: f64) -> Composable {
        Composable::Clip(Clip::new(name, MediaReference::missing(), Some(TimeRange::from_frames(start, dur, 24.0))))
    }

    fn rt(v: f64) -> RationalTime {
        RationalTime::new(v, 24.0)
    }

    #[test]
    fn track_ranges_and_transitions() {
        let mut t = Track::new("V1", "Video");
        t.children = vec![
            clip("a", 10.0, 50.0),
            Composable::Transition(Transition::new("SMPTE_Dissolve", rt(5.0), rt(7.0))),
            clip("b", 100.0, 30.0),
        ];
        let r = t.range_of_all_children().unwrap();
        assert_eq!((r[0].start_time().value(), r[0].duration().value()), (0.0, 50.0));
        assert_eq!((r[1].start_time().value(), r[1].duration().value()), (45.0, 12.0));
        assert_eq!((r[2].start_time().value(), r[2].duration().value()), (50.0, 30.0));
        assert_eq!(t.available_range().unwrap().duration().value(), 80.0);
        assert_eq!(t.child_at_time(rt(49.0), true).unwrap(), vec![0]);
        assert_eq!(t.child_at_time(rt(50.0), true).unwrap(), vec![1]);
        assert!(t.child_at_time(rt(80.0), true).unwrap().is_empty());
        let vis = visible_range(&t, &[2]).unwrap();
        assert_eq!((vis.start_time().value(), vis.duration().value()), (95.0, 35.0));
    }

    #[test]
    fn transformed_time_through_a_stack() {
        let mut v1 = Track::new("V1", "Video");
        v1.children = vec![clip("a", 10.0, 50.0), clip("b", 100.0, 30.0)];
        let mut st = Stack::new("tracks");
        st.children = vec![Composable::Track(v1)];
        // Frame 55 of the stack is frame 105 of b's media.
        assert_eq!(transformed_time(&st, &[], &[0, 1], rt(55.0)).unwrap().value(), 105.0);
        assert_eq!(transformed_time(&st, &[0, 1], &[], rt(105.0)).unwrap().value(), 55.0);
        // a's media frame 59 is the cut's 49, one before b starts: b's 99.
        assert_eq!(transformed_time(&st, &[0, 0], &[0, 1], rt(59.0)).unwrap().value(), 99.0);
        assert_eq!(st.child_at_time(rt(55.0), false).unwrap(), vec![0, 1]);
        assert_eq!(
            st.find_clips(Some(TimeRange::from_frames(40.0, 5.0, 24.0)), false).unwrap(),
            vec![vec![0, 0]]
        );
    }

    #[test]
    fn flatten_shows_lower_tracks_through_gaps() {
        let mut v1 = Track::new("V1", "Video");
        v1.children = vec![clip("low", 0.0, 30.0)];
        let mut v2 = Track::new("V2", "Video");
        v2.children = vec![Composable::Gap(Gap::new(rt(10.0))), clip("top", 0.0, 10.0)];
        let mut st = Stack::new("tracks");
        st.children = vec![Composable::Track(v1), Composable::Track(v2)];
        let flat = flatten_stack(&st).unwrap();
        let names: Vec<_> = flat
            .children
            .iter()
            .map(|c| {
                (
                    c.name().to_string(),
                    c.trimmed_range().unwrap().start_time().value(),
                    c.duration().unwrap().value(),
                )
            })
            .collect();
        assert_eq!(
            names,
            vec![("low".into(), 0.0, 10.0), ("top".into(), 0.0, 10.0), ("low".into(), 20.0, 10.0)]
        );
    }
}
