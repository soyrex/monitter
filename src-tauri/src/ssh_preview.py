"""One bounded read over SSH stdio. Never start a server or enumerate a folder."""
import base64
import json
import os
from pathlib import Path
import stat
import sys
from html.parser import HTMLParser
from urllib.parse import unquote, urlsplit

LIMIT = 20 * 1024 * 1024
ASSETS = {".css", ".js", ".mjs", ".png", ".jpg", ".jpeg", ".gif", ".webp",
          ".svg", ".ico", ".avif", ".woff", ".woff2", ".ttf", ".otf"}


def read(path, budget, owned=False):
    # Reopen the resolved path by directory descriptor, so a concurrent rename
    # cannot substitute a symlink after the containment check.
    flags = os.O_RDONLY | os.O_NOFOLLOW
    parent = os.open("/", flags | os.O_DIRECTORY)
    try:
        for part in path.parts[1:-1]:
            child = os.open(part, flags | os.O_DIRECTORY, dir_fd=parent)
            os.close(parent)
            parent = child
        fd = os.open(path.name, flags | os.O_NONBLOCK, dir_fd=parent)
    finally:
        os.close(parent)
    with os.fdopen(fd, "rb") as stream:
        info = os.fstat(fd)
        if owned and info.st_uid != os.getuid():
            raise ValueError("The temporary file belongs to another user.")
        if not stat.S_ISREG(info.st_mode):
            raise ValueError("The remote path is not a regular file.")
        if info.st_size > budget:
            raise ValueError("The remote preview exceeds 20 MiB.")
        data = stream.read(budget + 1)
        if len(data) > budget or len(data) != info.st_size:
            raise ValueError("The remote file changed during transfer.")
        return data


class Assets(HTMLParser):
    def __init__(self, root, budget, owned):
        super().__init__()
        self.root, self.budget, self.owned = root, budget, owned
        self.files = {}
        self.remaining = 64

    def handle_starttag(self, tag, attrs):
        if tag not in ("img", "script", "link", "source"):
            return
        ref = dict(attrs).get("href" if tag == "link" else "src")
        if not ref or len(ref) > 1024 or self.remaining <= 0:
            return
        url = urlsplit(ref)
        rel = Path(unquote(url.path))
        if (url.scheme or url.netloc or rel.is_absolute() or ".." in rel.parts
                or rel.suffix.lower() not in ASSETS or str(rel) in self.files):
            return
        self.remaining -= 1
        try:
            path = (self.root / rel).resolve(strict=True)
            if self.root not in path.parents or path.suffix.lower() not in ASSETS:
                return
            data = read(path, self.budget, self.owned)
        except (OSError, RuntimeError):
            return
        self.budget -= len(data)
        self.files[str(rel)] = base64.b64encode(data).decode("ascii")


def preview(cwd, name):
    root = Path(cwd).expanduser().resolve(strict=True)
    candidate = root / Path(name).expanduser()
    path = candidate.resolve(strict=True)
    # Agents often generate standalone reports outside their checkout in /tmp.
    temporary = root not in path.parents
    if temporary:
        temps = [Path(p) for p in ("/tmp", "/var/tmp", os.getenv("TMPDIR")) if p and p != "/"]
        if (not Path(name).is_absolute() or ".." in candidate.parts
                or root in candidate.parents or candidate.is_symlink()
                or not any(t.resolve() in path.parents and
                           (t in candidate.parents or t.resolve() in candidate.parents) for t in temps)):
            raise ValueError("The file is outside the task folder and remote temporary folders.")
    data = read(path, LIMIT, temporary)
    assets = {}
    if Path(name).suffix.lower() in (".html", ".htm"):
        if path.suffix.lower() not in (".html", ".htm"):
            raise ValueError("The remote link does not resolve to an HTML file.")
        parser = Assets(path.parent, LIMIT - len(data), temporary)
        parser.feed(data.decode("utf-8", "replace"))
        parser.close()
        assets = parser.files
    print(json.dumps(dict(data=base64.b64encode(data).decode("ascii"), assets=assets)))


try:
    preview(*sys.argv[1:])
except (OSError, RuntimeError, ValueError) as error:
    sys.exit("Remote preview: " + str(error))
