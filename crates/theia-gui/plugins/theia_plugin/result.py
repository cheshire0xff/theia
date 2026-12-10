"""Tell Theia what a plugin wrote, so its finished notice can compare it.

Theia gives each run an empty file, named in THEIA_RESULT, and reads it
when the run ends: each `output=<path>` line names a file written. This
works like GitHub Actions' $GITHUB_OUTPUT. Run by hand, outside Theia,
there is no such file, and nothing is written.
"""

from __future__ import annotations

import os
from pathlib import Path

VARIABLE = "THEIA_RESULT"


def output(path: Path | str) -> None:
    """Name a file the plugin wrote. Call it once for each, the one to
    compare with first."""
    result = os.environ.get(VARIABLE)
    if not result:
        return
    text = str(Path(path).resolve())
    if "\n" in text or "\r" in text:
        raise ValueError(f"A path with a line break can't be named: {text!r}")
    with open(result, "a", encoding="utf-8") as file:
        file.write(f"output={text}\n")
