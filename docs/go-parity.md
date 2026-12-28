# Comparison with the Go SDK

The [Rust catalog](typed-0.1.md) counts pairs of a REST version and a method name. For the fixed [Go snapshot](https://github.com/bitrix24/b24gosdk/tree/235c4a7eee983b3f07813e97262612475a997839), 18 methods match. Behavior is checked on [shared local responses](../tools/parity/contracts.json). New Go SDK versions require a separate comparison.

Run the commands from the root of the Rust SDK Git repository. The path must point to a local copy of the Go SDK with the specified commit.

```sh
python3 -B tools/test_typed_coverage.py
python3 -B tools/typed_coverage.py --go ../b24-gosdk --go-ref 235c4a7
```
