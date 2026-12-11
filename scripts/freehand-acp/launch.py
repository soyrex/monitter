#!/usr/bin/python3 -I
"""Start the bundled adapter with the Python environment that owns Freehand."""
import os
from pathlib import Path
import sys


def main():
    launcher = Path(__file__).resolve()
    dirs = [Path.home() / ".local/bin", *map(Path, os.get_exec_path())]
    for directory in dirs:
        if not directory.is_absolute() or directory.resolve() == Path.cwd():
            continue
        cli = directory / "freehand"
        if not cli.is_file() or not os.access(cli, os.X_OK) or cli.samefile(launcher):
            continue
        python = cli.resolve().with_name("python")
        if python.is_file() and os.access(python, os.X_OK):
            os.execv(python, [str(python), "-IB", str(launcher.with_name("adapter.py")), *sys.argv[1:]])
    sys.exit("Install the Freehand Python CLI with uv or pipx to use this profile.")


if __name__ == "__main__":
    main()
