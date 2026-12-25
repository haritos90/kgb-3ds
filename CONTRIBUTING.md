# Contributing

Issues, bug reports, translations, keyboard layouts and pull requests are welcome. All contributions are licensed under GPL-3.0-or-later.

## Ways to help

- **Bug reports:** include your 3DS model, Luma3DS version, KGB version, steps to reproduce, and the relevant lines from `System → Log`.
- **Translations and keyboards:** strings live in `lang/translations.tsv` and on-screen keyboards in `lang/keyboards/`.
- **Code and web UI:** open an issue before starting a large feature or UI change to agree on the direction first.

## Project layout

Most of KGB builds and tests on a regular computer without a 3DS:

| Area | What lives here | Keep out of it |
|---|---|---|
| `server` | HTTP, WebDAV, installs, file jobs and web pages (`server/web`, parts expanded via `{{part:...}}`) | Console calls and screen drawing |
| `ui` | Pure screen models, themes, fonts and rendering | `server` and console calls |
| `app` | Console app: `nav` and `lights` (host-tested), plus `plat` (libctru) and `run` (frame loop) | Logic `server` or `ui` can test on host |
| `lang` | Translated strings (`lang/translations.tsv`) and keyboards (`lang/keyboards/`) | Dependencies on other crates |
| `tools/` | Build helpers, tests and git hooks | Anything run on the console |

## Checks

Run `make check` before opening a pull request (CI runs it too):

- `make check-host`: `rustfmt`, Clippy (`-D warnings`), Rust and Python tests, web script lint (`node`, `deno`, `ruff`), licence check (`tools/credits.py`) and repository convention tests (`server/tests/conventions.rs`).
- `make check-app`: 3DS cross-compilation Clippy check (`cargo 3ds`).

The gate lints the console program but does not build it. What it leaves out:

- `make elf` builds the program and checks its stack depths and its binary; run it after a change to threads, recursion or large buffers.
- `make package` also builds the `.3dsx`, the `.cia` and the zip and checks them; CI runs it on every push.
- `make dist` is `make package` for a release. It refuses to start unless `HEAD` is the tag `v<version>`, no file differs from that tag or is untracked (`out/`, `target/`, `__pycache__/` and `.DS_Store` aside) and `RUSTFLAGS`, `CARGO_TARGET_DIR`, `CARGO_BUILD_TARGET_DIR`, `RUSTUP_TOOLCHAIN`, every `CARGO_PROFILE_RELEASE_*` and what names another `rustc` (`RUSTC`, `RUSTC_WRAPPER`) are unset. It does not run `make check`: run that on the same commit before tagging it.

The published files are the ones CI builds and signs from the pushed tag; `build-info.txt` in the zip names the tag, the commit, its tree and whether CI or a local build made it.

Run `make hooks` once to install git hooks that check commit subjects and run `make check` before pushing (set `TOOLCHAIN_ENV` if your shell does not load devkitARM automatically).

## Guidelines

- **Testable, clean code:** keep logic in `server`, `ui` or the `app` library with tests that fail without your change, reuse existing helpers (sizes, paths, dates, locks, JSON), and keep comments brief. CI enforces boundaries and hygiene in `server/tests/conventions.rs`.
- **Explicit errors and minimal `unsafe`:** return `io::Result` in platform code and `failure::Fault` in handlers, avoid `unwrap`/`expect` outside tests, use `server::lock`, and keep `unsafe` in `app/src/plat` and `server/src/host/ffi.rs` (one C call per block).
- **Respect 3DS limits and never block the UI thread:** the console has 64–124 MB RAM and an ARM11 CPU. Avoid unbounded buffers or per-frame allocations, justify new dependencies by size and GPL-3.0-compatible licence, and keep SD, NAND, title-manager, socket, Wi-Fi, camera and IPC work on `Lane`/`Worker` threads — read cached snapshots on the UI thread and never lock a mutex held across I/O (checked by `nonblocking.rs`).
- **Console UI:** prefer short labels over prose, keep every control usable by touch and hardware buttons (showing its key), and preview screens locally with `cargo run --release -p ui --example preview -- preview`.

<details>
<summary>Adding a keyboard layout</summary>

Each file in `lang/keyboards/` becomes a letters keyboard on the console, for the text editor and for names, searches and links:

1. Copy `lang/keyboards/en.tsv` to `lang/keyboards/<code>.tsv` using lowercase letters, digits and `_` (for example `uk.tsv` or `de_ch.tsv`).
2. Edit the tab-separated fields (`#` starts a comment line):
   - `name`: keyboard name in its own language, shown in Settings (must be unique).
   - `label`: 3 or 4 characters shown on the button that switches to this keyboard (`abc`, `абв`).
   - `shift`: `yes` if the alphabet has uppercase letters (row 3 starts with Shift), or `no` otherwise.
   - `row` (four lines): space-separated single-character keys from top to bottom (row 4 holds punctuation), at most 12 keys per row including Shift.
   - `upper`: optional `lower<TAB>UPPER` overrides where standard Shift would not produce the right capital (such as `i` to `İ`).
   - `held`: optional `key<TAB>variants` space-separated accented characters offered when holding a key (such as `e` to `é è ê ë`).
3. Add a preview sample `editor-keys-<code>`, render with `cargo run --release -p ui --example preview -- preview`, inspect `preview/editor-keys-<code>-bottom.png`, and run `make check` (`ui/tests/keyboards.rs` checks font coverage, tap targets and label fit across all themes).

</details>

## Pull requests and commits

- Use Conventional Commits with a short, clear subject (for example `fix(dav): keep locks on rename`).
- Keep pull requests focused on one change and leave version bumps in `Cargo.toml` and release tags out of feature/fix PRs.

## AI-assisted contributions

- A change written with an AI tool follows every rule of this document, as any other change does.
- The contributor reviews and understands every line submitted and answers the review.
- The person who submits a contribution is its sole author and answers for it, whatever tools they used.
