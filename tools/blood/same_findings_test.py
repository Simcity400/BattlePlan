"""A finding that the app would not take is refused by name (python tools/blood/same_findings_test.py)."""
import re
import unittest

import same_findings
from same_findings import FACTS, OTHERS, STEPS, Refused, changed_steps, differences, drawn_by, sources, versions

AIR = f"{FACTS}/air/aces.blood"


def files(aces=1, bombing=2, marks=1, looks=3, more="", steps=2):
    finding = lambda name, version: f'impl facts.sweep.Lasting for {name} {{\n    fn name() -> str {{ "{name.lower()}" }}\n    fn version() -> u32 {{ {version} }}\n}}\n'
    (engaged, found), (section, own), (steps_at, steps_name) = OTHERS.values()
    texts = {AIR: finding("Aces", aces) + more, f"{FACTS}/air/bombing.blood": finding("Bombing", bombing), engaged: f"pub const {found}: u32 = {marks}\n", section: f"pub const {own}: u64 = {looks}\n", steps_at: f"pub const {steps_name}: u32 = {steps}\n"}
    return {path: text.encode() for path, text in texts.items()}


class SameFindings(unittest.TestCase):
    def test_one_source_is_taken(self): self.assertEqual(differences(files(), files()), [])

    def test_another_version_is_named(self):
        self.assertEqual(differences(files(aces=2), files()), ["aces: the app reads version 2, the recorder writes version 1"])
        self.assertEqual(differences(files(), files(marks=2, looks=4)), ["map-engaged: the app reads version 1, the recorder writes version 2", "map-looks: the app reads version 3, the recorder writes version 4"])

    def test_a_finding_that_one_side_lacks_is_named(self):
        less = {path: text for path, text in files().items() if "bombing" not in path}
        self.assertEqual(differences(files(), less), ["bombing: the app reads version 2, the recorder writes none"])

    def test_a_rule_that_changed_without_its_version_is_named(self):
        self.assertEqual(differences(files(more="fn hours() -> i32 { 24 }\n"), files(more="fn hours() -> i32 { 25 }\n")), [f"{AIR}: another source under the same versions"])

    def test_what_cannot_be_read_is_refused(self):
        with self.assertRaises(Refused): versions({})
        with self.assertRaises(Refused): versions(files(more=files()[AIR].decode()))
        with self.assertRaises(Refused): versions({path: text.replace(b"-> u32 { 1 }", b"-> u32 { ONE }") for path, text in files().items()})

    def test_every_finding_of_this_tree_is_seen(self):
        """`Finding.called` names a type for each; what it calls by one name twice counts once, and two are called without a type."""
        own = sources(".")
        listed = set(re.findall(r"mark_of<([\w.]+)>\(\)$", own[f"{FACTS}/all/findings.blood"].decode(), re.M))
        self.assertEqual(len(versions(own)), len(listed) + len(OTHERS))
        self.assertEqual(differences(own, own), [])
        self.assertTrue(same_findings.ROOT.is_dir())

    def test_a_series_that_changed_under_the_same_version_is_named(self):
        """A drawing that says it is plain with what it calls and the shared parts it calls them on; and of the real tree a drawing, a column, a shared part and the steps themselves, but no finding and no page."""
        now = sources(".")
        reached = {name for _, name in drawn_by(now)}
        for name in ("SidesDrawing as Drawing", "TensionDrawing as Drawing", "Dataset.columns", "Points.put", "draw_run", "draw_columns", "StepLevel"): self.assertIn(name, reached)
        for name in ("ResearchFound", "MenLost", "Answers", "Lines.coarsen"): self.assertNotIn(name, reached)
        self.assertEqual(changed_steps(now, now), [])
        def with_other(path, old, new):
            self.assertIn(old, now[path])
            return {**now, path: now[path].replace(old, new)}
        points, tension, land = f"{FACTS}/kit/points.blood", f"{FACTS}/world/tension.blood", f"{FACTS}/land/men_lost.blood"
        self.assertEqual(changed_steps(with_other(points, b"fn Points.standing(points: Points) -> Vec<u64> {", b"fn Points.standing(points: Points) -> Vec<u64> { let _ = 1;"), now), [f"{points}: Points.standing is another one, and STEPS_VERSION is 2 as before"])
        self.assertEqual(len(changed_steps(now, with_other(tension, b"fn is_plain(_drawing: TensionDrawing) -> bool {", b"fn is_plain(_drawing: TensionDrawing) -> bool { let _ = 1;"))), 1)
        self.assertEqual(changed_steps(now, {**now, points: b"/// Another record.\n\n" + now[points], land: now[land] + b"fn nobody() {}\n"}), [])
        self.assertEqual(changed_steps(now, {**with_other(points, b"points.keys.push(key)", b"points.keys.push(key + 1)"), STEPS: now[STEPS].replace(b"STEPS_VERSION: u32 = 2", b"STEPS_VERSION: u32 = 3")}), [])


if __name__ == "__main__": unittest.main()
