"""Compare typed method literals and record keys in two local Git snapshots."""
import argparse
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# The wire version depends on the client service, not on the REST method name.
OWNER_ADDRESSES = "crm/owner_addresses.rs"
RUST_V3 = {OWNER_ADDRESSES, "crm/lead_addresses.rs", "crm.rs", "crm/leads.rs", "crm/registration.rs", "crm/requisite_directory.rs",
           "crm/selection.rs", "tasks.rs"}
OWNER_TYPES = ("company", "contact")
REQUISITES = "crm/requisites/"
GO_GROUPS = {"user": 1, "crm": 3, "tasks": 3}
METHOD = re.compile(r'"(profile|events|(?:crm|tasks|user|event|department|app|placement|method|feature)'
                    r'(?:\.[a-zA-Z0-9_]+)+)"')
# `scope` is a bare REST name and a common word, so it counts only where the
# application service calls it.
BARE = {"application.rs": re.compile(r'"(scope)"')}
# Files whose services exist only with the `oauth` feature and an OAuth session.
OAUTH_ONLY = ("events.rs", "options.rs", "placements.rs")
PROJECTIONS = {"BasicProfile": "profile", "User": "user.get", "Deal": "crm.deal.get",
               "Contact": "crm.contact.get", "Company": "crm.company.get", "Task": "tasks.task.get"}
# Pinned reference snapshots, independently counted from the exported Go methods.
GO_COUNTS = {"f068918d6ec85339260ee834e06ad6554e223bfb": 0,
             "cc2c420407d04f74fe52b681c6d5db9346d3dd32": 8,
             "235c4a7eee983b3f07813e97262612475a997839": 18}


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True)


def sources(root, ref, rust):
    sha = git(root, "rev-parse", "--verify", "--end-of-options", ref + "^{commit}").strip()
    prefix = "src/typed/" if rust else ""
    files = git(root, "ls-tree", "-r", "--name-only", sha, "--", prefix or ".")
    groups = {}
    for path in files.splitlines():
        name = path[len(prefix):]
        group = name.split("/")[0]
        if rust:
            if not name.endswith(".rs"):
                continue
            version = 3 if name in RUST_V3 or name.startswith(REQUISITES) else 1
        else:
            if group not in GO_GROUPS or not name.endswith(".go") or name.endswith("_test.go"):
                continue
            version = GO_GROUPS[group]
        code = git(root, "show", f"{sha}:{path}")
        if rust:
            code = code.split("#[cfg(test)]", 1)[0]
        groups[name] = (version, re.sub(r"(?m)^\s*//.*$", "", code))
    return sha, groups


def inventory(groups):
    operations = set()
    for name, (version, code) in groups.items():
        literals = set(METHOD.findall(code))
        if name in BARE:
            literals.update(BARE[name].findall(code))
        # A new naming scheme should require review instead of silently matching zero.
        if name.endswith(".rs"):
            calls = re.findall(r"(?m)^\s*pub async fn (\w+)", code)
            count = len([call for call in calls if not call.endswith("_multipart")])
        else:
            count = len(re.findall(r"(?m)^func \(\w+ \*Client\) [A-Z]", code))
        if name == OWNER_ADDRESSES or (name.startswith(REQUISITES) and name.endswith(".rs")):
            # One exported method selects one of two distinct routes by owner.
            resource = "address" if name == OWNER_ADDRESSES else "requisite"
            pairs = re.findall(
                rf'self\.method\(\s*"crm\.company\.{resource}\.([a-z.]+)",'
                rf'\s*"crm\.contact\.{resource}\.([a-z.]+)",?\s*\)', code)
            if version != 3 or len(pairs) != count or any(a != b for a, b in pairs):
                raise ValueError(f"{name}: expected matching company/contact REST v3 names")
            count *= len(OWNER_TYPES)
        if count != len(literals):
            raise ValueError(f"{name}: {count} methods but {len(literals)} REST names")
        operations.update((version, method) for method in literals)
    return operations


def fields(groups, rust):
    """Only top-level response JSON keys in the six common projections."""
    code = "\n".join(source for _, source in groups.values())
    names = set(METHOD.findall(code))
    for name, operation in PROJECTIONS.items():
        pattern = (rf"\b{name},\s*(?:true|false),\s*{{(.*?)}}" if rust
                   else rf"\btype {name} struct\s*{{(.*?)\n}}")
        match = re.search(pattern, code, re.S)
        if not match and operation in names:
            raise ValueError(f"Missing projection: {name}")
        if match:
            key = r'=>\s*"(\w+)"' if rust else r'json:"(\w+)'
            keys = set(re.findall(key, match[1]))
            if not keys:
                raise ValueError(f"Unrecognized projection: {name}")
            yield name, keys


def report(label, sha, methods):
    v1 = sum(version == 1 for version, _ in methods)
    print(f"{label} {sha}  total={len(methods)} v1={v1} v3={len(methods)-v1}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rust-ref", default="HEAD")
    parser.add_argument("--typed-only", action="store_true", help="omit OAuth-only services")
    parser.add_argument("--go", type=Path, help="local checkout of bitrix24/b24gosdk")
    parser.add_argument("--go-ref", default="origin/main")
    parser.add_argument("--list", action="store_true", help="print the versioned union")
    args = parser.parse_args()
    rust_sha, rust_code = sources(ROOT, args.rust_ref, True)
    if args.typed_only:
        for name in OAUTH_ONLY:
            rust_code.pop(name, None)
    rust = inventory(rust_code)
    report("Rust", rust_sha, rust)
    if not rust:
        parser.error("No Rust typed methods found")
    go = set()
    missing = False
    if args.go:
        go_sha, go_code = sources(args.go, args.go_ref, False)
        go = inventory(go_code)
        if len(go) != GO_COUNTS.get(go_sha, len(go)) or (not go and go_sha not in GO_COUNTS):
            parser.error("Go method count is unexpected. Check the SDK layout and reference.")
        report("Go", go_sha, go)
        print(f"common={len(go & rust)} rust_only={len(rust-go)} go_only={len(go-rust)}")
        rust_fields = dict(fields(rust_code, True))
        for name, keys in fields(go_code, False):
            gap = keys - rust_fields.get(name, set())
            missing |= bool(gap)
            print(f"{name}: {len(keys-gap)}/{len(keys)}", *sorted(gap))
    for version, method in sorted(go | rust):
        key = (version, method)
        if args.list or key not in rust:
            owners = [label for label, data in (("Rust", rust), ("Go", go)) if key in data]
            print(f"v{version} {method} {'+'.join(owners)}")
    return int(bool(go-rust) or missing)


if __name__ == "__main__":
    raise SystemExit(main())
