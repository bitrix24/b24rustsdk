# OAuth application subscriptions in REST v1

Enable the `typed` and `oauth` Cargo features and create a client with `Client::from_session` or `Client::session_builder`. All five methods are available through `client.events()`. The types are in `bitrix24::typed::events`.

The [rules for working with events](https://apidocs.bitrix24.com/api-reference/events/) require application authorization. Before any HTTP request, the SDK returns `Error::V3Unsupported` with the method name on a REST v3 endpoint and `Error::Params` for a v1 webhook. If the server itself responded with `WRONG_AUTH_TYPE` or `ACCESS_DENIED`, the code stays in `Error::Api`.

| SDK method | REST v1 request | Result inside `bitrix24::Result` |
| --- | --- | --- |
| `bind(&BindParams)` | [event.bind](https://apidocs.bitrix24.com/api-reference/events/event-bind.html) takes a subscription and an optional `options` object | `bool` from `result`, including `false` |
| `unbind(&Subscription)` | [event.unbind](https://apidocs.bitrix24.com/api-reference/events/event-unbind.html) takes the removal conditions | `u64` from `result.count`. Zero means there are no matching handlers |
| `get()` | [event.get](https://apidocs.bitrix24.com/api-reference/events/event-get.html) without parameters | `Vec<Handler>` from `result` in registration order, without pagination |
| `available(&AvailableParams)` | [events](https://apidocs.bitrix24.com/api-reference/events/events.html) takes optional `SCOPE` and `FULL` | `Vec<String>` from `result` with event codes |
| `test(&TestParams)` | [event.test](https://apidocs.bitrix24.com/api-reference/events/test-handler.html) passes arbitrary top-level parameters to `data.QUERY` of the `ONAPPTEST` event | `u64`, only the number `1` is accepted. It confirms queueing |

## Check a subscription

The example is only compiled. The domain is fictitious. An acceptance test on a portal requires a completed application installation. Before registering, check the existing subscriptions with `get()`. Save the conditions of the new subscription so that you can remove it later.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::events::{BindParams, Subscription, TestParams};

async fn subscribe(client: &Client, user: Id) -> Result<Option<Subscription>> {
    let events = client.events();
    let url = "https://example.invalid/notify";
    let existing = events.get().await?;
    if existing.iter().any(|row| {
        row.event.as_deref() == Some("ONAPPTEST")
            && row.handler.as_deref() == Some(url)
            && row.auth_type == Some(user)
    }) {
        return Ok(None);
    }

    let params = BindParams::new(Subscription::online_for_user("ONAPPTEST", url, user));
    let registered = events.bind(&params).await?;
    Ok(registered.then_some(params.subscription))
}

async fn enqueue(client: &Client, marker: &str) -> Result<u64> {
    client.events().test(&TestParams::marker(marker)).await
}

async fn remove(client: &Client, created: &Subscription) -> Result<u64> {
    client.events().unbind(created).await
}
```

Pass the current user's ID to `subscribe`. On `Some(created)`, save the subscription, call `enqueue` with a unique marker and check `data.QUERY.marker` in the received and verified event. Remove only the created subscription with `remove`, including when the check fails. Verify the result with `get()`. Do not log the event body or tokens. You can add other fields to `TestParams.data`. The session sets the `auth` parameter.

## Subscription types and permissions

- For exact removal, use `Subscription::online_for_user(event, handler, user)`. It sends `event_type=online`, the event code, the handler URL and a numeric `auth_type`. A user without administrator rights can specify their own ID. For an administrator, `Id(0)` selects only subscriptions that run as the user who triggered the event.
- `Subscription::online(event, handler)` omits `auth_type`. On registration, the portal selects the user itself. **When [event.unbind](https://apidocs.bitrix24.com/api-reference/events/event-unbind.html) is called without this filter, an administrator removes the application's online subscriptions for this event and URL for all users.** A regular user removes only their own subscriptions.
- `Subscription::offline(event)` sends `event_type=offline` and `event`, and `Subscription::offline_for_connector(event, key)` adds the source key `auth_connector`. To remove the subscription, specify the same source key. Offline subscriptions require administrator rights. Whether the key can be used depends on the plan.
- The [ONOFFLINEEVENT](https://apidocs.bitrix24.com/api-reference/events/on-offline-event.html) notification about new entries in the queue is registered as an online subscription. To configure the interval, set `BindParams.options = Some(BindOptions::new(60))`. The field is sent as `options.minTimeout` in seconds. Zero is preserved.
- Without filters, `available` returns common events and events from the application's permissions. `full: Some(true)` extends the list to all events. A supplied `scope` takes precedence even when it is an empty string, which selects common events. The presence of a code in the extended list does not by itself give the right to subscribe.

## Responses and retries

Both lists accept an empty array. A missing `result`, a `null` value and a result of the wrong shape cause an error. In the `Handler` record itself, missing fields and `null` give `None`. The event code is available in `event`. The numeric `offline` field is read into `event_type` as `EventType::Online` for 0 and `EventType::Offline` for 1. Any other non-negative integer gives `EventType::Unknown`, and the number itself stays in `raw`. An online record has `handler` and `auth_type`. The decimal string `"0"` is preserved as `Some(Id(0))`. An offline record has `connector_id`, which may be an empty string. `raw` keeps the original JSON of the record together with unknown fields.

The `get` and `available` reads use `CallOptions::idempotent()`. `bind`, `unbind` and `test` use `CallOptions::default()`. After a dropped connection or HTTP 502 without an API code, the client automatically retries only reads. Within the attempt budget, the shared executor can retry a call on a top-level `QUERY_LIMIT_EXCEEDED` or after an OAuth refresh on `401 expired_token`. Before retrying a write manually, check the list of subscriptions or whether the test marker was received.
