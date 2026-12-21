"""Lists the licences of everything linked into the console program.

--check fails when a crate linked for the console has a licence outside
ALLOWED. Given a path, the tool writes there the notices every copy of the
program carries: the fonts, libctru, newlib, Mozilla's root certificates, Rust's
standard library and each crate, with the licence texts they ship, and the
palettes the themes take their colours from. A crate that ships no text takes
tools/credits/<licence>.txt with its authors filled in.

Usage: python3 -I tools/credits.py (--check | PATH)
"""
import json
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
TEMPLATES = os.path.join(HERE, "credits")
TARGET = "armv6k-nintendo-3ds"
PROGRAM = "app"
STD_ROOTS = ("std", "panic_unwind")
RUST_AUTHORS = "The Rust Project Developers"
ALLOWED = ("MIT", "Zlib", "BSD-3-Clause", "0BSD", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "OFL-1.1")
SUFFIXES = {"MIT": "MIT", "Zlib": "ZLIB", "BSD-3-Clause": "BSD", "0BSD": "0BSD", "Apache-2.0": "APACHE"}
FONTS = (("Inter", "ui/fonts/OFL.txt"), ("Noto Sans Symbols 2", "ui/fonts/OFL-Noto.txt"))
LIBRARIES = (("libctru", "libctru.txt"), ("newlib", "newlib.txt"))
DATA = (("Mozilla's root certificates", "mozilla-roots.txt"),)
PALETTES = (
    ("Gruvbox", "gruvbox.txt"),
    ("Catppuccin", "catppuccin.txt"),
    ("Winamp", "winamp.txt"),
    ("Balatro", "balatro.txt"),
)
TEXT_NAME = re.compile(r"(LICEN[CS]E|COPYING|UNLICENSE)([-.].*)?\Z", re.IGNORECASE)
NOTICE_NAME = re.compile(r"(NOTICE|COPYRIGHT)([-.].*)?\Z", re.IGNORECASE)
SOURCE_ROOT = (".cargo-ok", ".cargo-checksum.json", ".git", "Cargo.lock")
TOKEN = re.compile(r"\(|\)|/|[^\s()/]+")
FENCE = "````"


def choices(expression):
    """An SPDX expression as the sets of licences that satisfy it."""
    tokens = ["OR" if token == "/" else token for token in TOKEN.findall(expression)]
    found, rest = either(tokens)
    if rest:
        raise ValueError(f"unreadable licence {expression!r}")
    return found


def either(tokens):
    found, tokens = both(tokens)
    while tokens[:1] == ["OR"]:
        more, tokens = both(tokens[1:])
        found = found + more
    return found, tokens


def both(tokens):
    found, tokens = one(tokens)
    while tokens[:1] == ["AND"]:
        more, tokens = one(tokens[1:])
        found = [left + right for left in found for right in more]
    return found, tokens


def one(tokens):
    if tokens[:1] == ["("]:
        found, tokens = either(tokens[1:])
        if tokens[:1] != [")"]:
            raise ValueError("unclosed licence group")
        return found, tokens[1:]
    if not tokens or tokens[0] in ("AND", "OR", "WITH", ")"):
        raise ValueError("a licence is missing")
    if tokens[1:2] == ["WITH"] and len(tokens) > 2:
        return [[f"{tokens[0]} WITH {tokens[2]}"]], tokens[3:]
    return [[tokens[0]]], tokens[1:]


def is_allowed(expression):
    return any(all(name in ALLOWED for name in choice) for choice in choices(expression))


def chosen(expression):
    """The allowed licences to follow for `expression`, preferred first."""
    allowed = [choice for choice in choices(expression) if all(name in ALLOWED for name in choice)]
    allowed = [sorted(set(choice), key=ALLOWED.index) for choice in allowed]
    if not allowed:
        raise ValueError(f"no allowed licence in {expression!r}")
    return min(allowed, key=lambda choice: (len(choice), [ALLOWED.index(name) for name in choice]))


def linked(metadata, roots):
    """Packages that `roots` link, themselves included, by name order."""
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    packages = {package["id"]: package for package in metadata["packages"]}
    seen = set()
    stack = [package["id"] for package in metadata["packages"] if package["name"] in roots]
    while stack:
        found = stack.pop()
        if found not in seen:
            seen.add(found)
            normal = (dep for dep in nodes[found]["deps"] if any(k["kind"] is None for k in dep["dep_kinds"]))
            stack.extend(dep["pkg"] for dep in normal)
    return sorted((packages[found] for found in seen), key=lambda package: (package["name"], package["version"]))


def foreign(metadata, roots):
    """What `roots` link, without the workspace's own crates."""
    own = set(metadata["workspace_members"])
    return [package for package in linked(metadata, roots) if package["id"] not in own]


def texts_folder(manifest):
    """The folder with the crate's licence files, up to its source root."""
    folder = os.path.dirname(manifest)
    while True:
        names = os.listdir(folder)
        if any(TEXT_NAME.match(name) or NOTICE_NAME.match(name) for name in names):
            return folder
        parent = os.path.dirname(folder)
        if any(marker in names for marker in SOURCE_ROOT) or parent == folder:
            return None
        folder = parent


def read(path):
    with open(path, encoding="utf-8", errors="replace") as file:
        return file.read().strip("\n") + "\n"


def holders(package, default):
    names = [re.sub(r"\s*<[^>]*>", "", author) for author in package.get("authors") or []]
    return ", ".join(names) if names else default.format(name=package["name"])


def texts(package, default):
    """The licence and notice texts `package` must carry."""
    names = chosen(package.get("license") or "")
    folder = texts_folder(package["manifest_path"])
    files = sorted(os.listdir(folder)) if folder else []
    found, plain = [], [name for name in files if TEXT_NAME.match(name) and "-" not in name]
    for licence in names:
        suffix = "-" + SUFFIXES.get(licence.split(" WITH ")[0], "?")
        own = [name for name in files if TEXT_NAME.match(name) and os.path.splitext(name)[0].upper().endswith(suffix)]
        if own:
            found.append(read(os.path.join(folder, own[0])))
        elif plain:
            found.append(read(os.path.join(folder, plain[0])))
        else:
            template = os.path.join(TEMPLATES, licence + ".txt")
            if not os.path.exists(template):
                raise ValueError(f"{package['name']} ships no {licence} text and none is kept")
            found.append(read(template).replace("{holders}", holders(package, default)))
    found += [read(os.path.join(folder, name)) for name in files if NOTICE_NAME.match(name)]
    return list(dict.fromkeys(found))


def table(packages, default, numbers):
    """A Markdown table of `packages`; texts get numbers in `numbers`."""
    lines = ["| Crate | Version | Licence | Texts |", "|---|---|---|---|"]
    for package in packages:
        refs = [numbers.setdefault(text, (len(numbers) + 1, []))[0] for text in texts(package, default)]
        for text in texts(package, default):
            numbers[text][1].append(package["name"])
        listed = ", ".join(str(ref) for ref in refs)
        lines.append(f"| {package['name']} | {package['version']} | {package['license']} | {listed} |")
    return lines


def render(crates, std):
    """The whole notices file."""
    claim = "KGB contains the works below; their licences travel with every copy."
    lines = ["# Third-party notices", "", claim, ""]
    lines += ["## Fonts", ""]
    for name, path in FONTS:
        lines += [f"### {name}", "", FENCE, read(os.path.join(ROOT, path)).rstrip("\n"), FENCE, ""]
    for title, kept in (("C libraries", LIBRARIES), ("Data", DATA), ("Colour palettes", PALETTES)):
        lines += [f"## {title}", ""]
        for name, path in kept:
            lines += [f"### {name}", "", FENCE, read(os.path.join(TEMPLATES, path)).rstrip("\n"), FENCE, ""]
    numbers = {}
    lines += ["## Rust standard library", ""] + table(std, RUST_AUTHORS, numbers) + [""]
    lines += ["## Crates", ""] + table(crates, "the {name} authors", numbers) + [""]
    for text, (number, users) in sorted(numbers.items(), key=lambda item: item[1][0]):
        lines += [f"### Text {number}", "", "For " + ", ".join(dict.fromkeys(users)) + ".", ""]
        lines += [FENCE, text.rstrip("\n"), FENCE, ""]
    return "\n".join(lines)


def run(*args, cwd=ROOT):
    return subprocess.run(args, cwd=cwd, capture_output=True, check=True, text=True).stdout


def crate_metadata():
    return json.loads(run("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET))


def std_metadata():
    library = os.path.join(run("rustc", "--print", "sysroot").strip(), "lib", "rustlib", "src", "rust", "library")
    vendor = ["--config", 'source.crates-io.replace-with="std-vendor"']
    vendor += ["--config", f'source.std-vendor.directory="{os.path.join(library, "vendor")}"']
    args = ["--locked", "--offline", "--format-version", "1", "--filter-platform", TARGET]
    return json.loads(run("cargo", "metadata", *args, "--manifest-path", os.path.join(library, "Cargo.toml"), *vendor))


def main(argv):
    if argv == ["--check"]:
        crates = foreign(crate_metadata(), [PROGRAM])
        wrong = [package for package in crates if not is_allowed(package["license"] or "")]
        for package in wrong:
            name = f"{package['name']} {package['version']}"
            print(f"{name}: licence {package['license']} is not allowed", file=sys.stderr)
        return 1 if wrong else 0
    if len(argv) != 1 or argv[0].startswith("-"):
        print(__doc__.strip().split("\n")[-1], file=sys.stderr)
        return 2
    text = render(foreign(crate_metadata(), [PROGRAM]), linked(std_metadata(), STD_ROOTS))
    with open(argv[0], "w", encoding="utf-8") as file:
        file.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
