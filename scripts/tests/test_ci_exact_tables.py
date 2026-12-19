"""The exact tables of remote reads and memory run daily, in daily-failure fixes and `ci:all` pull
requests, and nowhere else (docs/testing.md, "Exact tables, checked daily")."""

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = [ROOT / ".github" / "workflows" / name for name in ("ci.yml", "ci-platforms.yml")]


def evaluate(expression, event, head_ref="", labels=()):
    """A GitHub expression of the forms used here, with its operators' rules: `a && b` is b when a
    is truthy, else a; `a || b` is a when a is truthy, else b; an empty string is false."""
    context = {
        "github.event_name": repr(event),
        "github.head_ref": repr(head_ref),
        "github.event.pull_request.labels.*.name": repr(list(labels)),
    }
    py = expression
    py = re.sub(r"startsWith\(([^,]+), ([^)]+)\)", r"(\1).startswith(\2)", py)
    py = re.sub(r"contains\(([^,]+), ([^)]+)\)", r"((\2) in (\1))", py)
    for name, value in context.items():
        py = py.replace(name, value)
    py = py.replace("&&", " and ").replace("||", " or ").replace("!(", " not (")
    return eval(py)  # noqa: S307 - the workflow's own text, with constants only


def env(workflow, name):
    match = re.search(rf"^  {name}: \$\{{\{{ (.+) \}}\}}$", workflow.read_text(), re.M)
    assert match, f"{workflow.name}: no workflow-level {name}"
    return match.group(1)


def test_the_tables_run_daily_and_in_fixes_only():
    cases = [
        (("schedule",), True),
        (("workflow_dispatch",), True),
        (("pull_request", "ci-fix/abc123"), True),
        (("pull_request", "feature", ["ci:all"]), True),
        (("pull_request", "feature", ["ci:bench"]), False),
        (("push",), False),
        (("merge_group",), False),
    ]
    for workflow in WORKFLOWS:
        profile, addopts = env(workflow, "NEXTEST_PROFILE"), env(workflow, "PYTEST_ADDOPTS")
        for args, run in cases:
            assert evaluate(profile, *args) == ("default" if run else "pr"), (workflow.name, args)
            assert evaluate(addopts, *args) == ("" if run else "--ignore=tests/test_memory_scaling.py"), (workflow.name, args)


def test_the_exact_tables_workflow_installs_what_the_python_table_needs():
    """A module the Python memory test skips without is installed, or the job passes unchecked."""
    needed = re.findall(r'importorskip\("([^"]+)"\)', (ROOT / "python" / "tests" / "test_memory_scaling.py").read_text())
    install = re.search(r"pip install (.+)", (ROOT / ".github" / "workflows" / "exact-tables.yml").read_text()).group(1).split()
    assert needed and not set(needed) - set(install), (needed, install)
