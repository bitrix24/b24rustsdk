"""Synthetic Cargo archive tests. No registry or filesystem extraction."""
from pathlib import Path
import tarfile
import tempfile
import unittest

from verify_package import package_sources, verify_inventory


class InventoryTests(unittest.TestCase):
    def check_paths(self, paths):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "demo.crate"
            with tarfile.open(archive, "w:gz") as tar:
                for path in paths:
                    tar.addfile(tarfile.TarInfo(path))
            verify_inventory(archive, "demo", {"Cargo.toml", "src/lib.rs"})

    def test_exclude_only_generated_benchmark_results(self):
        required = {"src/lib.rs", "benches/perf.rs", "benches/results_extra/file", "src/benches/results/a"}
        excluded = {"benches/results/base.jsonl", "benches/results/sub/report.md", ".github/ci.yml"}
        self.assertEqual(package_sources(required | excluded), required)

    def test_exclude_only_the_nested_example_package(self):
        required = {"examples/live.rs", "examples/acceptance/main.rs", "examples/lead-address-search.rs",
                    "examples/lead-address-search-2/Cargo.toml", "docs/examples/lead-address-search/a"}
        excluded = {"examples/lead-address-search/" + path for path in ("Cargo.toml", "Cargo.lock", "src/main.rs")}
        self.assertEqual(package_sources(required | excluded), required)

    def test_exact_set(self):
        self.check_paths(["demo/src/lib.rs", "demo/Cargo.toml"])

    def test_rejects_extra_missing_duplicate_and_wrong_root(self):
        files = ["demo/Cargo.toml", "demo/src/lib.rs"]
        for invalid in (files + ["demo/extra"], files[:1], files + files, ["other/Cargo.toml", files[1]]):
            with self.subTest(invalid=invalid), self.assertRaises(SystemExit):
                self.check_paths(invalid)


if __name__ == "__main__":
    unittest.main()
