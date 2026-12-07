"""Summarise runs side by side: actions Bombadil took, violations, and click counts the page saw."""

from __future__ import annotations

import json
import re
from collections import Counter
from dataclasses import dataclass
from pathlib import Path
from typing import Annotated

import typer
from rich.console import Console
from rich.table import Table

ACTION = re.compile(r"^\d\d:\d\d\.\d+ (Clicking|Double-clicking|Dragging|Waiting)")
VIOLATION = re.compile(r"^(\w+) was violated:")


@dataclass(frozen=True)
class RunSummary:
    name: str
    mode: str
    actions: Counter[str]
    violations: Counter[str]
    click_details: Counter[int]
    dblclicks: int
    undelivered: int


def summarise(run_dir: Path) -> RunSummary:
    actions: Counter[str] = Counter()
    violations: Counter[str] = Counter()
    for line in (run_dir / "bombadil.log").read_text(encoding="utf-8").splitlines():
        if m := ACTION.match(line):
            actions[m[1]] += 1
        elif m := VIOLATION.match(line):
            violations[m[1]] += 1

    details: Counter[int] = Counter()
    dblclicks = 0
    page_log = run_dir / "page-events.jsonl"
    if page_log.exists():
        for line in page_log.read_text(encoding="utf-8").splitlines():
            for event in json.loads(line)["events"]:
                if event["type"] == "click":
                    details[int(event["detail"])] += 1
                elif event["type"] == "dblclick":
                    dblclicks += 1

    mode, undelivered = "?", 0
    for line in (run_dir / "input.jsonl").read_text(encoding="utf-8").splitlines():
        event = json.loads(line)
        mode = event.get("mode", mode)
        undelivered += event.get("delivered") is False
    return RunSummary(run_dir.name, mode, actions, violations, details, dblclicks, undelivered)


def _fmt(counter: Counter[str] | Counter[int]) -> str:
    return ", ".join(f"{k}: {v}" for k, v in sorted(counter.items())) or "none"


def main(
    runs: Annotated[list[Path], typer.Argument(help="Run folders", exists=True, file_okay=False)],
) -> None:
    """Print one row per run folder."""
    table = Table(
        "run", "input", "actions", "violations", "click detail: count", "dblclick", "undelivered"
    )
    for summary in (summarise(r) for r in runs):
        table.add_row(
            summary.name, summary.mode, _fmt(summary.actions), _fmt(summary.violations),
            _fmt(summary.click_details), str(summary.dblclicks), str(summary.undelivered),
        )  # fmt: skip
    Console(width=200).print(table)


if __name__ == "__main__":
    typer.run(main)
