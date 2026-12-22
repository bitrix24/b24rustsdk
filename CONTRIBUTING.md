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

### First release of bitrix24 0.1.0

Run `python3 -B .github/test_release.py` with Python 3.11+ to test the
release controls offline. Once merged, dispatch **Release bitrix24 0.1.0**
on main in the official repository. Leave the default **verify** mode and
confirmation blank for all rehearsals. No registry credentials are needed.
The controls come from main, but the SDK is always built from the accepted
f3d55a8 revision. Do not move the tag to the workflow commit.

Publication requires explicit owner approval, a public repository, protected
main and release tags, successful push CI on the annotated v0.1.0 tag, and
a release environment restricted to main with independent required reviewers.
Disable administrator bypass. Check the tag rulesets before approval.
Only repository administrators may create v* tags and nobody may bypass
the update and deletion rules. Both modes check the active rules and scope.
GitHub does not expose bypass actors in public responses, so confirm those
in the repository settings. Protect workflow and release script changes
through review. Only after approval, configure CRATES_IO_PUBLISH_NEW as a
short-lived environment secret scoped to publishing the new bitrix24 crate.
Never use an organization or repository secret for this token. The publish
mode requires the exact confirmation shown in the dispatch form. Review
the dispatch SHA, tag CI and checksum before approving the environment.

Revoke the token and remove the secret after the attempt. If an upload or
checksum check fails, inspect the registry before taking further action.
Never retry blindly. This workflow does not create tags, GitHub Releases
or owners. Use Trusted Publishing for subsequent versions.

For a release candidate, run `python3 -B .github/verify_package.py` from a
clean checkout with Python 3, PHP CLI and the Rust toolchain on PATH. This checks
the package inventory and Git revision, runs the tests from the unpacked crate
and resolves a new consumer against that copy. The Linux job on main and release branches runs
the same check. It never creates a tag or uploads a package.
