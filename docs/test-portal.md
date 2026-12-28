# Testing without access to Bitrix24

Enable `test-support` for the SDK in your dev dependencies. The flag stays off in a regular build. For an example of an external project, see [CI](https://github.com/bitrix24/b24rustsdk/blob/main/.github/consumer/Cargo.toml).

```toml
[dev-dependencies]
bitrix24 = { path = "../b24rustsdk", features = ["test-support"] }
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt"] }
```

```rust
use bitrix24::testing::{Portal, Reply, Version::V1};
use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let portal = Portal::start().await;
portal.enqueue(V1, "user.get", Reply::json(200, json!({"result":[{"ID":"7"}],"next":50}))?)?;
portal.enqueue(V1, "user.get", Reply::ok(json!([{"ID":"9"}])))?;
let client = portal.client(V1)?;
let mut pages = client.pages("user.get", &())?;
assert_eq!(pages.take(2).await?.len(), 2);
let calls = portal.calls_to(V1, "user.get");
assert_eq!(calls.len(), 2);
assert_eq!(calls[1].params["start"], 50);
portal.verify()?;
# Ok(())
# }
```

The portal listens only on the loopback interface. It accepts JSON objects by POST on webhook routes, and an array of commands on the v3 `batch` route. Use fictitious data. Until `reset().await` or until the portal is dropped, memory holds request parameters and responses. History snapshots live separately. Checking OAuth, events and files requires a different test environment.

- Specify the method name without `.json`. For `Client::call_batch_v3`, use the `batch` route of version `V3` and a `Reply::ok(json!([...]))` response with one element per command. `Call::params` of such a request holds the array of commands. The queues for v1 and v3 are separate. The last response repeats until a new one is added. Client retry attempts also consume the queue.
- `calls()` returns the history in arrival order, and `calls_to()` returns only the calls for one version and method. To check the exact number of calls, check the length of the list.
- An unexpected request receives HTTP 501. After the requests finish, call `verify()` to detect such requests and unused responses. `reset().await` clears the scenarios, history and counters without stopping the server.
