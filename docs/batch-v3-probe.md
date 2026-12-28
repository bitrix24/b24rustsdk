# How to check batch in REST 3.0

The REST v3 batch experiment is isolated in an [example](../examples/batch_v3_probe.rs). Based on its results, the SDK gained [`BatchV3`](#ru) for the array format. A [check on a RU cloud portal](#ru) showed that the server accepts both variants. On an error, the check received no separate command results.

**`call_batch_v3` check in RU.** Batches of reads and writes and a batch of 50 commands succeeded over a webhook. A batch of `crm.contact.add` followed by an invalid command returned HTTP 400 without command results, but the contact was created: the portal runs commands in order and does not roll back the batch. So the SDK marks all commands `Unknown` and does not retry the batch. The portal also accepted batches of 51, 100 and 101 reads, so the SDK limit of 50 commands is conservative.

<a id="ru"></a>
## P2 decision after the live check

On a test portal in RU, two runs of eight requests each gave the same result. IDs and default preset flags were used for comparison.

| Request body | Company, contact | Contact, company | Sort error between reads |
| --- | --- | --- | --- |
| Array of commands from the documentation | HTTP 200, order kept | HTTP 200, order kept | HTTP 400, error of the whole batch |
| Object with named commands from the Go test | HTTP 200, order kept | HTTP 200, order kept | HTTP 400, error of the whole batch |

In both cases the error code is `BITRIX_REST_V3_EXCEPTION_VALIDATION_REQUESTVALIDATIONEXCEPTION`. There are no separate results. It is impossible to conclude which commands the server managed to run and whether there was a rollback. All commands read settings. Writes, OAuth and Global were not checked here.

The live run checked the code of the overall error and that the controls could be told apart. After a review, the example additionally requires that the ID sets match, that the JSON contains no duplicate keys and that the only field in `error.validation` is `name`. These additional conditions were checked on local responses. The original portal responses were not saved, so the exact field of the live error remained unconfirmed.

**Decision for 0.1.** REST 3.0 batch is supported by a separate interface, `BatchV3`. The v1 `Batch` API does not change. A regular `call("batch", …)` on a v3 client still returns `Error::V3Unsupported("batch")`.

- Array format only. `BatchV3::add(method, &query)` returns a `BatchV3Slot`, the position of the command. Read the result through `BatchV3Result::decode::<T>(slot)` or `get(slot)`. A slot of another batch gives `Error::Batch`. A clone of `BatchV3` is a separate batch with a new identity: slots of the original do not fit the results of the clone. The key order of `query` is kept in the sent bytes.
- Checked before any HTTP request: a v3 client (webhook `/rest/api/{user}/{key}/` or `Client::from_session_v3`), otherwise `Error::V1Unsupported("call_batch_v3")`; a non-empty batch; no more than `MAX_BATCH_V3_COMMANDS` = 50 commands; the method name and the ban on a nested `batch`. The REST 3.0 documentation does not publish a limit. The number 50 is taken from v1 and the JS SDK, where 51 commands passed on an on-premise build. It is not a server limit.
- OAuth: an array body cannot contain `auth`, so the token goes in the `Authorization: Bearer` header. The JS SDK does the same when it runs server-side. For the Rust SDK, the header was checked on wiremock and live in RU, and a v3 batch over OAuth also succeeded in Global, see the [acceptance results](acceptance.md#oauth-v3-ru).
- Response: HTTP 2xx, `result` is an array of exactly the same length, and no element contains a top-level `error` or `error_description` with a value other than `null`. Otherwise `Error::Protocol`.
- Any error returns `Error::BatchV3 { partial, source, .. }` with the original REST, transport or protocol error in `source`. If the request was definitely not sent (an invalid token header, an OAuth session error, a zero call timeout), all commands are `CmdState::NotSent`. Otherwise all commands are `CmdState::Unknown`.
- There are no retries. The SDK does not resend the batch after a timeout, a dropped connection or 5xx, nor after `QUERY_LIMIT_EXCEEDED` and `expired_token`. It is unknown whether the portal checks the limit and the token once on entry or before each command. A retry after partial writes would create duplicates. The caller decides whether to retry the batch. For OAuth: after `expired_token` the session refreshes the token before the error is returned, so the next `call_batch_v3` goes out with the new token. If the refresh failed, the next call returns `Error::OAuth`.

A batch rollback is not guaranteed: in RU, a write from a batch that ended with HTTP 400 persisted, see the [acceptance results](acceptance.md#oauth-v3-ru). Before retrying a batch with writes, reconcile the state on the portal.

## Running

Run from the repository root, without additional Cargo features. The local tests use only synthetic wiremock responses and do not read the webhook variables.

```sh
cargo test --offline --locked --example batch_v3_probe
```

A manual run on a dedicated test portal needs the `crm` scope and permission to view companies and contacts. First set two environment variables: `B24_TEST_WEBHOOK_URL` with an HTTPS **v1** webhook of the form `/rest/{user}/{key}/`, and `B24_TEST_HOST` with the exact host name in lower case, without a port or a trailing dot. Do not pass the secret in arguments. As in [acceptance](../examples/acceptance.rs), `bitrix24.team` and its subdomains, a non-standard port, user info in the address, a query, a fragment and other paths are excluded.

```sh
cargo run --offline --locked --example batch_v3_probe -- run
```

It is the `run` argument that enables the network. The Cargo flag `--offline` restricts only Cargo. The example sends up to eight sequential POST requests without a proxy, redirects or retries. Array batches go through `Client::call_batch_v3`, control reads and Named batches go through a separate reqwest client. The 4 MiB body limit and the check for duplicate nested keys apply only to this second path. The limits are 5 s to connect, 15 s for the whole request with the response and 4 MiB for the response body. The output contains only labels, HTTP statuses and allowed REST codes. Other codes are replaced with `other`.

## What is compared

The [REST 3.0 specification](https://apidocs.bitrix24.com/api-reference/rest-v3.html) defines a JSON POST to `/rest/api/{user}/{key}/batch` without `.json`. In the **Array** variant, the body root is an array of commands with the fields `method` and `query`. The response is expected to have a `result` array in the same order, where each element contains the result of its method. The **Named** variant repeats the structure of [TestV3BatchThroughCall from Go cc2c420](https://github.com/bitrix24/b24gosdk/blob/cc2c420407d04f74fe52b681c6d5db9346d3dd32/v3_test.go#L241). The commands are under object keys directly in the root, and the response in Go is a stub. Neither variant has a `cmd` wrapper. Members of a JSON object have no guaranteed order, so even a successful experiment with Named does not give a portable contract.

First, two single reads of [active requisite presets](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-preset-list-rest-v3.html) set the control responses.

| Key | Method | `query` |
| --- | --- | --- |
| `company` | `crm.company.requisite.preset.list` | `{"order":{"id":"asc"}}` |
| `contact` | `crm.contact.requisite.preset.list` | `{"order":{"id":"desc"}}` |
| `invalid` only in the middle of the batch | `crm.company.requisite.preset.list` | `{"order":{"name":"asc"}}` |

Each control checks the sort direction. The sequence of `(id, isDefault)` pairs from `result.items` stays in memory for comparison. The owner affects only the default preset flag, so the sort orders are opposite. If a control fails or the ID sets do not match (`inconsistent-ids`), the example stops. Matching controls, including two empty lists, give `ambiguous`. The order is not proven in this case.

Three different batches run for each format. In Named, the key order changes **in the sent bytes** while the command names stay the same.

| Scenario | Sequence | How to read the result |
| --- | --- | --- |
| Forward | company, contact | `ordered` means that both positions match the controls exactly |
| Reverse | contact, company | `ordered` is required again. The label `swapped` means the reverse order |
| Middle | company, invalid, contact | Sorting by `name` is forbidden. The expected code is `BITRIX_REST_V3_EXCEPTION_VALIDATION_REQUESTVALIDATIONEXCEPTION` |

The specification does not define the batch behavior on an error in the middle. A top-level `rest=…` shows an error of the whole response. It does not tell which commands ran. With HTTP 200 and an array of results, `continued` means that the expected `error` arrived between two matching responses. The labels `missing-tail` and `missing-error` mean, respectively, that the last response is absent and that the error position is skipped. `slots` shows only categories. `Different` can mean that the presets changed between requests, `Invalid` means an unfamiliar structure. `BareCode` marks a `code` field without an `error` wrapper. Such a response and an object instead of an array (`object-result`) require separate analysis and do not count.

Exit code 0 means that in **both** formats Forward and Reverse gave `ordered`, and Middle gave `continued` or the expected validation error of the whole batch with HTTP 400 or 200. Other outcomes give 1. Evaluate the lines of each format separately. Access, limit and transport errors and indistinguishable controls do not prove incompatibility. For Array, the line `rest=…` means that the SDK returned `Error::BatchV3`, and `sdk=protocol` means that the SDK rejected the response, for example an array of a different length or an object instead of an array. Named is not supported in the SDK: it needs a documented order guarantee.
