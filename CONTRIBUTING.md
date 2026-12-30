# Contributing

Keep changes focused and add a local regression test. For typed methods, include the REST version, request and response shape, treatment of missing fields, retry behavior and a [catalog entry](docs/typed-0.1.md). Use synthetic examples. Keep private portal data out of commits and CI.

Run these checks from the repository root. The DOCX round trip requires Python 3 and PHP CLI on the local machine.

```sh
cargo fmt --check
cargo test --locked
cargo test --locked --all-features
cargo test --locked --all-features --example live --example acceptance
cargo test --locked --features app,typed --example app_acceptance
cargo test --locked --example batch_v3_probe
python3 examples/acceptance/fixture.py
python3 -B examples/acceptance/test_docx.py
cargo test --locked --features multipart --test template_upload -- --ignored
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo clippy --locked --all-targets --no-default-features -- -D warnings
RUSTDOCFLAGS="-D warnings -D missing-docs" cargo doc --locked --all-features --no-deps
cargo check --manifest-path .github/consumer/Cargo.toml
cargo test --manifest-path .github/consumer/Cargo.toml
```

The [workflow](.github/workflows/ci.yml) also builds every combination of typed, auth and upload features, plus test-support alone and all features, without dev dependencies on Rust 1.88 and stable. The consumer resolves dependencies separately. Only the owner-approved release may be published to crates.io. The test workflow never uploads the package.

### Public API

CI compares the public API with the last release tag and fails on a change that needs a new major version. Before 1.0, that is a new 0.x version. A patch version also rejects changes that need a minor one, such as a new `#[deprecated]`. Two tools run because each misses part of the changes: cargo-semver-checks does not compare types, and the list from cargo-public-api only shows removed and changed items, not a new variant in a closed enum.

To run the check locally, use Python 3.12 or later and the versions from the [workflow](.github/workflows/ci.yml):

```sh
export RUSTUP_TOOLCHAIN=1.100.1
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal
cargo install --locked cargo-semver-checks@0.52.0 cargo-public-api@0.53.0
git fetch --tags
python3 -B .github/check_public_api.py
```

If the script lists a changed line but existing code still compiles, for example a parameter accepts more types, add the old line to `ACCEPTED` in the script and explain why in the pull request. For a false positive in cargo-semver-checks, set the level of that lint in `Cargo.toml`. Add new variants at the end of an enum: inserting one changes the numeric values of the variants after it.

### Publishing updates to bitrix24

The crate uses Trusted Publishing for `bitrix24/b24rustsdk`, workflow
`publish.yml`, environment `release`. Keep the action pinned by full commit
in the workflow and the repository allowlist. No registry secret is needed.

1. Merge the version change through review. Check CI on the accepted SDK
   commit, build the locked archive with the workflow toolchain, and record
   its SHA-256. After approval, create an annotated `v<version>` tag on
   that commit and wait for tag CI. Never move an existing release tag.
2. In a separate release controls PR, pin the accepted commit in the SDK
   checkout in `.github/workflows/publish.yml` and set `SHA`, `VERSION`
   and `DIGEST` in `.github/release.py`. Run
   `python3 -B .github/test_release.py` with Python 3.11 or later. Check
   that only administrators can create release tags and nobody can bypass
   the update and deletion rules. Merge after review and successful CI.
3. Dispatch **Release bitrix24** from protected main in **verify** mode.
   Check the revision, successful tag CI, archive checksum and downstream
   tests. This mode can also verify the currently published version.
4. With explicit release approval, dispatch **publish** on the same main
   commit. Type `publish bitrix24 <version>` with the exact version and
   no v prefix. An independent reviewer must check the run, SHA and
   digest before approving the main-only release environment. Keep
   administrator bypass and self-approval disabled.

Only the publish job can request an OIDC token. It repacks without running
dependency builds, checks the digest and release controls again, then
uses the temporary crates.io token only for the upload. The authentication
action revokes it in its post step. Inspect the registry before any retry.
Already registered versions cannot be published again. The workflow does
not create tags, GitHub Releases or owners.

For a release candidate, run `python3 -B .github/verify_package.py` from a
clean checkout with Python 3, PHP CLI and the Rust toolchain on PATH. This checks
the package inventory and Git revision, runs the tests from the unpacked crate
and resolves a new consumer against that copy. The Linux job on main and release branches runs
the same check. It never creates a tag or uploads a package.
