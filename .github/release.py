"""Read-only release checks for the reviewed bitrix24 release."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import tomllib
from urllib.error import HTTPError
from urllib.request import Request, urlopen

REPO = "bitrix24/b24rustsdk"
SHA = "0be3248d56c9a56d760764f9b46e2b5c656ce4b0"
DIGEST = "6553cbf07d762511b8ab0779bb6a818260a8d3fed0c69ca510caad0e22533d99"
VERSION = "0.2.0"
TAG = "v" + VERSION


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def api(path):
    return json.loads(subprocess.check_output(["gh", "api", f"repos/{REPO}{path}"]))


def registry(version=""):
    request = Request("https://crates.io/api/v1/crates/bitrix24" + version,
                      headers={"User-Agent": f"bitrix24-release (https://github.com/{REPO})"})
    try:
        with urlopen(request, timeout=20) as response:
            return json.load(response)
    except HTTPError as exc:
        if exc.code != 404:
            raise
        if not version:
            require(json.load(exc)["errors"][0]["detail"] == "crate `bitrix24` does not exist",
                    "Unexpected registry response")
        return None


def ci(run, branch):
    require(run["head_sha"] == SHA and run["head_branch"] == branch
            and run["event"] == "push" and run["conclusion"] == "success"
            and run["path"] == ".github/workflows/ci.yml", "Missing successful push CI")


def check_release():
    require(api("")["visibility"] == "public", "Repository is not public")
    require(api("/commits/main")["sha"] == os.environ["GITHUB_SHA"], "Dispatch is stale")
    require(api("/branches/main")["protected"], "Unprotected main")
    env = api("/environments/release")
    require(env["can_admins_bypass"] is False, "Admin bypass enabled")
    require(any(rule["type"] == "required_reviewers" and rule.get("prevent_self_review")
                and rule.get("reviewers") for rule in env["protection_rules"]),
            "Independent review required")
    policies = api("/environments/release/deployment-branch-policies")
    require(env["deployment_branch_policy"]["custom_branch_policies"]
            and policies["total_count"] == 1
            and [(p["type"], p["name"]) for p in policies["branch_policies"]] == [("branch", "main")],
            "Only main may deploy")
    # GitHub hides bypass actors from public API callers. Check them manually too.
    for rule_id, expected in ((30226692, {"update", "deletion"}), (30226697, {"creation"})):
        ruleset = api(f"/rulesets/{rule_id}")
        require(ruleset["target"] == "tag" and ruleset["enforcement"] == "active"
                and ruleset["conditions"]["ref_name"] == {"include": ["refs/tags/v*"], "exclude": []}
                and expected <= {rule["type"] for rule in ruleset["rules"]},
                "Release tag protection mismatch")


def gate(mode):
    require(mode in ("verify", "publish"), "Invalid mode")
    require(os.environ["GITHUB_REPOSITORY"] == REPO and
            os.environ["GITHUB_REF"] == "refs/heads/main", "Wrong repository or ref")
    require(subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() == SHA
            and not subprocess.check_output(["git", "status", "--porcelain"]), "Wrong checkout")
    package = tomllib.loads(Path("Cargo.toml").read_text())["package"]
    require((package["name"], package["version"], package["repository"], package["publish"])
            == ("bitrix24", VERSION, "https://github.com/" + REPO, ["crates-io"]), "Wrong package")
    check_release()
    ref = api("/git/ref/tags/" + TAG)["object"]
    require(ref["type"] == "tag", "Expected annotated release tag")
    tag = api("/git/tags/" + ref["sha"])
    require(tag["tag"] == TAG and tag["object"]["type"] == "commit"
            and tag["object"]["sha"] == SHA, "Tag does not point to the accepted commit")
    runs = api(f"/actions/workflows/ci.yml/runs?event=push&head_sha={SHA}")["workflow_runs"]
    latest = next((r for r in runs if r["head_branch"] == TAG), None)
    require(latest is not None, "No tag CI found")
    ci(latest, TAG)
    if mode == "publish":
        require(os.environ.get("CONFIRMATION") == f"publish bitrix24 {VERSION}",
                "Wrong publication confirmation")
    crate = registry()
    require(crate and crate["crate"]["repository"] == "https://github.com/" + REPO,
            "Expected existing bitrix24 crate")
    if mode == "publish":
        require(all(v["num"] != VERSION for v in crate["versions"]), "Version already registered")
    existing = registry("/" + VERSION)
    if existing is not None:
        require(mode == "verify", "Version already registered")
        require(existing["version"]["checksum"] == DIGEST, "Registry checksum mismatch")
    print("Release checks passed:", mode, SHA)


def main(mode):
    if mode == "checksum":
        # Cargo 1.100.1 stages publish --dry-run here. The parent may
        # contain an unrelated archive left by cargo package.
        archive = Path(f"target/package/tmp-crate/bitrix24-{VERSION}.crate")
        require(archive.is_file(), "Missing cargo publish --dry-run archive")
        require(hashlib.sha256(archive.read_bytes()).hexdigest() == DIGEST, "Archive mismatch")
        print(archive, DIGEST)
    elif mode == "published":
        for _ in range(12):
            data = registry("/" + VERSION)
            if data is not None:
                require(data["version"]["checksum"] == DIGEST, "Registry checksum mismatch")
                print("Registry checksum confirmed:", DIGEST)
                return
            time.sleep(5)
        sys.exit("Registry not updated. Check manually before any further action.")
    else:
        gate(mode)


if __name__ == "__main__":
    main(sys.argv[1])
