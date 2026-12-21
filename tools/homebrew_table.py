"""The homebrew table's files: its layout, packing, patches and git history.

tools/homebrew.py writes the table; its notes describe the layout and the patches.
"""

import gzip
import hashlib
import os
import subprocess

TABLE = "homebrew.tsv.gz"
GZIP_LEVEL = 9
CHECKED = "checked"
PATCHES = "patches"
PATCH_SUFFIX = ".txt.gz"
WINDOW = 60
SOURCE_COLUMNS = "\thow\tplaces\tmarker\tgames\tsaves"
HEADER = "name\tversion\treleased\tids\tfiles\ttitle\tabout" + SOURCE_COLUMNS


def join(checked, rows):
    return "\n".join([checked, HEADER] + list(rows)) + "\n"


def digest_of(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def split_table(text):
    """The checked line and the rows of a table in our layout; None otherwise."""
    lines = text.split("\n")
    if len(lines) < 3 or lines[-1] != "" or lines[1] != HEADER or not lines[0].startswith(CHECKED + "\t"):
        return None
    return lines[0], lines[2:-1]


def patch(old, new):
    """The patch from table `old` to table `new`; None when clients need the whole table."""
    before, after = split_table(old), split_table(new)
    if before is None or after is None or old == new:
        return None
    gone, came = set(before[1]) - set(after[1]), set(after[1]) - set(before[1])
    lines = [f"from {digest_of(old)}", f"to {digest_of(new)}", after[0]]
    lines += ["-" + row for row in sorted(gone)] + ["+" + row for row in sorted(came)]
    text = "\n".join(lines) + "\n"
    return text if apply(old, text) == new else None


def apply(old, text):
    """Table `old` with patch `text` applied; None when it does not fit."""
    before, lines = split_table(old), text.split("\n")
    if before is None or len(lines) < 4 or lines[-1] != "" or lines[0] != f"from {digest_of(old)}":
        return None
    rows, edits = set(before[1]), lines[3:-1]
    for edit in (edit for edit in edits if edit[:1] == "-"):
        if edit[1:] not in rows:
            return None
        rows.remove(edit[1:])
    for edit in (edit for edit in edits if edit[:1] == "+"):
        if edit[1:] in rows:
            return None
        rows.add(edit[1:])
    if any(edit[:1] not in "-+" or not edit for edit in edits):
        return None
    if split_table(join(lines[2], [])) is None or not lines[2][len(CHECKED) + 1:].isdigit():
        return None
    new = join(lines[2], sorted(rows))
    return new if lines[1] == f"to {digest_of(new)}" else None


def patches(new, olds, window=WINDOW):
    """Patch texts by old hash for the newest `window` of `olds`, newest first."""
    seen = {digest_of(new)}
    kept = {}
    for old in olds:
        digest = digest_of(old)
        if digest in seen:
            continue
        seen.add(digest)
        if len(seen) > window + 1:
            break
        text = patch(old, new)
        if text is not None:
            kept[digest] = text
    return kept


def detached_env():
    """The environment without what points git at another repository."""
    return {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}


def git(folder, *args):
    result = subprocess.run(["git", "-C", folder, *args], capture_output=True, check=False, env=detached_env())
    return result.stdout if result.returncode == 0 else b""


def committed(folder, commit):
    """The table committed as `commit`; empty when none."""
    packed = git(folder, "show", f"{commit}:{TABLE}")
    return unpack(packed) if packed else ""


def history(folder):
    """Committed tables of `folder`, newest first, read as needed."""
    for commit in git(folder, "log", "--format=%H", "--", TABLE).decode("ascii").split():
        text = committed(folder, commit)
        if text:
            yield text


def publish_patches(out):
    """Writes patches/ for the table in `out`; every other patch goes."""
    new = read_table(out)
    folder = os.path.join(out, PATCHES)
    found = patches(new, history(out))
    os.makedirs(folder, exist_ok=True)
    for name in os.listdir(folder):
        if not name.endswith(PATCH_SUFFIX) or name[: -len(PATCH_SUFFIX)] not in found:
            os.remove(os.path.join(folder, name))
    for digest, text in found.items():
        write(os.path.join(folder, digest + PATCH_SUFFIX), text)
    return len(found)


def without_time(text):
    return text.split("\n", 1)[1:]


def pack(text):
    """The gzip file for `text`: the same bytes for the same text."""
    return gzip.compress(text.encode("utf-8"), GZIP_LEVEL, mtime=0)


def unpack(data):
    return gzip.decompress(data).decode("utf-8")


def read(path):
    """The text in `path`, unpacked when it ends in .gz; None without the file."""
    try:
        with open(path, "rb") as file:
            data = file.read()
    except FileNotFoundError:
        return None
    return unpack(data) if path.endswith(".gz") else data.decode("utf-8")


def write(path, text):
    part = path + ".part"
    with open(part, "wb") as file:
        file.write(pack(text) if path.endswith(".gz") else text.encode("utf-8"))
    os.replace(part, path)


def read_table(out):
    """The table in `out`; None without one."""
    return read(os.path.join(out, TABLE))
