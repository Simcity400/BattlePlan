"""A finding that the app would not take is refused by name (python tools/blood/same_findings_test.py)."""
import re
import unittest

import same_findings
from same_findings import BROUGHT, FACTS, JOINS, OTHERS, STEPS, Refused, changed_states, changed_steps, differences, drawn_by, sources, states_by, versions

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
        steps = int(re.search(rb"STEPS_VERSION: u32 = (\d+)", now[STEPS])[1])
        points, tension, land = f"{FACTS}/kit/points.blood", f"{FACTS}/world/tension.blood", f"{FACTS}/land/men_lost.blood"
        self.assertEqual(changed_steps(with_other(points, b"fn Points.standing(points: Points) -> Vec<u64> {", b"fn Points.standing(points: Points) -> Vec<u64> { let _ = 1;"), now), [f"{points}: Points.standing is another one, and STEPS_VERSION is {steps} as before"])
        self.assertEqual(len(changed_steps(now, with_other(tension, b"fn is_plain(_drawing: TensionDrawing) -> bool {", b"fn is_plain(_drawing: TensionDrawing) -> bool { let _ = 1;"))), 1)
        self.assertEqual(changed_steps(now, {**now, points: b"/// Another record.\n\n" + now[points], land: now[land] + b"fn nobody() {}\n"}), [])
        self.assertEqual(changed_steps(now, {**with_other(points, b"points.keys.push(key)", b"points.keys.push(key + 1)"), STEPS: now[STEPS].replace(b"STEPS_VERSION: u32 = %d" % steps, b"STEPS_VERSION: u32 = %d" % (steps + 1))}), [])

    def test_only_columns_at_the_end_of_a_table_change_no_series(self):
        table = lambda columns, number=7: f'pub const PEOPLE: Table = Table {{ id: {number}, name: "People", columns: "{columns}" }}'
        was = table("born:n name:b")
        self.assertTrue(same_findings.only_longer(was, table("born:n name:b home:l")))
        for other in (table("born:n"), table("home:l born:n name:b"), table("born:n names:b"), table("born:o name:b home:l"), table("born:n name:b home:l", 8), was, "pub const PEOPLE: u32 = 7"):
            self.assertFalse(same_findings.only_longer(was, other), other)

    def test_one_more_dataset_without_a_line_changes_no_series(self):
        now, datasets = sources("."), f"{FACTS}/all/datasets.blood"
        own = now[datasets].decode()
        begin = own.index("pub fn Dataset.over_time")
        never, drawn = own.index(" => .Never", begin), own.index("        .MenLostMonths => .Drawn(", begin)
        more = lambda at, text: {**now, datasets: (own[:at] + text + own[at:]).encode()}
        self.assertEqual(changed_steps(now, more(never, " | .Nobody")), [])
        self.assertEqual(len(changed_steps(now, more(drawn, "        .Nobody => .Drawn(.Nothing)\n"))), 1)
        self.assertEqual(len(changed_steps(now, {**now, datasets: own.replace("        .MenLostMonths => .Drawn(", "        .MenLostMonths if false => .Drawn(", 1).encode()})), 1)

    def test_a_state_whose_rule_changed_under_the_same_version_is_named(self):
        """For each kind of state the rule by which it is handed on; how runs follow each other; a shared sum; and a finding's own words that a state is made of. Another version makes it right, and a page's words are none of it."""
        now = sources(".")
        reached, states = states_by(now)
        number = int(re.search(rb"BROUGHT_VERSION: u32 = (\d+)", now[BROUGHT])[1])
        raised = {BROUGHT: now[BROUGHT].replace(b"BROUGHT_VERSION: u32 = %d" % number, b"BROUGHT_VERSION: u32 = %d" % (number + 1))}
        told = re.search(rb"fn Dataset\.has_told_state.*?=> true", now[BROUGHT], re.S)[0]
        self.assertGreaterEqual(len(states), 17)
        self.assertIn(b".ProducedModels", told)
        rules = [(reached[folder, f"{name}.handed_on"][0], f"fn {name}.handed_on") for folder, name in sorted(states)]
        rules += [(f"{FACTS}/wars/scoreboard.blood", "fn scoreboard_handed_on"), (JOINS, "fn passage"), (JOINS, "fn Ground.carried"), (f"{FACTS}/kit/holes.blood", "fn Uncounted.taken_over"), (f"{FACTS}/land/division_choices.blood", "fn DivisionsSeen.kill_fill_of")]
        other = dict(now)
        for path, name in rules:
            old = re.search(rf"{re.escape(name)}\b[^\n]*?\{{(?=\n| )(?! facts| record| std)".encode(), now[path])
            self.assertIsNotNone(old, name)
            other[path] = other[path].replace(old[0], old[0] + b" let _ = 1;", 1)
        self.assertEqual(sorted(changed_states(now, other)), sorted(f"{path}: {name[3:]} is another one, and BROUGHT_VERSION is {number} as before" for path, name in rules))
        self.assertEqual(changed_states(now, {**other, **raised}), [])
        men = f"{FACTS}/land/men_lost.blood"
        self.assertEqual(changed_states(now, {**now, men: now[men] + b"fn nobody() {}\n"}), [])

    def test_the_verified_retry_only_accepts_the_exact_forward_change(self):
        from unittest.mock import patch

        def example(retry, other):
            base = files(steps=4)
            base[STEPS] += f"fn retry() -> u32 {{ {retry} }}\nfn other() -> u32 {{ {other} }}\n".encode()
            return base

        before, after = example(1, 0), example(2, 0)
        pair = tuple(same_findings.steps_digest(drawn_by(side)) for side in (before, after))
        self.assertTrue(changed_steps(before, after))
        with patch.object(same_findings, "VERIFIED", pair):
            self.assertEqual(changed_steps(before, after), [])
            self.assertTrue(changed_steps(after, before))
            self.assertTrue(changed_steps(example(1, 3), after))
            self.assertTrue(changed_steps(before, example(2, 3)))
            self.assertTrue(changed_steps(example(1, 3), example(2, 3)))

    def test_transitive_dependency_change_under_same_versions_is_named(self):
        engaged = OTHERS["map-engaged"][0]
        base = files()
        changed_engaged = {**base, engaged: base[engaged] + b"fn rule() -> u32 { 2 }\n"}
        self.assertEqual(differences(base, changed_engaged), [f"{engaged}: another source under the same versions"])
        game_model = "pkg/game/model/units.blood"
        self.assertEqual(
            differences({**base, game_model: b"fn strength() -> u32 { 1 }\n"}, {**base, game_model: b"fn strength() -> u32 { 2 }\n"}),
            [f"{game_model}: another source under the same versions"],
        )
        own = sources(".")
        self.assertTrue(any(path.startswith("pkg/game/") for path in own), "sources() must include transitive pkg/game dependency")
        self.assertTrue(any(path.startswith("pkg/record/derive/") for path in own), "sources() must include transitive pkg/record dependency")

    def test_against_base_and_ci_wiring(self):
        import contextlib, io, tomllib
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            code = same_findings.main(["--against", "HEAD"])
        self.assertEqual(code, 0, buf.getvalue())
        pipeline = tomllib.loads((same_findings.ROOT / "tools" / "ci.toml").read_text(encoding="utf-8"))
        jobs = [job for job in pipeline["job"] if job["name"] == "same-findings"]
        self.assertEqual(len(jobs), 1, "tools/ci.toml must wire same-findings")
        self.assertIn("tools/blood/same_findings.py", jobs[0]["command"])


if __name__ == "__main__": unittest.main()
