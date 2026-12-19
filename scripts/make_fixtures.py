"""Write the answers OpenTimelineIO gives for the test fixtures, for the Rust tests to compare with.

Run once, after adding a fixture, with OpenTimelineIO 0.18.1 (pinned: the release this crate
follows). Nothing at build or test time needs Python: the answers are committed.

    python -m venv .venv && .venv/bin/pip install opentimelineio==0.18.1
    .venv/bin/python -I scripts/make_fixtures.py

Writes tests/fixtures/expected/<fixture>.json and tests/fixtures/expected/time.json.
"""
import json
import math
import sys
from pathlib import Path

import opentimelineio as otio

ROOT = Path(__file__).resolve().parents[1] / "tests" / "fixtures"
RT = otio.opentime.RationalTime
TR = otio.opentime.TimeRange

assert otio.__version__ == "0.18.1", f"needs OpenTimelineIO 0.18.1, found {otio.__version__}"


def t(x):
    return None if x is None else [x.value, x.rate]


def r(x):
    return None if x is None else [t(x.start_time), t(x.duration)]


def attempt(fn):
    try:
        return {"ok": fn()}
    except Exception as e:  # the Rust side must refuse too
        return {"error": type(e).__name__}


def walk(comp, path, out):
    for i, child in enumerate(comp):
        p = path + [i]
        entry = {"path": p, "schema": child.schema_name(), "name": child.name}
        entry["range_in_parent"] = attempt(lambda: r(child.range_in_parent()))
        entry["trimmed_range_in_parent"] = attempt(lambda: r(child.trimmed_range_in_parent()))
        entry["duration"] = attempt(lambda: t(child.duration()))
        if not isinstance(child, otio.schema.Transition):
            entry["trimmed_range"] = attempt(lambda: r(child.trimmed_range()))
            entry["visible_range"] = attempt(lambda: r(child.visible_range()))
            entry["available_range"] = attempt(lambda: r(child.available_range()))
        out.append(entry)
        if isinstance(child, otio.core.Composition):
            walk(child, p, out)


def find_path(root, target):
    for i, child in enumerate(root):
        if child is target:
            return [i]
        if isinstance(child, otio.core.Composition):
            sub = find_path(child, target)
            if sub is not None:
                return [i] + sub
    return None


def item_at(root, path):
    x = root
    for i in path:
        x = x[i]
    return x


def summary(track):
    return [[c.schema_name(), c.name, r(c.trimmed_range()) if not isinstance(c, otio.schema.Transition) else None] for c in track]


def timeline_answers(tl):
    root = tl.tracks
    items = []
    walk(root, [], items)
    ans = {"duration": attempt(lambda: t(tl.duration())), "items": items}
    try:
        dur = tl.duration()
    except Exception:
        return ans
    rate = dur.rate
    times = sorted({0, 1, int(dur.value) // 3, int(dur.value) // 2, max(int(dur.value) - 1, 0), int(dur.value)})
    ans["child_at_time"] = []
    for f in times:
        for shallow in (True, False):
            def go():
                found = root.child_at_time(RT(f, rate), shallow_search=shallow)
                return None if found is None else find_path(root, found)
            ans["child_at_time"].append({"frame": f, "rate": rate, "shallow": shallow, "result": attempt(go)})
    ans["find_clips"] = attempt(lambda: [find_path(root, c) for c in root.find_clips()])
    span = TR(RT(int(dur.value) // 4, rate), RT(max(int(dur.value) // 3, 1), rate))
    ans["find_clips_range"] = {"range": r(span), "result": attempt(lambda: [find_path(root, c) for c in root.find_clips(search_range=span)])}
    clips = [find_path(root, c) for c in root.find_clips()]
    ans["transformed_time"] = []
    for p in clips[:12]:
        clip = item_at(root, p)
        for f in times[:4]:
            ans["transformed_time"].append({"to": p, "frame": f, "rate": rate, "result": attempt(lambda: t(root.transformed_time(RT(f, rate), clip)))})
        try:
            start = clip.trimmed_range().start_time
        except Exception:
            continue
        ans["transformed_time"].append({"from": p, "value": start.value, "rate": start.rate, "result": attempt(lambda: t(clip.transformed_time(start, root)))})
    ans["flatten"] = attempt(lambda: summary(otio.algorithms.flatten_stack(root)))
    ans["trimmed"] = []
    for k, track in enumerate(root):
        if isinstance(track, otio.schema.Track):
            ans["trimmed"].append({"track": k, "range": r(span), "result": attempt(lambda: summary(otio.algorithms.track_trimmed_to_range(track, span)))})
    return ans


def time_answers():
    rates = [24000 / 1001, 24.0, 25.0, 30000 / 1001, 30.0, 48.0, 50.0, 60000 / 1001, 60.0, 23.98, 29.97, 59.94, 12.0, 120.0]
    values = [0, 1, 23, 24, 1799, 1800, 1801, 17982, 17983, 86399, 86400, 107892, 2159999, 5000000, -1, 12.5]
    out = {"to_timecode": [], "from_timecode": [], "to_time_string": [], "from_time_string": [], "nearest": []}
    for rate in rates:
        out["nearest"].append([rate, otio.opentime.RationalTime.nearest_smpte_timecode_rate(rate), otio.opentime.RationalTime.is_smpte_timecode_rate(rate)])
        for v in values:
            # drop: -1 infer from the rate (None in Python), 0 never, 1 always.
            for drop, arg in ((-1, None), (0, False), (1, True)):
                def go():
                    return RT(v, rate).to_timecode(rate, arg)
                out["to_timecode"].append({"value": v, "rate": rate, "drop": drop, "result": attempt(go)})
            out["to_time_string"].append({"value": v, "rate": rate, "result": otio.opentime.to_time_string(RT(v, rate))})
    for tc in ["00:00:00:00", "01:00:00:00", "00:01:00;02", "01:00:00;00", "00:00:00:23", "00:00:00:24", "10:59:59;29", "23:59:59:59", "00:10:00;00", "ab:00:00:00", "1:2:3:4", "00:00:00:00:00"]:
        for rate in rates:
            out["from_timecode"].append({"timecode": tc, "rate": rate, "result": attempt(lambda: t(otio.opentime.from_timecode(tc, rate)))})
    for ts in ["00:00:01.5", "1.25", "00:01:00", "01:00:00.04166666", "-00:00:01.0", "00:61:00", "1:2:3:4", "12", "00:00:00.0000001", "::1"]:
        for rate in (24.0, 30000 / 1001):
            out["from_time_string"].append({"text": ts, "rate": rate, "result": attempt(lambda: t(otio.opentime.from_time_string(ts, rate)))})
    return out


def marker3_to_marker2(text):
    def down(d):
        if isinstance(d, dict):
            if d.get("OTIO_SCHEMA") == "Marker.3":
                d["OTIO_SCHEMA"] = "Marker.2"
                c = d.get("color")
                if isinstance(c, dict):
                    d["color"] = (c.get("name") or "RED").upper()
            for v in d.values():
                down(v)
        elif isinstance(d, list):
            for v in d:
                down(v)
        return d
    return json.dumps(down(json.loads(text)))


def main():
    expected = ROOT / "expected"
    expected.mkdir(exist_ok=True)
    for path in sorted(list((ROOT / "upstream").glob("*.otio")) + list((ROOT / "extra").glob("*.otio"))):
        text = path.read_text(encoding="utf-8")
        entry = {}
        if '"Marker.3"' in text:
            # Written by OTIO's main branch, which 0.18.1 refuses: its timing answers come from a
            # copy with Marker.2 colours (markers take no time), its text is not compared.
            entry["written_skipped"] = "Marker.3 is newer than OpenTimelineIO 0.18.1"
            text = marker3_to_marker2(text)
        try:
            obj = otio.adapters.read_from_string(text, "otio_json")
        except Exception as e:
            entry["read"] = {"error": str(e)}
        else:
            if "written_skipped" not in entry:
                entry["written"] = otio.adapters.write_to_string(obj, "otio_json")
                entry["written_compact"] = otio.adapters.write_to_string(obj, "otio_json", indent=0)
                entry["written_clip1"] = otio.adapters.write_to_string(obj, "otio_json", target_schema_versions={"Clip": 1})
            if isinstance(obj, otio.schema.Timeline):
                entry["answers"] = timeline_answers(obj)
        out = expected / (path.parent.name + "__" + path.stem + ".json")
        out.write_text(json.dumps(entry, indent=1, allow_nan=True), encoding="utf-8")
        print(out.name)
    (expected / "time.json").write_text(json.dumps(time_answers(), indent=1, allow_nan=True), encoding="utf-8")
    print("time.json")


if __name__ == "__main__":
    sys.exit(main())
