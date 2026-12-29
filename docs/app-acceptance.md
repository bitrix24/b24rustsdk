# Prepare live OAuth and event acceptance

[The app_acceptance example](../examples/app_acceptance.rs) is intended for one disposable test application and one portal. Start working with a real application only after the environment and the subscription actions have been agreed. The `check` command does not open a port, read the store or access the network.

See the [application check results](acceptance.md#oauth-ru) and [OAuth in REST v3](acceptance.md#oauth-v3-ru).

## What is already checked locally

```sh
cargo test --locked --features app,typed --example app_acceptance
cargo test --locked --features app,typed --lib
cargo build --locked --features app,typed --example app_acceptance
target/debug/examples/app_acceptance check
```

Local tests use synthetic data and loopback. They check the one-time `state`, configuration, saving and reading a new generation, matching an event to its marker, and revoking access after uninstall. The library tests separately check both regional services through mocks. These checks do not confirm that a public handler is reachable.

## Prepare each environment

1. Agree on separate test applications and portals for RU and Global. Use a local application with a page for the page check. To [repeat the RU uninstall check](acceptance.md#oauth-ru), use a test version of a Market application. Local applications have no versions. For the update check, prepare a second version of the same Market application.
2. Run the handler from a separate working directory with a private `target` subdirectory outside the published site directory. Use one process per environment. The port `127.0.0.1:18765` is fixed. Do not give other users access to this environment.
3. Prepare a trusted HTTPS domain for the handler with a valid certificate. The proxy passes the original Host, query, Content-Type and request body to loopback. Limit the body size to 1 MiB. The external routes are listed below. Do not publish `/begin` and do not log the query, authorization headers or bodies. Do not use a public webhook collector.
4. Set the OAuth return path to `/app`. You need access to `profile` and the event methods, and the right to manage the test application's subscriptions. To check all registrations, use an administrator of the test application.
   - For a [local application](https://apidocs.bitrix24.com/settings/app-installation/local-apps/installation-callback.html), use `/app` for the application page and `/events` for the initial installation path. Turn off installation completion by the application itself.
   - For the [Market application](https://apidocs.bitrix24.com/settings/app-installation/mass-market-apps/installation-callback.html), use REST-only mode without a page or setup wizard. Enter the HTTPS URL ending in `/events` in **Installation event handler URL**. The example expects an event at this address and cannot serve an installation wizard.
5. Set the values in the protected environment of the local process. Do not put them in commands with literal secrets, the repository, a chat or Actions.

| Variable | Value |
| --- | --- |
| `B24_TEST_HOST` | Exact domain of the test portal in lowercase, without scheme, port or path |
| `B24_TEST_REGION` | `ru` or `global`, according to the test application settings |
| `B24_TEST_CLIENT_ID`, `B24_TEST_CLIENT_SECRET` | Credentials of the dedicated OAuth client |
| `B24_TEST_CALLBACK_ORIGIN` | HTTPS address of the handler without path or query |
| `B24_TEST_VAULT_KEY` | Separate random 32-byte key in standard base64, unchanged until the run is finished |

To generate the key in the current macOS/Linux session, you can run `export B24_TEST_VAULT_KEY="$(openssl rand -base64 32)"` once. Keep the key separate from the file while you restart. The state is stored in `target/b24-app-acceptance.sealed` under AES-256-GCM and is bound to the domain, region, application and handler address. Use a separate directory and key for each environment. Do not run `cargo clean` during the check.

| Path | Purpose |
| --- | --- |
| `POST /events` | Initial installation, `ONAPPTEST`, update and uninstall |
| `POST /app` | Application page verification through `app.info` |
| `GET /app` | OAuth code return and one-time `state` check |
| `GET /begin` | Operator's local browser only, starts authorization after installation |

## L3. Exchange and refresh

- After a successful `check`, run `target/debug/examples/app_acceptance serve` in an interactive terminal. Install the test application. The required result is `PASS L4 Install`. On `PENDING`, complete the installation. If the application has a page, open it to check `app.info` again. The exchange is blocked until `installed=true` is confirmed. If the credentials become available only after the first save, make your incoming handler hold `ONAPPINSTALL` in memory with a size and time limit. Pass the original body and Content-Type to the running example and wait for successful verification. A proxy response that the request was accepted does not by itself confirm the installation.
- Open the [authorization start page](http://127.0.0.1:18765/begin) in a local browser. Sign in on the selected portal. Expect `PASS L3 exchange and profile`. The code is accepted once within five minutes for the same installation. [Full OAuth protocol](https://apidocs.bitrix24.com/settings/oauth/).
- In the terminal, enter `status`, then `refresh`. The new pair must be saved before the profile is read again. Check that the generation number increased by one. Enter `quit` and run `target/debug/examples/app_acceptance resume` from the same directory with the same settings. Expect `PASS L3 restarted` with the saved generation. [OAuth token refresh](https://apidocs.bitrix24.com/settings/oauth/auto-renewal.html).
- If the exchange or the save is not confirmed, stop. Do not repeat the exchange with the previous refresh token. If the response to an automatic or forced refresh is lost, the handler marks the state as incomplete. Recovery requires an agreed reconnection.

## Application methods

While the application is installed, enter `app-methods`. The command calls `app.info`, writes and reads a synthetic option in `app.option` and `user.option`, binds the `CRM_DEAL_DETAIL_TAB` placement to the `/app` address, checks it through `placement.get` and unbinds it. It then sends a REST v3 batch of two reads with the OAuth token. The `crm` and `placement` permissions are required. Expect four `PASS` lines.

## P0. Reading REST 3.0 through OAuth

Run this step separately in RU and Global after a successful `probe`, while the application is installed. You need permission to read CRM and a test application with the `crm` permission. In a normal run the example does not request deals.

Enter `probe-v3`. The command calls `crm.deal.list`, selecting only `id` with a limit of one row. An empty page is acceptable. The total time limit is 15 seconds. `PASS OAuth v3 crm.deal.list` is the confirmation. Record the region, SDK version and result without identifiers, addresses or response content. Repeat `probe` for v1. Live P0 acceptance stays open until both environments are checked.

## L4. Events and lifecycle

1. If the application has a page, open it in the portal and expect `PASS L4 page` on the same domain and in the same region. For a REST-only application without a page, record this step as not applicable.
2. Enter `bind` only on a dedicated application. The command reads `event.get` and registers the missing `ONAPPTEST`, `ONAPPUPDATE` and `ONAPPUNINSTALL` to its own address with an explicit `auth_type`. Existing registrations are not marked as its own. If the response is lost, check the state through `event.get` before continuing.
3. Enter `test`. Queue confirmation does not complete the check. Wait for `PASS L4 verified ONAPPTEST delivery`, which verifies the installation token and a matching `data.QUERY.marker`. The `status` command must show `pending=false`. If the response is lost, reconcile delivery before the next test. [Test event](https://apidocs.bitrix24.com/api-reference/events/test-handler.html).
4. For an uninstall-only check, go directly to step 5. For an [update check](https://apidocs.bitrix24.com/settings/app-update.html), install the agreed new version. Record `PASS L4 Update` and whether the token changed, without its value. A repeated `PASS L4 Install` does not confirm `ONAPPUPDATE`. If the token stayed the same, the rotation check stays open. Recheck registration and delivery with `bind` and `test`, and reopen the page if the application has one.
5. Enter `unbind-test` to remove the test subscription that the example registered. Run `check-uninstall`. The command compares [event.get](https://apidocs.bitrix24.com/api-reference/events/event-get.html) with the state of the separate test application. Exactly one online subscription registered by the example must remain for each of the two events, update and uninstall, with the expected URL and user. There must be no test subscription. If they do not match, stop before uninstalling and check the registrations. Save the time of the successful comparison.
6. Uninstall only the agreed test application and wait for `PASS L4 uninstall`. Check `status` and the expected local refusal of `probe`. End the process with `quit`. [Uninstall](https://apidocs.bitrix24.com/settings/app-uninstallation.html).
7. If you stop early, use `unbind` to remove the test and update subscriptions that the example registered. Both commands that remove subscriptions are blocked while `pending=true` and keep the uninstall subscription. If the confirmation never arrived, mark the test as incomplete and carry out an agreed uninstall of the application with a check of the remaining registrations. Reconcile the remaining registrations, close test access and remove the temporary publication of the handler. After reconciling the uninstall, destroy only the key and files of this run, following the rules of the test environment.

### If the uninstall notification did not arrive

Check that the application is gone from the application list, that the HTTPS handler is reachable, and when the POST was received at the entry point before parsing. Keep only the time, the route without parameters, the HTTP status and the check result. Do not refresh the previous pair. When the observation is over, stop the process and destroy the store and key of this test. A profile read error, closing the store and confirmed event delivery are three different results. If the last one is not confirmed, leave the stage open.

For each `POST /events`, before verifying the request, the handler writes the Unix time in milliseconds and a sequence number within the process to stderr. After processing, it writes the number and the HTTP status. Match them with the uninstall time and the HTTPS proxy log without parameters, headers or request bodies. If there is an entry and a 403, check the reason for the refusal. If there is no entry, ask the server owner for the send time and whether the event was queued. When a local application is deleted, separately check the order in which the OAuth client is deleted and the event is sent. A queue entry does not yet confirm delivery.

For [ONAPPUNINSTALL](https://apidocs.bitrix24.com/api-reference/common/events/on-app-uninstall.html), a verified installation token and a matching portal are enough. The example does not require a new OAuth pair. On a profile error, `probe` shows the available HTTP status and recognizes several known codes. A profile refusal does not by itself confirm that the event was received. If the handler gave no confirmation, leave this item open and separately record the end of the observation and the manual cleanup.

## Record

For each region, separately record the SHA, the time, the numeric generations before and after the restart, the outcome of the page check, the registrations, the queue confirmation and the fact of delivery, the update result, the state after uninstall, and the cleanup. If any evidence is missing, leave the corresponding step open. Do not include URLs with parameters, tokens, markers or personal data in the report.
