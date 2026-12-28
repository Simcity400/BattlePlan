"""Tests for tools/check-workflows.py: python tools/check_workflows_test.py"""

import importlib.util
import os
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_workflows", os.path.join(ROOT, "tools", "check-workflows.py"))
cw = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(cw)

GOOD = """name: Comments
on:
  pull_request:
jobs:
  comments:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v4
      - run: "python -m pip install --only-binary=:all: -r requirements.txt"
"""


class Workflows(unittest.TestCase):
    def test_local_actions_resolve_in_the_revision_being_checked(self):
        name = ".github/workflows/ci.yml"
        use = GOOD.replace("actions/checkout@v4", "./.github/actions/blood")
        files = {".github/actions/blood/action.yaml": ""}
        self.assertEqual(cw.problems(name, use, files), [])
        self.assertIn("blod", cw.problems(name, use.replace("blood", "blod"), files)[0])
        action = "runs:\n  using: composite\n  steps:\n    - uses: ./.github/actions/missing\n"
        self.assertIn("missing", cw.problems(".github/actions/outer/action.yml", action, files)[0])

    def test_a_composite_uses_declared_inputs_in_expressions_and_guards(self):
        name = ".github/actions/blood/action.yml"
        definition = """inputs:
  build-target: {required: true}
runs:
  using: composite
  steps:
    - shell: bash
      if: inputs.build-target != 'inputs.ignored'
      env:
        TARGET: ${{ inputs.build-target }}
      run: echo "$TARGET"
"""
        self.assertEqual(cw.problems(name, definition), [])
        self.assertIn("inputs", cw.problems(name, definition.replace("inputs.build-target }}", "inputs..target }}"))[0])
        self.assertIn("typo", cw.problems(name, definition.replace("if: inputs.build-target", "if: inputs.typo"))[0])

    def test_release_queues_follow_github_concurrency_rules(self):
        name = ".github/workflows/release.yml"
        queued = GOOD + "concurrency:\n  group: stable\n  queue: max\n"
        self.assertEqual(cw.problems(name, queued), [])
        self.assertIn("cancel-in-progress", cw.problems(name, queued + "  cancel-in-progress: true\n")[0])
        job = GOOD.replace("    steps:", "    concurrency: {group: stable, queue: typo}\n    steps:")
        self.assertIn("queue", cw.problems(name, job)[0])

    def test_a_composite_action_needs_a_shell_and_exactly_one_operation(self):
        name = ".github/actions/blood/action.yml"
        action = "runs:\n  using: composite\n  steps:\n    - run: python tools/blood.py setup\n"
        self.assertIn("needs a shell", cw.problems(name, action)[0])
        self.assertEqual(cw.problems(name, action + "      shell: bash\n"), [])
        self.assertIn("exactly one", cw.problems(name, action + "      uses: a/b@v1\n")[0])

    def test_a_runnable_workflow_passes(self):
        self.assertEqual(cw.problems("w.yml", GOOD), [])

    def test_an_unquoted_colon_in_a_command_does_not_parse(self):
        text = GOOD.replace('"python -m pip install --only-binary=:all: -r requirements.txt"', "python -m pip install --only-binary=:all: -r requirements.txt")
        found = cw.problems("w.yml", text)
        self.assertEqual(len(found), 1)
        self.assertIn("does not parse", found[0])

    def test_a_repeated_key_is_refused(self):
        self.assertIn("repeated key 'runs-on'", cw.problems("w.yml", GOOD.replace("    steps:", "    runs-on: windows-latest\n    steps:"))[0])

    def test_shapes_github_cannot_run_are_named(self):
        self.assertEqual(cw.problems("w.yml", "jobs: {}\n"), ["w.yml: no `on` trigger", "w.yml: `jobs` is not a non-empty mapping"])
        text = "on: push\njobs:\n  a:\n    steps:\n      - name: nothing\n      - run:\n          x: y\n"
        self.assertEqual(cw.problems("w.yml", text), [
            "w.yml: job a: neither `runs-on` nor `uses`",
            "w.yml: job a step 1: needs exactly one of `run` or `uses`",
            "w.yml: job a step 2: `run` is not a non-empty string",
        ])

    def test_an_empty_uses_or_run_is_refused(self):
        text = "on: push\njobs:\n  a:\n    runs-on: x\n    steps:\n      - uses: ''\n      - run: ' '\n  b:\n    uses: ''\n"
        self.assertEqual(cw.problems("w.yml", text), [
            "w.yml: job a step 1: `uses` names no action",
            "w.yml: job a step 2: `run` is not a non-empty string",
            "w.yml: job b: `uses` names no workflow",
        ])

    def test_a_job_needs_steps_and_a_reusable_call_takes_none(self):
        text = "on: push\njobs:\n  a:\n    runs-on: x\n    steps: []\n  b:\n    uses: ./.github/workflows/w.yml\n    steps:\n      - run: x\n  c:\n    uses: ./.github/workflows/w.yml\n"
        self.assertEqual(cw.problems("w.yml", text), [
            "w.yml: job a: `steps` is not a non-empty list",
            "w.yml: job b: a reusable-workflow call takes neither `steps` nor `runs-on`",
        ])

    def test_only_true_and_false_are_booleans_as_github_reads_them(self):
        self.assertEqual(cw.problems("w.yml", GOOD.replace("    runs-on:", "    env:\n      ON: 1\n      YES: 2\n    runs-on:")), [])
        self.assertEqual(cw.problems("w.yml", GOOD.replace("on:\n", "yes:\n")), ["w.yml: no `on` trigger"])

    def test_a_revision_that_does_not_exist_fails(self):
        with self.assertRaises(SystemExit) as stopped:
            cw.files("missing-revision-for-check-workflows-test")
        self.assertIn("Cannot list", str(stopped.exception.code))


if __name__ == "__main__":
    unittest.main()
