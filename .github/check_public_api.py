"""Compare the public API with the last release. Needs cargo-semver-checks and cargo-public-api."""
import io
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]

# Exact old lines of changes that keep existing code compiling, for example a
# parameter that accepts more types. Empty this after the next release.
ACCEPTED = ()


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def numbers(version):
    return tuple(int(part) for part in version.split("-")[0].split("."))


def tags(pattern, *options):
    return subprocess.check_output(["git", "tag", "--list", pattern, *options],
                                   cwd=ROOT, text=True).splitlines()


def baseline(names):
    releases = [tag for tag in names if re.fullmatch(r"v\d+\.\d+\.\d+", tag)]
    require(releases, "No release tag found. Fetch the full history and tags (fetch-depth: 0)")
    return max(releases, key=lambda tag: numbers(tag[1:]))


def current_version():
    return tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]


def breaking_allowed(old, new):
    old, new = numbers(old), numbers(new)
    # Cargo treats 0.x as the major version until 1.0.
    major = 2 if old[0] == new[0] == 0 else 1
    return new[:major] > old[:major]


def unpack(tag, directory):
    archive = subprocess.check_output(["git", "archive", "--format=tar", tag], cwd=ROOT)
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        tar.extractall(directory, filter="data")


def semver_checks(directory):
    return subprocess.run(["cargo", "semver-checks", "--color", "never", "--baseline-root", str(directory)],
                          cwd=ROOT).returncode


def listing(directory, *features):
    target = ROOT / "target" / "public-api"
    subprocess.run(["cargo", "rustdoc", "--locked", "--lib", *features, "--", "-Zunstable-options",
                    "--output-format", "json", "--cap-lints", "allow"], cwd=directory, check=True,
                   env=dict(os.environ, RUSTC_BOOTSTRAP="1", CARGO_TARGET_DIR=str(target)))
    text = subprocess.check_output(["cargo", "public-api", "-ss", "--color", "never", "--rustdoc-json",
                                    str(target / "doc" / "bitrix24.json")], cwd=ROOT, text=True)
    # Derive macros name their own parameters `__S` or `__D`. These names are not part of the API.
    lines = [line for line in text.splitlines()
             if line.strip() and "<__" not in line and "StructuralPartialEq" not in line]
    require(lines, "cargo-public-api returned an empty list")
    return lines


def removed(old, new, accepted):
    known = {*new, *accepted}
    return [line for line in old if line not in known]


def main():
    version = current_version()
    require(not tags("v" + version, "--no-merged", "HEAD"),
            f"v{version} is released but is not in this history. Merge or rebase onto the release")
    # On the release commit itself, compare with the release before it.
    tag = baseline(tags("v*", "--merged", "HEAD", "--no-contains", "HEAD"))
    print(f"Comparing {version} with {tag}", flush=True)
    lines = []
    with tempfile.TemporaryDirectory() as directory:
        unpack(tag, directory)
        semver = semver_checks(directory)
        # Most users build with default features. An item can disappear only there.
        for features in (), ("--all-features",):
            old, new = listing(directory, *features), listing(ROOT, *features)
            lines += [line for line in removed(old, new, ACCEPTED) if line not in lines]
    if lines:
        print(f"Removed or changed since {tag}:")
        for line in lines:
            print("- " + line)
    require(semver == 0, "cargo-semver-checks failed. See its report above")
    require(not lines or breaking_allowed(tag[1:], version),
            "This breaks code written for " + tag + ". Restore the old signatures or raise the major version. "
            "If existing code still compiles, add the old lines to ACCEPTED in .github/check_public_api.py")
    print("The public API is compatible with " + tag if not lines else "Allowed in a new major version")


if __name__ == "__main__":
    main()
