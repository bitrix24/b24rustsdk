"""Offline tests. No Git, Cargo or network."""
import subprocess
import unittest
from unittest.mock import patch

import check_public_api as c

TIMEOUT_U64 = "pub fn bitrix24::Client::with_call_timeout(&self, u64) -> Self"
TIMEOUT = "pub fn bitrix24::Client::with_call_timeout(&self, core::time::Duration) -> Self"
LEN = "pub fn bitrix24::Batch::len(&self) -> usize"


class BaselineTests(unittest.TestCase):
    def test_takes_the_highest_release_not_the_last_string(self):
        self.assertEqual(c.baseline(["v0.9.0", "v0.10.0", "v0.2.0"]), "v0.10.0")

    def test_ignores_prereleases_and_other_tags(self):
        tags = ["v1.0.0", "v1.1.0-rc.1", "v2", "vnext", "docs-v9.0.0", "v1.0.0+build", ""]
        self.assertEqual(c.baseline(tags), "v1.0.0")

    def test_fails_without_a_release(self):
        # A shallow checkout has no tags. The check must not pass in silence.
        for tags in ([], ["v1.0.0-rc.1"]):
            with self.subTest(tags=tags), self.assertRaises(SystemExit):
                c.baseline(tags)


class VersionTests(unittest.TestCase):
    def test_breaking_changes_need_a_new_major_version(self):
        for old, new, allowed in (
            ("1.0.0", "1.0.0", False),
            ("1.0.0", "1.0.1", False),
            ("1.0.0", "1.1.0", False),
            ("1.9.0", "1.10.0", False),
            ("1.9.0", "2.0.0", True),
            ("1.9.0", "2.0.0-rc.1", True),
            ("9.0.0", "10.0.0", True),
            # Before 1.0 the minor number plays the role of the major one.
            ("0.2.0", "0.2.1", False),
            ("0.2.0", "0.3.0", True),
            ("0.2.0", "1.0.0", True),
            # An older version is a mistake, not a permission.
            ("2.0.0", "1.9.0", False),
            ("0.3.0", "0.2.0", False),
        ):
            with self.subTest(old=old, new=new):
                self.assertIs(c.breaking_allowed(old, new), allowed)


class RemovedTests(unittest.TestCase):
    def test_reports_removed_and_changed_items_only(self):
        self.assertEqual(c.removed([LEN, TIMEOUT], [TIMEOUT_U64, "pub fn bitrix24::new()"], ()),
                         [LEN, TIMEOUT])
        self.assertEqual(c.removed([LEN], [LEN, TIMEOUT], ()), [])

    def test_order_does_not_matter(self):
        self.assertEqual(c.removed([LEN, TIMEOUT], [TIMEOUT, LEN], ()), [])

    def test_accepts_exact_lines_only(self):
        self.assertEqual(c.removed([LEN, TIMEOUT], [], (TIMEOUT,)), [LEN])
        self.assertEqual(c.removed([TIMEOUT], [], (TIMEOUT[:-5], "with_call_timeout")), [TIMEOUT])

    def test_unused_accepted_lines_are_harmless(self):
        # They stay until the next release moves the baseline.
        self.assertEqual(c.removed([LEN], [LEN], (TIMEOUT,)), [])


class MainTests(unittest.TestCase):
    """Both tools must run, and either of them must be able to fail the check."""

    def run_main(self, version="1.0.0", semver=0, new=(LEN, TIMEOUT), default=(LEN,), hidden=()):
        def tags(pattern, *options):
            return list(hidden) if "--no-merged" in options else ["v1.0.0"]

        def listing(directory, *features):
            if directory != c.ROOT:
                return [LEN, TIMEOUT] if features else [LEN]
            return list(new if features else default)

        with patch.object(c, "tags", side_effect=tags), \
                patch.object(c, "current_version", return_value=version), \
                patch.object(c, "unpack") as unpack, \
                patch.object(c, "semver_checks", return_value=semver) as checks, \
                patch.object(c, "listing", side_effect=listing), \
                patch("builtins.print") as printed:
            try:
                c.main()
                failed = False
            except SystemExit as exc:
                failed = exc.code not in (None, 0)
        if not hidden:
            self.assertEqual(unpack.call_args.args[0], "v1.0.0")
            checks.assert_called_once()
        text = "\n".join(" ".join(map(str, call.args)) for call in printed.call_args_list)
        return failed, text

    def test_passes_without_changes(self):
        self.assertFalse(self.run_main()[0])

    def test_a_changed_type_fails(self):
        failed, text = self.run_main(new=(LEN, TIMEOUT_U64))
        self.assertTrue(failed)
        self.assertIn(TIMEOUT, text)
        self.assertNotIn(LEN, text)

    def test_an_item_lost_only_with_default_features_fails(self):
        # Most users build without features, and `--all-features` hides the loss.
        failed, text = self.run_main(default=())
        self.assertTrue(failed)
        self.assertIn(LEN, text)

    def test_a_line_lost_in_both_builds_is_printed_once(self):
        failed, text = self.run_main(new=(TIMEOUT,), default=())
        self.assertTrue(failed)
        self.assertEqual(text.count(LEN), 1)

    def test_a_release_outside_the_history_fails(self):
        # Otherwise 1.0.0 would be compared with 0.2.0 and any break would pass.
        self.assertTrue(self.run_main(version="1.1.0", hidden=("v1.1.0",))[0])

    def test_a_semver_finding_fails(self):
        self.assertTrue(self.run_main(semver=100)[0])
        self.assertTrue(self.run_main(semver=1, version="1.1.0")[0])

    def test_a_new_major_version_reports_but_passes(self):
        failed, text = self.run_main(version="2.0.0", new=(LEN,))
        self.assertFalse(failed)
        self.assertIn(TIMEOUT, text)


class ListingTests(unittest.TestCase):
    def test_an_empty_listing_is_an_error(self):
        # Otherwise a broken tool would look like an empty, compatible API.
        for text in ("\n", "impl core::marker::StructuralPartialEq for bitrix24::Id\n"):
            with self.subTest(text=text), self.assertRaises(SystemExit):
                self.listing(text)

    def test_keeps_derived_traits_without_macro_internals(self):
        # An update of serde or Rust may rename the internals.
        kept = ["impl serde_core::ser::Serialize for bitrix24::oauth::TokenSet",
                "impl core::error::Error for bitrix24::app::AppError"]
        internals = [
            "impl core::marker::StructuralPartialEq for bitrix24::Id",
            "pub fn bitrix24::oauth::TokenSet::serialize<__S>(&self, __S) -> "
            "core::result::Result<<__S as serde_core::ser::Serializer>::Ok, <__S as serde_core::ser::Serializer>::Error>",
        ]
        self.assertEqual(self.listing("\n".join(kept + internals)), kept)

    def listing(self, text):
        done = subprocess.CompletedProcess([], 0)
        with patch.object(c.subprocess, "run", return_value=done), \
                patch.object(c.subprocess, "check_output", return_value=text) as tool:
            lines = c.listing(c.ROOT, "--all-features")
        # A third `s` would hide derived impls, including serde and thiserror.
        self.assertIn("-ss", tool.call_args.args[0])
        return lines


if __name__ == "__main__":
    unittest.main()
