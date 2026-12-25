"""Check the release candidate built by Cargo. Never uploads the package."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def output(*command):
    return subprocess.check_output(command, cwd=ROOT, text=True).strip()


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def cargo(directory, *args):
    subprocess.run(["cargo", *args], cwd=directory, check=True)


def verify_inventory(archive, name, expected):
    remaining = {f"{name}/{path}" for path in expected}
    with tarfile.open(archive, mode="r:gz") as tar:
        for entry in tar:
            require(entry.isfile() and entry.name in remaining,
                    "Unexpected or repeated archive entry: " + entry.name)
            remaining.remove(entry.name)
    require(not remaining, "Missing archive entries: " + str(sorted(remaining)))


def package_sources(tracked):
    # Keep this allowlist of exclusions independent of Cargo's actual inventory.
    # Cargo leaves out nested packages such as examples/lead-address-search.
    return {
        path for path in tracked
        if not path.startswith((".github/", "benches/results/", "examples/lead-address-search/"))
        and path not in {".gitignore", ".gitattributes"}
    }


def main():
    require(not output("git", "status", "--porcelain"), "Use a clean checkout")
    sha = output("git", "rev-parse", "HEAD")
    metadata = json.loads(output("cargo", "metadata", "--no-deps", "--locked", "--format-version=1"))
    package, = metadata["packages"]
    require(package["publish"] == ["crates-io"], "Only the crates.io registry is allowed")
    name = package["name"] + "-" + package["version"]
    target = Path(metadata["target_directory"])
    os.environ["CARGO_TARGET_DIR"] = str(target)
    expected = set(output("cargo", "package", "--locked", "--list").splitlines())
    tracked = set(output("git", "ls-files").splitlines())
    sources = package_sources(tracked)
    require(expected == sources | {".cargo_vcs_info.json", "Cargo.toml.orig"},
            "Unexpected archive inventory. Check git ls-files and cargo package --list")
    cargo(ROOT, "package", "--locked")
    unpacked = target / "package" / name
    archive = unpacked.parent / (name + ".crate")
    verify_inventory(archive, name, expected)
    vcs = json.loads((unpacked / ".cargo_vcs_info.json").read_text())["git"]
    require(vcs.get("sha1") == sha and not vcs.get("dirty"), "Wrong package revision")
    for path in sorted(sources):
        item = "Cargo.toml.orig" if path == "Cargo.toml" else path
        require((unpacked / item).read_bytes() == (ROOT / path).read_bytes(),
                "Package differs from source at " + path)
    print(name, sha, "files", len(expected), "sha256", hashlib.sha256(archive.read_bytes()).hexdigest(),
          flush=True)
    for script in ["fixture.py", "test_docx.py"]:
        subprocess.run([sys.executable, "-B", "examples/acceptance/" + script], cwd=unpacked, check=True)
    cargo(unpacked, "test", "--locked", "--all-features")
    cargo(unpacked, "test", "--locked", "--all-features", "--examples")
    cargo(unpacked, "test", "--locked", "--features", "multipart", "--test", "template_upload",
          "--", "--ignored")
    with tempfile.TemporaryDirectory(dir=unpacked.parent) as tmp:
        consumer = Path(tmp)
        sample = ROOT / ".github" / "consumer"
        shutil.copytree(sample / "src", consumer / "src")
        manifest = (sample / "Cargo.toml").read_text()
        require(manifest.count('path = "../.."') == 2, "Check the consumer dependency paths")
        (consumer / "Cargo.toml").write_text(manifest.replace('path = "../.."', f'path = "../{name}"'))
        cargo(consumer, "check")
        cargo(consumer, "test", "--locked")
    require(sha == output("git", "rev-parse", "HEAD") and not output("git", "status", "--porcelain"),
            "Source changed during verification")


if __name__ == "__main__":
    main()
