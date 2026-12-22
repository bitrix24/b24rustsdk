"""Offline checks for the source comparison tool, without a Go checkout."""
import unittest

from typed_coverage import fields, inventory, sources, OAUTH_ONLY, ROOT


class CoverageTests(unittest.TestCase):
    def test_rust_snapshot(self):
        _, groups = sources(ROOT, "HEAD", True)
        methods = inventory(groups)
        self.assertEqual(len(methods), 216)
        self.assertEqual(sum(v == 1 for v, _ in methods), 128)
        for method in ("app.info", "scope", "method.get", "feature.get", "app.option.get",
                       "app.option.set", "user.option.get", "user.option.set", "placement.list",
                       "placement.get", "placement.bind", "placement.unbind"):
            self.assertIn((1, method), methods)
        wave_ten = {
            "currency": {"add", "update", "delete", "fields", "list", "get", "base.get", "base.set"},
            "currency.localizations": {"get", "fields", "set", "delete"},
            "item.productrow": {"get", "list", "fields", "add", "update", "delete", "set",
                                "getAvailableForPayment"},
        }
        for group, actions in wave_ten.items():
            for action in actions:
                self.assertIn((1, f"crm.{group}.{action}"), methods)
        self.assertIn((1, "crm.requisite.list"), methods)
        for action in ("get", "list", "add", "update", "delete"):
            self.assertIn((1, f"crm.requisite.userfield.{action}"), methods)
            for owner in ("company", "contact"):
                self.assertIn((3, f"crm.{owner}.address.{action}"), methods)
        for action in ("get", "set", "delete"):
            self.assertIn((3, f"crm.lead.address.{action}"), methods)
        # The same literal occurs in two services with different contracts.
        self.assertIn((3, "crm.address.list"), methods)
        requisite_groups = {
            "link": {"fields", "get", "list", "register", "unregister"},
            "preset": {"fields", "get", "list", "countries", "add", "update", "delete"},
            "preset.field": {"fields", "get", "list", "availabletoadd", "add", "update", "delete"},
        }
        for group, actions in requisite_groups.items():
            for action in actions:
                self.assertIn((1, f"crm.requisite.{group}.{action}"), methods)
        self.assertIn((1, "crm.enum.addresstype"), methods)
        for action in ("fields", "list", "add", "update", "delete"):
            self.assertIn((1, f"crm.address.{action}"), methods)
            self.assertIn((1, f"crm.requisite.bankdetail.{action}"), methods)
        self.assertIn((1, "crm.requisite.bankdetail.get"), methods)
        self.assertEqual(sum(v == 3 for v, _ in methods), 88)
        for method in ("crm.requisite.list", "crm.requisite.lookup", "crm.company.addbyinn",
                       "crm.company.requisite.addbyinn"):
            self.assertIn((3, method), methods)
        for party in ("client", "mycompany"):
            for action in ("get", "set"):
                self.assertIn((3, f"crm.deal.{party}requisite.{action}"), methods)
        for owner in ("company", "contact"):
            self.assertIn((3, f"crm.{owner}.bankrequisite.list"), methods)
            for action in ("get", "list"):
                self.assertIn((3, f"crm.{owner}.requisite.preset.{action}"), methods)
            for resource in ("", "address.", "bankrequisite."):
                for action in ("get", "list", "add", "update", "delete"):
                    self.assertIn((3, f"crm.{owner}.requisite.{resource}{action}"), methods)
        self.assertEqual(len(dict(fields(groups, True))), 6)
        for name in OAUTH_ONLY:
            groups.pop(name)
        self.assertEqual(len(inventory(groups)), 203)
        self.assertIn((3, "crm.lead.get"), inventory(groups))
        self.assertIn((1, "crm.item.get"), inventory(groups))

    def test_owner_routes_require_both_names(self):
        name = "crm/requisites/records.rs"
        first = 'pub async fn get() { self.method("crm.company.requisite.get", '
        pair = first + '"crm.contact.requisite.get") }'
        self.assertEqual(len(inventory({name: (3, pair)})), 2)
        second = pair.replace("get", "list")
        crossed = pair.replace("contact.requisite.get", "contact.requisite.list") + "\n" + (
            second.replace("contact.requisite.list", "contact.requisite.get"))
        with self.assertRaises(ValueError):
            inventory({name: (3, crossed)})
        for version, code in [(1, pair), (3, first), (3, pair.replace("contact", "lead")),
                              (3, first + '"crm.contact.requisite.list") }')]:
            with self.assertRaises(ValueError):
                inventory({name: (version, code)})

    def test_owner_address_routes_are_distinct_from_requisite_addresses(self):
        name = "crm/owner_addresses.rs"
        valid = ('pub async fn list() { self.method("crm.company.address.list", '
                 '"crm.contact.address.list") }')
        self.assertEqual(inventory({name: (3, valid)}),
                         {(3, "crm.company.address.list"), (3, "crm.contact.address.list")})
        for invalid in [valid.replace("address.", "requisite.address."),
                        valid.replace("contact.address.list", "contact.address.get"),
                        valid.replace("contact.", "lead.")]:
            with self.assertRaises(ValueError):
                inventory({name: (3, invalid)})

    def test_missing_or_unrelated_literal(self):
        for code in ['pub async fn get() {}', 'const UNUSED: &str = "crm.lead.get";']:
            with self.assertRaises(ValueError):
                inventory({"crm.rs": (3, code)})

    def test_bare_scope_counts_only_in_the_application_service(self):
        call = 'pub async fn scopes() { self.read("scope", &params) }'
        self.assertEqual(inventory({"application.rs": (1, call)}), {(1, "scope")})
        other = 'pub async fn get() { self.read("crm.lead.get", &json!({"scope": 1})) }'
        self.assertEqual(inventory({"crm.rs": (3, other)}), {(3, "crm.lead.get")})
        with self.assertRaises(ValueError):
            inventory({"crm.rs": (3, call)})

    def test_go_record_required(self):
        code = 'func (c *Client) DealGet() { const method = "crm.deal.get" }'
        groups = {"crm/deal.go": (3, code)}
        self.assertEqual(inventory(groups), {(3, "crm.deal.get")})
        with self.assertRaises(ValueError):
            dict(fields(groups, False))
        record = 'type Deal struct {\n ID b24.ID `json:"id,omitempty"`\n Raw []byte `json:"-"`\n}'
        groups["crm/deal.go"] = (3, code + "\n" + record)
        self.assertEqual(dict(fields(groups, False)), {"Deal": {"id"}})


if __name__ == "__main__":
    unittest.main()
