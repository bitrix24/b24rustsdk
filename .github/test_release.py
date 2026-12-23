"""Offline tests. No real tag, token, network request or Cargo invocation."""
import contextlib
import tempfile
import unittest
from unittest.mock import patch

import release as r


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch("builtins.print"))
        self.enterContext(patch.dict(r.os.environ, GITHUB_REPOSITORY=r.REPO,
                                     GITHUB_REF="refs/heads/main", GITHUB_SHA="dispatch",
                                     CONFIRMATION=f"publish bitrix24 {r.VERSION}"))
        # main can already contain a newer manifest than the pinned SDK.
        self.enterContext(patch.object(r.Path, "read_text", return_value=f"""
[package]
name = "bitrix24"
version = "{r.VERSION}"
repository = "https://github.com/{r.REPO}"
publish = ["crates-io"]
"""))
        self.git = self.enterContext(patch.object(r.subprocess, "check_output",
                                                  side_effect=[r.SHA, b""]))
        self.run_ci = dict(head_sha=r.SHA, head_branch=r.TAG, event="push",
                           conclusion="success", path=".github/workflows/ci.yml")
        self.tag = dict(tag=r.TAG, object=dict(type="commit", sha=r.SHA))
        self.responses = {
            "": dict(visibility="public"),
            "/branches/main": dict(protected=True),
            "/commits/main": dict(sha="dispatch"),
            "/git/ref/tags/" + r.TAG: dict(object=dict(type="tag", sha="tag-object")),
            "/git/tags/tag-object": self.tag,
            f"/actions/workflows/ci.yml/runs?event=push&head_sha={r.SHA}":
                dict(workflow_runs=[self.run_ci]),
        }
        self.enterContext(patch.object(r, "api", side_effect=self.responses.__getitem__))
        self.registered = None
        self.crate = {"crate": {"repository": "https://github.com/" + r.REPO},
                      "versions": [{"num": "0.0.1"}]}
        self.registry = self.enterContext(patch.object(
            r, "registry", side_effect=lambda path="": self.registered if path else self.crate))
        self.env = dict(can_admins_bypass=False,
                        deployment_branch_policy=dict(custom_branch_policies=True))
        self.review(True)
        self.policies = dict(total_count=1, branch_policies=[dict(type="branch", name="main")])
        self.responses.update({
            "/environments/release": self.env,
            "/environments/release/deployment-branch-policies": self.policies,
        })
        for key, types in (("30226692", ["update", "deletion"]), ("30226697", ["creation"])):
            self.responses["/rulesets/" + key] = dict(
                enforcement="active", target="tag", rules=[dict(type=t) for t in types],
                conditions=dict(ref_name=dict(include=["refs/tags/v*"], exclude=[])))

    def review(self, independent):
        self.env["protection_rules"] = [
            dict(type="required_reviewers", prevent_self_review=independent, reviewers=[{}])]

    def test_verify_existing(self):
        self.registered = {"version": {"checksum": r.DIGEST}}
        r.gate("verify")
        self.registry.assert_called_with("/" + r.VERSION)

    def test_confirmation(self):
        r.os.environ["CONFIRMATION"] = "publish bitrix24 wrong"
        self.assertRaisesRegex(SystemExit, "confirmation", r.gate, "publish")

    def test_missing_crate(self):
        self.registry.side_effect = None
        self.registry.return_value = None
        self.assertRaisesRegex(SystemExit, "existing", r.gate, "publish")

    def test_index_already_lists_version(self):
        self.crate["versions"].append({"num": r.VERSION})
        self.assertRaisesRegex(SystemExit, "registered", r.gate, "publish")

    def test_wrong_repository(self):
        self.crate["crate"]["repository"] = "https://example.org/fork"
        self.assertRaisesRegex(SystemExit, "existing", r.gate, "verify")

    def test_verify_existing_mismatch(self):
        self.registered = {"version": {"checksum": "changed"}}
        self.assertRaisesRegex(SystemExit, "checksum", r.gate, "verify")

    def test_unprotected_main(self):
        self.responses["/branches/main"]["protected"] = False
        self.assertRaisesRegex(SystemExit, "Unprotected", r.gate, "verify")

    def test_admin_bypass(self):
        self.env["can_admins_bypass"] = True
        self.assertRaisesRegex(SystemExit, "bypass", r.gate, "publish")

    def test_extra_branch(self):
        self.policies["total_count"] = 2
        self.assertRaisesRegex(SystemExit, "Only main", r.gate, "publish")

    def test_tag_named_main(self):
        self.policies["branch_policies"][0]["type"] = "tag"
        self.assertRaisesRegex(SystemExit, "Only main", r.gate, "verify")

    def test_disabled_tag_rules(self):
        self.responses["/rulesets/30226692"]["enforcement"] = "disabled"
        self.assertRaisesRegex(SystemExit, "tag protection", r.gate, "publish")

    def test_tag_exemption(self):
        self.responses["/rulesets/30226697"]["conditions"]["ref_name"]["exclude"] = ["refs/tags/v0.1.0"]
        self.assertRaisesRegex(SystemExit, "tag protection", r.gate, "verify")

    def test_valid_release(self):
        r.gate("publish")
        self.registry.assert_called_with("/" + r.VERSION)

    def test_wrong_checkout_head(self):
        self.git.side_effect = ["wrong-head", b""]
        self.assertRaisesRegex(SystemExit, "Wrong checkout", r.gate, "verify")
        self.registry.assert_not_called()

    def test_dirty_checkout(self):
        self.git.side_effect = [r.SHA, b" M Cargo.toml"]
        self.assertRaisesRegex(SystemExit, "Wrong checkout", r.gate, "publish")

    def test_archive_checksum(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.chdir(tmp):
            package = r.Path("target/package")
            staged = package / "tmp-crate" / f"bitrix24-{r.VERSION}.crate"
            staged.parent.mkdir(parents=True)
            self.enterContext(patch.object(r, "DIGEST", r.hashlib.sha256(b"accepted").hexdigest()))
            (package / staged.name).write_bytes(b"accepted")
            self.assertRaisesRegex(SystemExit, "Missing cargo publish", r.main, "checksum")
            staged.write_bytes(b"modified")
            self.assertRaisesRegex(SystemExit, "Archive mismatch", r.main, "checksum")
            staged.write_bytes(b"accepted")
            (package / staged.name).unlink()
            r.main("checksum")

    def test_lightweight_tag(self):
        self.responses["/git/ref/tags/" + r.TAG]["object"] = dict(type="commit", sha=r.SHA)
        self.assertRaisesRegex(SystemExit, "Expected annotated", r.gate, "publish")

    def test_tag_points_to_non_commit(self):
        self.tag["object"]["type"] = "tree"
        self.assertRaisesRegex(SystemExit, "Tag does not point", r.gate, "publish")

    def test_wrong_commit(self):
        self.tag["object"]["sha"] = "other"
        self.assertRaisesRegex(SystemExit, "Tag", r.gate, "publish")

    def test_private(self):
        self.responses[""]["visibility"] = "private"
        self.assertRaisesRegex(SystemExit, "public", r.gate, "publish")

    def test_wrong_branch(self):
        r.os.environ["GITHUB_REF"] = "refs/heads/topic"
        self.assertRaisesRegex(SystemExit, "ref", r.gate, "publish")

    def test_stale_dispatch(self):
        self.responses["/commits/main"]["sha"] = "changed"
        self.assertRaisesRegex(SystemExit, "stale", r.gate, "publish")

    def test_review(self):
        self.review(False)
        self.assertRaisesRegex(SystemExit, "review", r.gate, "publish")

    def test_ci_failure(self):
        self.run_ci["conclusion"] = "failure"
        self.assertRaisesRegex(SystemExit, "push CI", r.gate, "publish")

    def test_missing_tag_ci(self):
        self.run_ci["head_branch"] = "main"
        self.assertRaisesRegex(SystemExit, "No tag CI", r.gate, "publish")

    def test_registered(self):
        self.registered = {}
        self.assertRaisesRegex(SystemExit, "registered", r.gate, "publish")

    def test_checksum(self):
        self.registered = {"version": {"checksum": "other"}}
        self.assertRaisesRegex(SystemExit, "checksum", r.main, "published")


if __name__ == "__main__":
    unittest.main()
