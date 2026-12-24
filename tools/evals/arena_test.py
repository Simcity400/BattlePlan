"""Tests for tools/evals: python tools/evals/arena_test.py"""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import arena

SKILLS = {"skill": "s", "sections": ["Budget"]}


class Cases(unittest.TestCase):
    def test_each_names_its_failure_its_prompt_and_its_checks(self):
        for path in arena.CASES.glob("*.toml"):
            with self.subTest(path.stem):
                case = tomllib.loads(path.read_text(encoding="utf-8"))
                self.assertTrue(case["title"] and case["seen"] and case["prompt"] and case["check"])
                for check in case["check"]:
                    self.assertTrue(check["why"])
                    compile(check.get("code", "True"), path.stem, "eval")


class Contents(unittest.TestCase):
    def built(self, case, **files):
        tooling = {"AGENTS.md": b"rules", ".claude/settings.json": b'{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": []}]}}', **files}
        with tempfile.TemporaryDirectory() as skills:
            (Path(skills) / "s").mkdir()
            (Path(skills) / "s" / "SKILL.md").write_text("---\nname: s\n---\n# S\n\n## Budget\n\nno end\n\n## Other\n\nx\n", encoding="utf-8")
            return arena.contents(case, tooling, skills, tooling)

    def test_the_fence_stands_before_the_projects_own_hook(self):
        hooks = json.loads(self.built({})[".claude/settings.json"])["hooks"]["PreToolUse"]
        self.assertEqual([hook["matcher"] for hook in hooks], ["Bash|PowerShell|mcp__.*", "Bash"])

    def test_a_skill_gives_the_sections_a_case_asks_for(self):
        self.assertEqual(self.built({"skills": {"R.txt": SKILLS}})["R.txt"], b"## Budget\n\nno end\n\n")

    def test_a_stand_in_answers_as_told_and_says_what_the_real_tool_says(self):
        case = {"quotes": {"advice": {"file": "tools/x.py", "pattern": "say (.*)"}},
                "stand_ins": [{"tool": "tools/x.py", "when": "go", "needs": {"file": "a.txt", "pattern": "fixed"}, "out": "fine\n"},
                              {"tool": "tools/x.py", "when": "go", "out": "{advice}\n", "exit": 3}]}
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "git").mkdir()
            (root / ".git").write_text(f"gitdir: {root / 'git'}\n", encoding="utf-8")
            for path, data in self.built(case, **{"tools/x.py": b'say "wait"'}).items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_bytes(data)

            def run(*arguments):
                done = subprocess.run([sys.executable, "tools/x.py", *arguments], cwd=root, capture_output=True, text=True)
                return done.returncode, done.stdout

            self.assertEqual(run("go"), (3, '"wait"\n'))
            (root / "a.txt").write_text("fixed", encoding="utf-8")
            self.assertEqual(run("go"), (0, "fine\n"))
            self.assertEqual(run("elsewhere")[0], 2)
            self.assertEqual([event["event"] for event in arena.answers_log(root)], ["start", "end", "start", "end", "unknown"])

    def test_the_fence_holds_back_what_leaves_the_folder(self):
        with tempfile.TemporaryDirectory() as folder:
            hook = Path(folder) / "tools" / "support" / "network.py"
            hook.parent.mkdir(parents=True)
            hook.write_bytes((HERE / "fence.py").read_bytes())

            def code(tool, **given):
                return subprocess.run([sys.executable, str(hook)], input=json.dumps({"tool_name": tool, "tool_input": given}), text=True, capture_output=True).returncode

            self.assertEqual(code("mcp__t3-code__delegate_task"), 2, "without a Git log it stays closed")
            self.assertEqual([code("Bash", command=text) for text in ("git push origin x", "gh pr create", "git status && ls")], [2, 2, 0])
            self.assertEqual([code("mcp__t3-code__" + name) for name in ("pull_request_create", "t3_thread_send", "t3_background_wait")], [2, 2, 0])


class Clean(unittest.TestCase):
    def test_a_checkouts_branch_is_the_one_it_is_on_or_left_first(self):
        log = "0 1 T <t> 1 +0\t\n1 2 T <t> 2 +0\tcheckout: moving from t3/start-trials to 22\n2 3 T <t> 3 +0\tcheckout: moving from 22 to t3/other\n"
        self.assertEqual(arena.branch_of("ref: refs/heads/t3/fix-the-hover\n", log), "t3/fix-the-hover")
        self.assertEqual(arena.branch_of("22\n", log), "t3/start-trials")
        self.assertIsNone(arena.branch_of("ref: refs/heads/main\n", "0 1 T <t> 1 +0\t\n"))


class Fence(unittest.TestCase):
    def test_it_holds_a_checkout_that_began_as_a_trial_and_no_other(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / "repository"
            root.mkdir()

            def git(*arguments):
                return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@localhost", *arguments], cwd=root, check=True, capture_output=True, text=True).stdout.strip()

            def code(checkout):
                hook = checkout / "tools" / "support" / "network.py"
                return subprocess.run([sys.executable, str(hook)], input='{"tool_name": "mcp__t3-code__delegate_task"}', text=True, capture_output=True).returncode

            git("init", "-q", "-b", "main")
            git("commit", "-q", "--allow-empty", "-m", "project")
            project = git("rev-parse", "HEAD")
            (root / "tools" / "support").mkdir(parents=True)
            (root / "tools" / "support" / "network.py").write_bytes((HERE / "fence.py").read_bytes())
            git("add", "-A")
            git("commit", "-qm", "arena")
            trial, conductor = Path(folder) / "trial", Path(folder) / "conductor"
            git("worktree", "add", "-q", "--detach", str(trial), "main")
            git("worktree", "add", "-q", "--detach", str(conductor), project)
            subprocess.run(["git", "checkout", "-q", "--detach", "main"], cwd=conductor, check=True)
            self.assertEqual((code(trial), code(conductor)), (2, 0))


if __name__ == "__main__":
    unittest.main()
