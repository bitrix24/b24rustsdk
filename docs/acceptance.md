# Checks on a dedicated test portal

Run the checks only on a dedicated CRM with mailings turned off. Test data is deleted by confirmed IDs, and the search by marker is used for reconciliation. After a lost response, do not repeat a write until you have checked for leftovers. For forms and logs, use a separate temporary webhook. Do not write it to git, command history or logs.

1. Build the executables with `cargo build --locked --all-features --examples`. Prepare the test file with `python3 examples/acceptance/fixture.py`.
2. For `target/debug/examples/acceptance`, pass `B24_TEST_HOST` with the exact name of the test host and `B24_TEST_WEBHOOK_URL` with the v1 endpoint through the process environment. The v3 endpoint is derived from the same webhook. For the `target/debug/examples/live` scenario, pass the same endpoint through `B24_SPIKE_WEBHOOK_URL`. Run the binaries from the repository root.
3. Run the reads first, then the write scenarios one after another. The webhook needs permissions for brief user data (`user_brief`), CRM and tasks. Do not request permission to change the organization structure for read tests.
4. After checking for leftovers, revoke only the temporary webhook and run `acceptance revoked`. Do not use production webhooks. OAuth and events are checked [separately on a test application](app-acceptance.md).

| Command in target/debug/examples | Check |
| --- | --- |
| `acceptance probe` | Compares a typed and a generic read of the current user |
| `acceptance catalog` | Compares `user.search` and `user.admin`, reads `user.fields`, `crm.item.fields` and `crm.item.list` |
| `acceptance pages` | Two pages of REST v3 tasks, order, no overlap and a validation error |
| `live` | L1 and L2. 61 deals, 1 contact, batch, Pages, Scan in both directions, update and delete of one email row, cleanup check |
| `acceptance contact` | L7. Creates and updates a test v3 contact, checks that the name is preserved, `crm.item.get/update` through v1, reads again through v3 and deletes through v1 |
| `acceptance files` | L5. Two inactive DOCX templates for the current user, JSON/base64 and multipart with text fields for the name and base64. Reads the first available numerator, checks the content, deletes and checks the list |
| `acceptance revoked` | Checks that access is denied after the temporary integration is deleted |

To check a single variant, pass `acceptance files json` or `acceptance files multipart-base64`. The diagnostic variant with a binary `fields[file]` part was removed: the SDK rejects it for template methods before any HTTP request. Each run can create a record. The [check_docx.py](../examples/acceptance/check_docx.py) script compares the text and the substitution in `word/document.xml` if the portal changed the archive. It does not check the layout of an arbitrary document.

Regular CI tests do not access the portal. Check the v3 endpoint format and uploads against the [REST v3 description](https://apidocs.bitrix24.com/api-reference/rest-v3.html) and the [template creation contract](https://apidocs.bitrix24.com/api-reference/crm/document-generator/templates/crm-document-generator-template-add.html).

## Scope of the checks

The results below were obtained on builds before 0.1.0 unless a version is given. Before a release, the applicable scenarios are repeated on the final commit.

<a id="docx"></a>
### DOCX

JSON with a name and base64 pair and multipart with a base64 text field were checked. The template handler does not read a separate binary part, so the SDK encodes the bytes itself through `TemplateFile::from_bytes`. This path was checked in RU: the text and the substitution in the downloaded DOCX matched.

<a id="oauth-ru"></a>
### Application

During acceptance testing for 0.1.0 on December 20, 2026, we verified code exchange, OAuth token refresh, session recovery after a restart and `ONAPPTEST` delivery in RU and Global. For local applications in both regions, `event.get` confirmed the `ONAPPUPDATE` and `ONAPPUNINSTALL` subscriptions. After removal, both portals returned HTTP 401 for the old credentials. We did not observe `ONAPPUNINSTALL` for either local application. In two earlier RU runs, the handler also received no requests for 100–120 seconds after removal.

**Uninstall.** In a separate RU test, we removed a test version of a REST-only Market application. The handler received `ONAPPUNINSTALL` via `POST /events`, verified the event and returned HTTP 200. The example removed the local grant and rejected the next `probe` locally. Live delivery in Global remains unverified.

**Update.** Installing draft version 2 over version 1 through a test link in RU triggered another `ONAPPINSTALL` with the same `application_token`. Live delivery of `ONAPPUPDATE` and token rotation remain unverified. This test did not cover updates to a published application.

<a id="oauth-v3-ru"></a>
### REST v3

A read through OAuth and a v3 batch with the token in the `Authorization: Bearer` header were checked in RU. v3 batches of reads and writes and a batch of 50 commands were checked through a webhook. A batch in which an invalid command followed `crm.contact.add` returned HTTP 400 without command results, but the contact was created: the portal does not roll back the batch. The portal accepted batches of 51, 100 and 101 reads, so the SDK limit of 50 commands is conservative. In Global, `crm.deal.list` and a v3 batch succeeded over OAuth in the final acceptance run of 0.1.0 on December 20, 2026.

<a id="crm-ru-wave7"></a>
### CRM

Requisites, bank details and addresses were checked. For links, requisite presets and their fields, local tests are available.

On December 23, 2026, the [search for leads by a city mask](typed-leads.md#find-leads-by-part-of-an-address) was checked in RU on the 0.1.0 package from crates.io. On ten test leads, the check verified exact IDs, letter case, `%`, `_`, escaping and five HTTP 400 refusals, each after one request. The webhook belonged to an administrator.

On December 24, 2026, a check on the same portal showed that the search does not return leads the user cannot access. Three test leads matched a mask made of a Cyrillic city prefix and `%`. The administrator received all three through the SDK, and an employee with permission to read only their own leads received their own two. For `crm.lead.get` with the ID of someone else's lead, the portal answered HTTP 400 `BITRIX_REST_V3_EXCEPTION_ENTITYNOTFOUNDEXCEPTION`. The employee sent the search with the same request body, but from a browser session and not through the SDK.
