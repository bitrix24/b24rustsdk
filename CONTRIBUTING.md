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

The [workflow](.github/workflows/ci.yml) also builds every combination of typed, auth and upload features, plus test-support alone and all features, without dev dependencies on Rust 1.88 and stable. The consumer resolves dependencies separately. Only the owner-approved release may be published to crates.io. CI never uploads the package.

For a release candidate, run `python3 -B .github/verify_package.py` from a
clean checkout with Python 3, PHP CLI and the Rust toolchain on PATH. This checks
the package inventory and Git revision, runs the tests from the unpacked crate
and resolves a new consumer against that copy. The Linux release-branch job runs
the same check. It never creates a tag or uploads a package.
