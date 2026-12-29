"""Tests that the workflows run only pinned code and release only from main.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import glob
import os
import re
import shutil
import subprocess
import textwrap
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WORKFLOWS = os.path.join(HERE, "..", ".github", "workflows")
SCRATCH = os.path.join(HERE, "..", "target", "workflows-tool-unit")
LOCAL = "./"
ACTION = re.compile(r"[\w.-]+(/[\w.-]+)+@[0-9a-f]{40}")
IMAGE = re.compile(r"[\w./:-]+@sha256:[0-9a-f]{64}")
NOT_FOR_TAGS = "if: github.ref_type != 'tag'"
SKIPS_TAGS = re.compile(rf"^\s*{re.escape(NOT_FOR_TAGS)}$", re.MULTILINE)
VERSION_STEP = "Read and validate the version"


def values(text, key):
    """What `key:` holds, wherever it stands; comments and quotes dropped."""
    found = re.findall(rf"^\s*(?:-\s+)?{key}:[ \t]*(.*)$", text, re.MULTILINE)
    bare = (re.sub(r"(^|\s)#.*", "", value).strip().strip("'\"") for value in found)
    return [value for value in bare if value]


def steps(text):
    """Each list entry of a workflow, up to the next."""
    return re.split(r"^(?=\s*-\s)", text, flags=re.MULTILINE)


def run_blocks(text):
    """Every `run:` script in a workflow, single-line or multi-line."""
    lines = text.splitlines()
    blocks = []
    i = 0
    while i < len(lines):
        match = re.match(r"^(\s*(?:-\s+)?)run:[ \t]*(.*)$", lines[i])
        if not match:
            i += 1
            continue
        col = len(match.group(1))
        body = [match.group(2)]
        i += 1
        while i < len(lines):
            line = lines[i]
            if line.strip() and len(line) - len(line.lstrip(" ")) <= col:
                break
            body.append(line)
            i += 1
        blocks.append("\n".join(body))
    return blocks


def faults(text):
    """What a workflow runs that somebody else can change."""
    loose = [use for use in values(text, "uses") if not use.startswith(LOCAL) and not ACTION.fullmatch(use)]
    images = values(text, "container") + values(text, "image")
    loose += [image for image in images if not IMAGE.fullmatch(image)]
    for step in steps(text):
        is_cache = any("cache" in use.lower() for use in values(step, "uses"))
        is_cache |= any(value != "false" for value in values(step, "cache"))
        if is_cache and not SKIPS_TAGS.search(step):
            loose.append("cache for a tag: " + step.strip().splitlines()[0])
    return loose


def script(name, step):
    """The shell lines of the step called `step`."""
    with open(os.path.join(WORKFLOWS, name), encoding="utf-8") as file:
        found = [text for text in steps(file.read()) if f"name: {step}\n" in text]
    assert len(found) == 1, f"{name} has {len(found)} steps called {step}"
    return textwrap.dedent(found[0].split("run: |\n", 1)[1])


class Pins(unittest.TestCase):
    def test_the_workflows_run_only_pinned_code(self):
        names = glob.glob(os.path.join(WORKFLOWS, "*.y*ml"))
        self.assertTrue(names)
        for name in names:
            with open(name, encoding="utf-8") as file:
                self.assertEqual(faults(file.read()), [], os.path.basename(name))

    def test_each_loose_name_is_found(self):
        commit, digest = "a1" * 20, "b2" * 32
        kept = [
            f"      - uses: a/b@{commit} # v1.2.3\n",
            f"      - uses: a/b/c@{commit}\n",
            "    uses: ./.github/workflows/ci.yml\n",
            f"    container: a/b@sha256:{digest} # 2026\n",
            f"    container:\n      image: a/b:2026@sha256:{digest}\n",
            f"      - uses: a/rust-cache@{commit}\n        {NOT_FOR_TAGS}\n        with:\n          key: x\n",
            f"      - uses: a/setup@{commit}\n        with:\n          cache: false\n",
        ]
        self.assertEqual(faults("".join(kept)), [])
        loose = [
            "      - uses: a/b@v4\n",
            "      - name: x\n        uses: 'a/b@main'\n",
            f"      - uses: a/b@{commit[:-1]} # v1\n",
            "      - uses: docker://a/b:latest\n",
            "    container: a/b:2026\n",
            "    container:\n      image: a/b\n",
            f"      - uses: a/rust-cache@{commit}\n      - uses: a/b@{commit}\n        {NOT_FOR_TAGS}\n",
            f"      - uses: a/rust-cache@{commit}\n        {NOT_FOR_TAGS} || true\n",
            f"      - uses: a/setup@{commit}\n        with:\n          cache: npm\n",
        ]
        for text in loose:
            self.assertEqual(len(faults(text)), 1, text)

    def test_no_workflow_run_block_interpolates_expressions(self):
        names = glob.glob(os.path.join(WORKFLOWS, "*.y*ml"))
        self.assertTrue(names)
        total_runs = 0
        for name in names:
            with open(name, encoding="utf-8") as file:
                blocks = run_blocks(file.read())
            total_runs += len(blocks)
            for block in blocks:
                self.assertNotIn("${{", block, os.path.basename(name))
        self.assertGreater(total_runs, 0)

        safe = textwrap.dedent("""\
            - name: Safe step
              env:
                RELEASE_REPO: ${{ github.repository }}
              run: |
                make package
            - uses: a/b@1111111111111111111111111111111111111111
              with:
                name: pkg-${{ steps.v.outputs.v }}
        """)
        self.assertTrue(all("${{" not in block for block in run_blocks(safe)))

        unsafe_samples = [
            '      - name: Inline\n        run: make package REPO="${{ github.repository }}"\n',
            '      - name: Multiline\n        run: |\n          echo "${{ github.ref }}"\n        env:\n          X: 1\n',
            '      - run: echo "${{ github.actor }}"\n',
        ]
        for sample in unsafe_samples:
            self.assertTrue(any("${{" in block for block in run_blocks(sample)), sample)


class TaggedCommit(unittest.TestCase):
    """The version step as the console job runs it, over a scratch clone."""

    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        self.origin, self.clone = os.path.join(SCRATCH, "origin"), os.path.join(SCRATCH, "clone")
        os.makedirs(self.origin)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        self.git(self.origin, "init", "-q")
        self.git(self.origin, "checkout", "-q", "-b", "main")
        with open(os.path.join(self.origin, "Makefile"), "w", encoding="utf-8") as file:
            file.write("version:\n\t@echo 1.2.3\n")
        self.git(self.origin, "add", ".")
        self.commit()

    def env(self, **extra):
        kept = {name: value for name, value in os.environ.items() if not name.startswith(("GIT_", "MAKE", "MFLAGS"))}
        return {**kept, "HOME": SCRATCH, "GIT_CONFIG_GLOBAL": os.path.join(SCRATCH, "gitconfig"), **extra}

    def git(self, repo, *args):
        identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        subprocess.run(["git", "-C", repo, *identity, *args], env=self.env(), capture_output=True, check=True)

    def commit(self):
        self.git(self.origin, "commit", "-q", "--allow-empty", "-m", "test: a commit")

    def validate(self, ref, is_tag="true"):
        subprocess.run(["git", "clone", "-q", self.origin, self.clone], env=self.env(), check=True)
        self.git(self.clone, "checkout", "-q", ref)
        output = os.path.join(SCRATCH, "output")
        env = self.env(IS_TAG=is_tag, REF_NAME=ref, GITHUB_WORKSPACE=self.clone, GITHUB_OUTPUT=output)
        command = ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script("ci.yml", VERSION_STEP)]
        return subprocess.run(command, cwd=self.clone, env=env, capture_output=True, text=True, check=False)

    def test_a_tag_on_main_is_released(self):
        self.git(self.origin, "tag", "v1.2.3")
        self.commit()
        found = self.validate("v1.2.3")
        self.assertEqual(found.returncode, 0, found.stderr)
        with open(os.path.join(SCRATCH, "output"), encoding="utf-8") as file:
            self.assertEqual(file.read(), "version=1.2.3\n")

    def test_a_tag_beside_main_stops_the_release(self):
        self.git(self.origin, "checkout", "-q", "-b", "side")
        self.commit()
        self.git(self.origin, "tag", "v1.2.3")
        self.git(self.origin, "checkout", "-q", "main")
        found = self.validate("v1.2.3")
        self.assertNotEqual(found.returncode, 0)
        self.assertIn("not on main", found.stderr)

    def test_a_branch_beside_main_is_checked_as_before(self):
        self.git(self.origin, "checkout", "-q", "-b", "side")
        self.commit()
        found = self.validate("side", is_tag="false")
        self.assertEqual(found.returncode, 0, found.stderr)


class ReleaseQrWorkflows(unittest.TestCase):
    """Checks QR asset uploads and release note embedding in CI and Release workflows."""

    def setUp(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH)
        self.addCleanup(shutil.rmtree, SCRATCH, True)

    def read_workflow(self, name):
        with open(os.path.join(WORKFLOWS, name), encoding="utf-8") as file:
            return file.read()

    def test_ci_passes_release_repo_and_uploads_qr_pngs(self):
        ci = self.read_workflow("ci.yml")
        package_steps = [step for step in steps(ci) if "name: Package and verify without a signature\n" in step]
        self.assertEqual(len(package_steps), 1)
        self.assertIn("RELEASE_REPO: ${{ github.repository }}", package_steps[0])
        self.assertEqual(run_blocks(package_steps[0]), ["make package"])

        upload_steps = [step for step in steps(ci) if "actions/upload-artifact@" in step]
        self.assertEqual(len(upload_steps), 1)
        for asset in (
            "out/kgb.3dsx",
            "out/kgb.cia",
            "out/kgb-${{ steps.version.outputs.version }}.zip",
            "out/version.txt",
            "out/kgb-cia-qr.png",
            "out/kgb-3dsx-qr.png",
        ):
            self.assertIn(asset, upload_steps[0])

    def test_release_publish_uploads_both_qr_pngs(self):
        publish = script("release.yml", "Publish the release")
        for asset in (
            "out/kgb.3dsx",
            "out/kgb.cia",
            '"out/kgb-$VERSION.zip"',
            "out/version.txt",
            "out/version.txt.sig",
            "out/kgb-cia-qr.png",
            "out/kgb-3dsx-qr.png",
        ):
            self.assertIn(asset, publish)

    def test_release_notes_appends_qr_table_and_requires_changelog_entry(self):
        changes = "## 1.2.3\n\n- Added a thing\n\n## 1.2.2\n\n- Older change\n"
        with open(os.path.join(SCRATCH, "CHANGES.md"), "w", encoding="utf-8") as file:
            file.write(changes)

        cut = script("release.yml", "Cut the release notes")
        base_env = {
            name: value for name, value in os.environ.items() if not name.startswith(("GIT_", "MAKE", "MFLAGS"))
        }
        env = {**base_env, "VERSION": "1.2.3", "TAG": "v1.2.3", "GITHUB_REPOSITORY": "sample/kgb-3ds"}
        command = ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", cut]
        ok = subprocess.run(command, cwd=SCRATCH, env=env, capture_output=True, text=True, check=False)
        self.assertEqual(ok.returncode, 0, ok.stderr)

        with open(os.path.join(SCRATCH, "notes.md"), encoding="utf-8") as file:
            notes = file.read()
        self.assertIn("- Added a thing", notes)
        self.assertNotIn("- Older change", notes)
        self.assertIn("| CIA (HOME Menu) | 3DSX (Homebrew Launcher) |", notes)
        self.assertIn("| :---: | :---: |", notes)
        self.assertIn("FBI", notes)
        self.assertIn("KGB Remote Install", notes)
        self.assertIn(
            '<img src="https://github.com/sample/kgb-3ds/releases/download/v1.2.3/kgb-cia-qr.png" '
            'alt="QR code for kgb.cia" width="220">',
            notes,
        )
        self.assertIn(
            '<img src="https://github.com/sample/kgb-3ds/releases/download/v1.2.3/kgb-3dsx-qr.png" '
            'alt="QR code for kgb.3dsx" width="220">',
            notes,
        )

        missing_env = {**env, "VERSION": "9.9.9", "TAG": "v9.9.9"}
        missing = subprocess.run(command, cwd=SCRATCH, env=missing_env, capture_output=True, text=True, check=False)
        self.assertNotEqual(missing.returncode, 0)

    def test_release_notes_handles_changelog_without_trailing_newline(self):
        changes = "## 1.2.3\n\n- Added a thing"
        with open(os.path.join(SCRATCH, "CHANGES.md"), "w", encoding="utf-8") as file:
            file.write(changes)

        cut = script("release.yml", "Cut the release notes")
        base_env = {
            name: value for name, value in os.environ.items() if not name.startswith(("GIT_", "MAKE", "MFLAGS"))
        }
        env = {**base_env, "VERSION": "1.2.3", "TAG": "v1.2.3", "GITHUB_REPOSITORY": "sample/kgb-3ds"}
        command = ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", cut]
        ok = subprocess.run(command, cwd=SCRATCH, env=env, capture_output=True, text=True, check=False)
        self.assertEqual(ok.returncode, 0, ok.stderr)

        with open(os.path.join(SCRATCH, "notes.md"), encoding="utf-8") as file:
            notes = file.read()
        self.assertIn("- Added a thing\n\n### Install via QR Code\n", notes)
        self.assertIn("https://github.com/sample/kgb-3ds/releases/download/v1.2.3/kgb-cia-qr.png", notes)
        self.assertIn("https://github.com/sample/kgb-3ds/releases/download/v1.2.3/kgb-3dsx-qr.png", notes)
