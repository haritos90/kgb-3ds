"""Writes the app's homebrew table from Universal-DB and a few GitHub repositories.

An entry counts when it ships a 3DS download (.cia or .3dsx), whatever system
it is listed under. tools/homebrew/ids.tsv gives title IDs to Universal-DB
apps that list none. tools/homebrew/github.tsv names apps by repository: an
app Universal-DB lists gains the IDs and file names given there, such as
GodMode9.firm; an app it lacks takes its version from the repository's latest
release. When the release cannot be read, the row of the table already there
stays. Each row also carries a title (only where it differs from the name) and
a one-line description: Universal-DB's, or the repository's for github.tsv apps.
tools/homebrew/sources.tsv tells the app where an app's installed version
lives: how (luma, firm, file or title), the places (paths, `*.ext` for a folder's
files, joined by |) and the text before the version. Rows with those columns
empty take their version from the installed title. For a launcher it also
names its game folders and where their saves go:

    games   kind:default[:file[:key]] joined by |; kind is ds, dsi or gba.
            The file names the folder: an ini key (name, or [section]name),
            else its whole text; default stands in when it names none.
    saves   folder[:file:key:on]: saves sit in folder (relative: inside each
            game's folder, then beside the game) while the file's value is on
            or missing; otherwise, or with no folder, beside each game.

homebrew.tsv.gz holds the table in the layout of
server::homebrew::Releases::serialize, gzipped the same way every time (no
name, time 0, best level); homebrew.sha256 holds the SHA-256 of the unpacked
table, then a second line signed<TAB><seconds> with the run's time. The table
stays as it is while the apps are the same as in the table already there; the
hash file is written again only for a new table or once its time is more than
seven days old. Consoles take that time, once its signature holds, as the
earliest moment it can be now: certificates that ended before it fail. Older
consoles read only the first word. A plain homebrew.tsv from an earlier run is
read, then removed. Before it writes anything, the tool refuses a time that
tools/homebrew_time.py says may not be signed; --clock gives the Date of a
server's answer in this run, and without it the tool writes nothing.
The table workflow signs homebrew.sha256 into homebrew.sha256.sig at each run.
The three files, placed in the import folder of the app's folder on the card,
stand in for a download.
Rows are sorted and unique, so
a patch can name rows without saying where they go.

A table that lost rows or a named app is refused; --allow-shrink lets it through.

With --history, a changed table also writes patches/<old hash>.txt.gz for each
of the last WINDOW published versions, read from the git history in DIR.
Each patch leads from that version straight to the new one:

    from <old hash>
    to <new hash>
    checked<TAB><seconds>        the new table's first line
    -<row>                       a row the old table has and the new lacks
    +<row>                       a row the new table has and the old lacks

Usage: python3 -I tools/homebrew.py --clock HTTP_DATE [--source PATH_OR_URL] [--out DIR] [--now SECONDS] [--history] [--github PATH] [--ids PATH] [--sources PATH] [--allow-shrink]
"""
import argparse
import json
import os
import re
import sys
import time
import urllib.request

# Run with -I, Python leaves the tool's own folder off the path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from homebrew_table import (
    CHECKED,
    SOURCE_COLUMNS,
    TABLE,
    digest_of,
    join,
    publish_patches,
    read,
    read_table,
    split_table,
    without_time,
    write,
)
from homebrew_time import SIGNED, Refused, check_signable, clock_time, is_due

SOURCE = "https://db.universal-team.net/unistore/universal-db.unistore"
HASH = "homebrew.sha256"
SHRINK_SHARE = 0.9
SOURCE_COUNT = SOURCE_COLUMNS.count("\t")
ABOUT_LIMIT = 90
CUT = "..."
SHORTCODE = re.compile(r":[a-z0-9_+-]+:")
SEPARATOR = "|"
CONSOLE = "3ds"
HOMEBREW_FOLDER = "%3DSX%/"
HOMEBREW_EXTENSION = ".3dsx"
DATE = re.compile(r"[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])\Z")
DATE_LENGTH = 10
MAX_ID = 0xFFFFFFFF
ARCHIVES = (".cia", HOMEBREW_EXTENSION)
SOURCES_HEADER = "name" + SOURCE_COLUMNS
HOWS = ("luma", "firm", "file", "title")
GAME_KINDS = ("ds", "dsi", "gba")
PART = ":"
FOLDER_PARTS = 4
SAVES_SWITCHED_PARTS = 4
SOURCES_TABLE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "homebrew", "sources.tsv")
GITHUB_HEADER = "repo\tname\tids\tfiles"
IDS_HEADER = "name\tids"
IDS_TABLE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "homebrew", "ids.tsv")
MAX_TITLE_ID = 0xFFFFFFFFFFFFFFFF
GITHUB_TABLE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "homebrew", "github.tsv")
REPO_URL = "https://api.github.com/repos/{}"
RELEASE_URL = REPO_URL + "/releases/latest"
TIMEOUT_SECONDS = 60
ATTEMPTS = 3
USER_AGENT = "kgb-homebrew-table"


def clean(text):
    """Tabs, breaks and | become spaces, as in Rust's `clean`."""
    parts = re.split(r"[|\x00-\x1f\x7f-\x9f]", text)
    return " ".join(part for part in parts if part)


def text(info, key):
    value = info.get(key)
    return value if isinstance(value, str) else ""


def strings(info, key):
    value = info.get(key)
    return [item for item in value if isinstance(item, str)] if isinstance(value, list) else []


def released(info):
    day = text(info, "last_updated")[:DATE_LENGTH]
    return day if DATE.match(day) else ""


def ids(info):
    value = info.get("title_ids")
    items = value if isinstance(value, list) else []
    whole = (item for item in items if isinstance(item, int) and not isinstance(item, bool))
    return [item for item in whole if 0 <= item <= MAX_ID]


def files(info):
    paths = (path for path in strings(info, "installed_files") if path.startswith(HOMEBREW_FOLDER))
    names = (path[len(HOMEBREW_FOLDER):] for path in paths)
    return [name for name in names if is_homebrew_file(name)]


def is_homebrew_file(name):
    end = name[-len(HOMEBREW_EXTENSION):]
    return len(name) > len(HOMEBREW_EXTENSION) and end.isascii() and end.lower() == HOMEBREW_EXTENSION


def is_3ds(info):
    return any(console.isascii() and console.lower() == CONSOLE for console in strings(info, "console"))


def names(value):
    """Every string under `value`, however deep."""
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for key, item in value.items():
            yield key
            yield from names(item)
    elif isinstance(value, list):
        for item in value:
            yield from names(item)


def is_archive(name):
    return name.isascii() and name.lower().endswith(ARCHIVES)


def ships_3ds(entry):
    """Whether the entry lists 3DS as its system or offers a .cia or .3dsx."""
    info = entry["info"]
    others = {key: item for key, item in entry.items() if key != "info"}
    return is_3ds(info) or any(is_archive(name) for name in names(others))


def shorten(value):
    """One line of at most ABOUT_LIMIT characters, cut at a word."""
    line = " ".join(SHORTCODE.sub(" ", clean(value)).split())
    if len(line) <= ABOUT_LIMIT:
        return line
    room = ABOUT_LIMIT - len(CUT)
    head = line[:room + 1]
    words = head.rsplit(" ", 1)[0] if " " in head else line[:room]
    return words.rstrip(" ,;:-") + CUT


def about_fields(name, title, description):
    """The title column (empty when it is the name) and the description column."""
    shown = clean(title)
    return "" if shown == clean(name) else shown, shorten(description)


def row(info, extra=None, more=None):
    """The table row for `info`.

    `extra` maps lower-case names to IDs for apps without any; `more` maps
    them to the IDs, file names and (title, description) github.tsv adds.
    """
    key = clean(text(info, "title")).casefold()
    more_ids, more_files, about = (more or {}).get(key, ([], [], ("", "")))
    numbers = unique((ids(info) or (extra or {}).get(key, [])) + more_ids)
    hexes = SEPARATOR.join(format(number, "X") for number in numbers)
    names = SEPARATOR.join(unique([clean(name) for name in files(info)] + more_files))
    name = clean(text(info, "title"))
    title, description = about_fields(name, about[0] or name, about[1] or text(info, "description"))
    fields = [name, clean(text(info, "version")), clean(released(info)), hexes, names, title, description]
    return "\t".join(fields + [""] * SOURCE_COUNT)


def unique(items):
    """`items` in order, each once."""
    return list(dict.fromkeys(items))


def entries(store):
    content = store.get("storeContent") if isinstance(store, dict) else None
    if not isinstance(content, list):
        raise TypeError("no storeContent list")
    return [entry for entry in content if isinstance(entry, dict) and isinstance(entry.get("info"), dict)]


def table(store, now, extra=(), overrides=None, more=None, sources=None):
    """The table text for `store`, as fetched at `now`, with `extra` rows added."""
    rows = universal_rows(store, overrides, more) | set(extra)
    return join(f"{CHECKED}\t{now}", sorted(with_sources(rows, sources or {})))


def universal_rows(store, overrides=None, more=None):
    return {row(entry["info"], overrides, more) for entry in entries(store) if ships_3ds(entry)}


def parse_ids(text):
    """Title IDs from ids.tsv: lower-case name to a list of numbers."""
    lines = text.split("\n")
    if lines[0] != IDS_HEADER:
        raise ValueError("ids.tsv has no header")
    found = {}
    for line in (line for line in lines[1:] if line):
        fields = line.split("\t")
        if len(fields) != 2:
            raise ValueError("ids.tsv row with a wrong field count")
        numbers = [int(part, 16) for part in fields[1].split(SEPARATOR) if part]
        if any(not 0 <= number <= MAX_TITLE_ID for number in numbers):
            raise ValueError("ids.tsv title ID out of range")
        found[clean(fields[0]).casefold()] = numbers
    return found


def parse_github(text):
    """Apps from github.tsv: (repo, name, ids, files) per line after the header."""
    lines = text.split("\n")
    if lines[0] != GITHUB_HEADER:
        raise ValueError("github.tsv has no header")
    fields = (line.split("\t") for line in lines[1:] if line)
    apps = [tuple(item) for item in fields]
    if any(len(app) != len(GITHUB_HEADER.split("\t")) for app in apps):
        raise ValueError("github.tsv row with a wrong field count")
    return apps


def additions(apps, repos=None):
    """The IDs, file names and about github.tsv gives, by lower-case app name.

    `repos` maps a repository to its (title, description).
    """
    found = {}
    for repo, name, hexes, names in apps:
        numbers = [int(part, 16) for part in hexes.split(SEPARATOR) if part]
        files = [clean(part) for part in names.split(SEPARATOR) if part]
        found[clean(name).casefold()] = (numbers, files, (repos or {}).get(repo, ("", "")))
    return found


def repo_about(repo):
    """(title, description) from a repos/<repo> answer; empty when unusable."""
    if not isinstance(repo, dict):
        return "", ""
    return text(repo, "name"), text(repo, "description")


def describe_all(apps, describe):
    """Repository to (title, description) for each app `describe` can read."""
    found = {}
    for app in apps:
        try:
            found[app[0]] = repo_about(describe(app[0]))
        except (OSError, ValueError):
            continue
    return found


def known(rows, name, ids, files):
    """Whether one of `rows` is the app: same name, a title ID or a file."""
    for found in rows:
        other = found.split("\t")
        same = other[0].casefold() == name.casefold()
        shared = set(other[3].split(SEPARATOR)) & set(ids.split(SEPARATOR)) - {""}
        shared |= set(other[4].split(SEPARATOR)) & set(files.split(SEPARATOR)) - {""}
        if same or shared:
            return True
    return False


def release_row(app, release, about=("", "")):
    """The table row for `app` from a releases/latest answer; None when unusable."""
    _, name, hexes, names_ = app
    tag = release.get("tag_name") if isinstance(release, dict) else None
    if not isinstance(tag, str) or not tag:
        return None
    day = released({"last_updated": release.get("published_at", "")})
    title, description = about_fields(name, about[0] or name, about[1])
    fields = [clean(name), clean(tag), clean(day), hexes, names_, title, description]
    return "\t".join(fields + [""] * SOURCE_COUNT)


def github_rows(apps, universal, old_rows, fetch, repos=None):
    """Rows for the apps Universal-DB lacks; `fetch(repo)` gives the release or raises."""
    found = []
    for app in apps:
        if known(universal, app[1], app[2], app[3]):
            continue
        try:
            new = release_row(app, fetch(app[0]), (repos or {}).get(app[0], ("", "")))
        except (OSError, ValueError):
            new = None
        old = next((old for old in old_rows if old.split("\t")[0] == clean(app[1])), None)
        if new is None:
            new = old
        elif old is not None and not new.split("\t")[6]:
            fields = new.split("\t")
            fields[6] = old.split("\t")[6]
            new = "\t".join(fields)
        if new is not None:
            found.append(new)
    return found


def is_game_folder(folder):
    """Whether `folder` reads kind:default[:file[:key]] with a card path."""
    parts = folder.split(PART, FOLDER_PARTS - 1)
    return len(parts) >= 2 and parts[0] in GAME_KINDS and parts[1].startswith("/")


def is_saves_rule(rule):
    """Whether `rule` reads folder or folder:file:key:on."""
    parts = rule.split(PART, SAVES_SWITCHED_PARTS - 1)
    return len(parts) == 1 or (len(parts) == SAVES_SWITCHED_PARTS and parts[0] != "" and parts[1].startswith("/"))


def parse_sources(text):
    """Rows of sources.tsv: lower-case name to (how, places, marker, games, saves)."""
    lines = text.split("\n")
    if lines[0] != SOURCES_HEADER:
        raise ValueError("sources.tsv has no header")
    found = {}
    for line in (line for line in lines[1:] if line):
        fields = line.split("\t")
        if len(fields) != len(SOURCES_HEADER.split("\t")) or fields[1] not in HOWS:
            raise ValueError("sources.tsv row with a wrong layout")
        places = SEPARATOR.join(clean(part) for part in fields[2].split(SEPARATOR) if part)
        folders = [clean(part) for part in fields[4].split(SEPARATOR) if part]
        if not all(is_game_folder(folder) for folder in folders) or not is_saves_rule(clean(fields[5])):
            raise ValueError("sources.tsv row with a wrong game folder or saves rule")
        games = (SEPARATOR.join(folders), clean(fields[5]))
        found[clean(fields[0]).casefold()] = (fields[1], places, clean(fields[3])) + games
    return found


def with_sources(rows, sources):
    """`rows` with the source columns filled in by name."""
    def fill(line):
        fields = line.split("\t")
        how = sources.get(fields[0].casefold())
        return "\t".join(fields[:-SOURCE_COUNT] + list(how)) if how else line
    return {fill(line) for line in rows}


def refuse_shrink(old_rows, new, wanted):
    """Raises when `new` lost rows or lacks a wanted app."""
    rows = split_table(new)[1]
    if len(rows) < SHRINK_SHARE * len(old_rows):
        raise ValueError(f"the table shrank from {len(old_rows)} to {len(rows)} rows")
    missing = [name for name, ids, files in wanted if not known(rows, name, ids, files)]
    if missing:
        raise ValueError("the table lacks " + ", ".join(missing))


def update(out, store, now, apps=(), fetch=None, overrides=None, describe=None, sources=None, allow_shrink=False, clock=None):
    """Writes the table and its hash, signed at `now`; whether the apps changed."""
    old = read_table(out)
    parts = split_table(old) if old is not None else None
    old_rows = parts[1] if parts else []
    repos = describe_all(apps, describe) if describe else {}
    more = additions(apps, repos)
    universal = universal_rows(store, overrides, more)
    extra = github_rows(apps, universal, old_rows, fetch, repos) if apps else []
    new = table(store, now, extra, overrides, more, sources)
    if not allow_shrink:
        wanted = [app[1:] for app in apps] + [(name, "", "") for name in sources or {}]
        refuse_shrink(old_rows, new, wanted)
    changed = old is None or without_time(old) != without_time(new)
    kept = new if changed else old
    held, digest = read(os.path.join(out, HASH)), digest_of(kept)
    signed = f"{digest}\n{SIGNED}\t{now}\n" if is_due(held, digest, now) else None
    if signed:
        check_signable(held, signed, clock)
    if changed or not os.path.exists(os.path.join(out, TABLE)):
        write(os.path.join(out, TABLE), kept)
    if signed:
        write(os.path.join(out, HASH), signed)
    return changed


def load(source):
    if "://" not in source:
        with open(source, encoding="utf-8") as file:
            return json.load(file)
    request = urllib.request.Request(source, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
        return json.load(response)


def fetch_release(repo, url=RELEASE_URL):
    request = urllib.request.Request(url.format(repo), headers={"User-Agent": USER_AGENT})
    for attempt in range(ATTEMPTS):
        try:
            with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
                return json.load(response)
        except OSError:
            if attempt + 1 == ATTEMPTS:
                raise


def fetch_repo(repo):
    return fetch_release(repo, REPO_URL)


def main(argv):
    parser = argparse.ArgumentParser(description="Writes the app's homebrew table from Universal-DB.")
    parser.add_argument("--source", default=SOURCE, help="the unistore, a path or a URL")
    parser.add_argument("--out", default=".", help="the folder for the table and its hash")
    parser.add_argument("--now", type=int, default=None, help="seconds since 1970 to write as checked")
    parser.add_argument("--github", default=GITHUB_TABLE, help="the table of apps taken from GitHub releases")
    parser.add_argument("--sources", default=SOURCES_TABLE, help="where each app's installed version is read")
    parser.add_argument("--ids", default=IDS_TABLE, help="title IDs for Universal-DB apps that list none")
    parser.add_argument("--history", action="store_true", help="also write patches from the committed tables in --out")
    parser.add_argument("--allow-shrink", action="store_true", help="write a table that lost rows or a named app")
    parser.add_argument("--clock", help="the Date of a server's answer in this run; the time must lie near it")
    args = parser.parse_args(argv)
    now = int(time.time()) if args.now is None else args.now
    try:
        if args.clock is None:
            raise Refused("--clock is needed: the Date of a server's answer, such as GitHub's, in this run")
        clock = clock_time(args.clock)
        apps = parse_github(read(args.github) or GITHUB_HEADER + "\n")
        overrides = parse_ids(read(args.ids) or IDS_HEADER + "\n")
        sources = parse_sources(read(args.sources) or SOURCES_HEADER + "\n")
        store = load(args.source)
        changed = update(args.out, store, now, apps, fetch_release, overrides, fetch_repo, sources, args.allow_shrink, clock)
    except Refused as refusal:
        print(f"homebrew.py: refused, nothing written: {refusal}", file=sys.stderr)
        return 1
    print("table updated" if changed else "table unchanged")
    if changed and args.history:
        print(f"{publish_patches(args.out)} patches written")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
