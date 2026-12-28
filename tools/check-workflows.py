"""Refuse GitHub workflow files GitHub could not run (Python 3.11+, PyYAML).

usage: python tools/check-workflows.py [--head REV]

Each `.github/workflows/*.yml` or `*.yaml` at REV (default: the working tree) must parse as YAML
with no repeated key, and have the shape GitHub reads: a mapping with `on` and `jobs`; each job
a mapping that either runs on `runs-on` with a non-empty list of `steps`, or calls a reusable
workflow with `uses` and has no `steps`; each step a mapping with exactly one of `run` or `uses`,
a non-empty string. Local actions under `.github/actions` must exist in the checked revision.
Composite actions need a shell for each run step and must declare each `inputs.name` they read.
Only `true` and `false` are booleans, as in the YAML 1.2 GitHub reads, so `on` is a
key. When `actionlint` is on PATH it also checks the workflows, with the revision's
`.github/actionlint.yaml` when it has one; it is skipped, and said so, when it is not. Exits 1 on any failure.
"""
import argparse
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

try:
    import yaml
except ModuleNotFoundError:
    sys.exit("PyYAML is missing: python -m pip install pyyaml")

ROOT = Path(__file__).resolve().parents[1]
FOLDER = ".github/workflows"
ACTIONS = ".github/actions"
CONFIGS = (".github/actionlint.yaml", ".github/actionlint.yml")
BOOL = "tag:yaml.org,2002:bool"


class WorkflowLoader(yaml.SafeLoader):
    """A safe loader with YAML 1.2 booleans that refuses a key repeated in one mapping, which
    PyYAML would overwrite."""

    def construct_mapping(self, node, deep=False):
        seen = set()
        for key, _ in node.value:
            name = self.construct_object(key, deep=deep)
            if name in seen:
                raise yaml.constructor.ConstructorError(None, None, f"repeated key {name!r}", key.start_mark)
            seen.add(name)
        return super().construct_mapping(node, deep)


WorkflowLoader.yaml_implicit_resolvers = {
    first: [(tag, pattern) for tag, pattern in resolvers if tag != BOOL]
    for first, resolvers in yaml.SafeLoader.yaml_implicit_resolvers.items()
}
WorkflowLoader.add_implicit_resolver(BOOL, re.compile(r"^(?:true|True|TRUE|false|False|FALSE)$"), list("tTfF"))


def queue_problems(section):
    """GitHub supports queuing several runs. actionlint 1.7.12 still rejects the queue key."""
    concurrency = section.get("concurrency")
    if not isinstance(concurrency, dict) or "queue" not in concurrency:
        return []
    if concurrency["queue"] not in ("single", "max"):
        return ["concurrency.queue needs single or max"]
    if concurrency["queue"] == "max" and concurrency.get("cancel-in-progress") is True:
        return ["queue: max conflicts with cancel-in-progress: true"]
    return []


def shape(document, sources=None):
    """What GitHub would refuse in a parsed workflow, one line each."""
    if not isinstance(document, dict):
        return ["the file is not a mapping"]
    problems = queue_problems(document)
    if "on" not in document:
        problems.append("no `on` trigger")
    jobs = document.get("jobs")
    if not isinstance(jobs, dict) or not jobs:
        return [*problems, "`jobs` is not a non-empty mapping"]
    for name, job in jobs.items():
        if not isinstance(job, dict):
            problems.append(f"job {name}: not a mapping")
            continue
        problems.extend(f"job {name}: {problem}" for problem in queue_problems(job))
        if "uses" in job:
            if not named(job["uses"]):
                problems.append(f"job {name}: `uses` names no workflow")
            if "steps" in job or "runs-on" in job:
                problems.append(f"job {name}: a reusable-workflow call takes neither `steps` nor `runs-on`")
            continue
        if "runs-on" not in job:
            problems.append(f"job {name}: neither `runs-on` nor `uses`")
        steps = job.get("steps")
        if not isinstance(steps, list) or not steps:
            problems.append(f"job {name}: `steps` is not a non-empty list")
            continue
        for index, step in enumerate(steps, 1):
            if not isinstance(step, dict):
                problems.append(f"job {name} step {index}: not a mapping")
            elif ("run" in step) == ("uses" in step):
                problems.append(f"job {name} step {index}: needs exactly one of `run` or `uses`")
            elif "run" in step and not named(step["run"]):
                problems.append(f"job {name} step {index}: `run` is not a non-empty string")
            elif "uses" in step and not named(step["uses"]):
                problems.append(f"job {name} step {index}: `uses` names no action")
            elif sources is not None and step.get("uses", "").startswith(f"./{ACTIONS}/"):
                folder = step["uses"][2:].rstrip("/")
                if not any(f"{folder}/action.{ext}" in sources for ext in ("yaml", "yml")):
                    problems.append(f"job {name} step {index}: no local action in {folder}")
    return problems


def named(value):
    return isinstance(value, str) and bool(value.strip())


def expressions(value):
    """GitHub evaluates step guards even without the expression delimiters."""
    if isinstance(value, dict):
        for key, item in value.items():
            if key == "if" and isinstance(item, str) and "${{" not in item:
                yield item
            else:
                yield from expressions(item)
    elif isinstance(value, list):
        for item in value:
            yield from expressions(item)
    elif isinstance(value, str):
        yield from re.findall(r"\$\{\{(.*?)\}\}", value, re.DOTALL)


def input_problems(action):
    """Read property names outside quoted strings, including in nested step arguments."""
    inputs = action.get("inputs") or {}
    if not isinstance(inputs, dict):
        yield "composite inputs must be a mapping"
        return
    declared = {str(key).lower() for key in inputs}
    reference = re.compile(r"(?<![\w.-])inputs\s*\.\s*([a-z_][\w-]*|\*)?", re.I)
    for expression in expressions(action):
        code = re.sub(r"'(?:[^']|'')*'", "''", expression)
        for match in reference.finditer(code):
            key = match[1]
            if key is None:
                yield f"missing property after inputs. in {expression.strip()}"
            elif key != "*" and key.lower() not in declared:
                yield f"undeclared input inputs.{key}"


def problems(name, text, sources=None):
    try:
        document = yaml.load(text, Loader=WorkflowLoader)
    except yaml.YAMLError as error:
        return [f"{name}: does not parse: {' '.join(str(error).split())}"]
    if name.startswith(f"{ACTIONS}/"):
        runs = document.get("runs") if isinstance(document, dict) else None
        if not isinstance(runs, dict) or runs.get("using") != "composite":
            return [f"{name}: expected a composite action"]
        steps = runs.get("steps")
        issues = shape({"on": "push", "jobs": {"composite": {"runs-on": "caller", "steps": steps}}}, sources)
        issues.extend(input_problems(document))
        if isinstance(steps, list):
            for index, step in enumerate(steps, 1):
                if isinstance(step, dict) and "run" in step and not named(step.get("shell")):
                    issues.append(f"step {index}: a composite run step needs a shell")
        return [f"{name}: {problem}" for problem in issues]
    return [f"{name}: {problem}" for problem in shape(document, sources)]


def files(head):
    """({workflow path: text}, {actionlint config path: text}) at `head`, or in the working tree."""
    if head is None:
        workflows = {f"{FOLDER}/{path.name}": path.read_text(encoding="utf-8") for path in sorted((ROOT / FOLDER).glob("*")) if path.suffix in (".yml", ".yaml")}
        workflows.update({path.relative_to(ROOT).as_posix(): path.read_text(encoding="utf-8")
                          for path in sorted((ROOT / ACTIONS).rglob("action.*")) if path.suffix in (".yml", ".yaml")})
        return workflows, {name: (ROOT / name).read_text(encoding="utf-8") for name in CONFIGS if (ROOT / name).is_file()}
    listing = subprocess.run(["git", "ls-tree", "-r", "-z", "--name-only", head, "--", f"{FOLDER}/", f"{ACTIONS}/", *CONFIGS], cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
    if listing.returncode:
        sys.exit(f"Cannot list {head}: {listing.stderr.strip()}")
    shown = lambda name: subprocess.run(["git", "show", f"{head}:{name}"], cwd=ROOT, capture_output=True, check=True).stdout.decode("utf-8")
    names = [name for name in listing.stdout.split("\0") if name]
    workflows = {name: shown(name) for name in names if name.startswith(f"{FOLDER}/") and name.endswith((".yml", ".yaml"))}
    workflows.update({name: shown(name) for name in names if name.startswith(f"{ACTIONS}/") and name.endswith(("/action.yml", "/action.yaml"))})
    return workflows, {name: shown(name) for name in names if name in CONFIGS}


def actionlint(workflows, configs):
    """actionlint's exit code on the files, or None when it is not installed."""
    program = shutil.which("actionlint")
    if program is None:
        return None
    with tempfile.TemporaryDirectory() as scratch:
        Path(scratch, ".git").mkdir()
        for name, text in {**workflows, **configs}.items():
            path = Path(scratch, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        config = ["-config-file", min(configs)] if configs else []
        paths = [name for name in workflows if name.startswith(f"{FOLDER}/")]
        return subprocess.run([program, "-no-color", *config, *paths], cwd=scratch).returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--head", metavar="REV", help="check a revision instead of the working tree")
    args = parser.parse_args()
    workflows, configs = files(args.head)
    found = [problem for name, text in workflows.items() for problem in problems(name, text, workflows)]
    for problem in found:
        print(problem)
    linted = actionlint(workflows, configs) if workflows else 0
    if linted is None:
        print("not run here: actionlint (not installed)")
    elif linted:
        print(f"actionlint failed with exit {linted}")
    actions = sum(name.startswith(f"{ACTIONS}/") for name in workflows)
    print(f"{len(workflows) - actions} workflow file(s), {actions} action(s), {len(found)} YAML problem(s)")
    return 1 if found or linted else 0


if __name__ == "__main__":
    sys.exit(main())
