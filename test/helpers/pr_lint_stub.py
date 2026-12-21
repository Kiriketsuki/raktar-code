"""A stand-in for pr_lint.py of kilint, for test/ci/ste_lint_test.sh.

It has the names that reusable-ste-lint.yml imports: Finding, text_findings,
changed_docs, findings_of, run_kilint and summary. It returns fixed findings,
so the test checks the annotation lines and the exit code without kilint.
"""

import os
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Finding:
    source: str
    path: str | None
    line: int
    col: int
    severity: str
    rule: str
    message: str
    suggestion: str


def text_findings(base, head, tmp):
    # The stub reports the PR body that the step read from the event file.
    body = os.environ.get("PR_BODY", "")
    out = []
    if "don't" in body:
        out.append(Finding("PR body", None, 3, 1, "error", "WRD001", "Do not use a contraction.", "do not"))
    if "warn" in body:
        out.append(Finding("commit abc1234", None, 1, 1, "warn", "SEN001", "The sentence is long.", ""))
    return out


def changed_docs(base, head):
    return [Path("docs/a.md")] if os.environ.get("STUB_DOCS") else []


def run_kilint(paths, profile):
    return ["stub"]


def findings_of(files, label_of):
    return [Finding("docs/a.md", "docs/a.md", 7, 2, "error", "PUN002", "No em-dash. 100% sure", "")]


def summary(found, checked):
    return f"stub summary: {len(found)} findings\n"
