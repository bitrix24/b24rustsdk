//! End to end: the blocking client against the in-process HTTP/1 server,
//! next to the async client doing the same work.

mod common;

use common::server::{client_runtime, envelope, Reply, Server};
use common::{data, Config, Suite};
use std::time::Duration;

const PROFILE: &str = r#"{"ID":"1","ADMIN":true,"NAME":"Bench","LAST_NAME":"User"}"#;
const THREADS: usize = 14;
const CALLS: usize = 4;

fn main() {
    let mut s = Suite::from_args();

    let profile = envelope(PROFILE);
    let (list, _) = data::list_of_size(1 << 20);
    let list = envelope(&list);
    let server = Server::start(4, move |method, _body| match method {
        "list.1m" => Reply::ok(list.clone()),
        _ => Reply::ok(profile.clone()),
    });
    let blocking = bitrix24::blocking::Client::builder(server.webhook())
        .allow_http_loopback()
        .retry(bitrix24::Retry {
            max_attempts: 1,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        })
        .build()
        .expect("blocking client");
    let client = server.client();
    let rt = client_runtime();

    s.bench("blocking/profile_tiny", Config::default().items(1), || {
        blocking.call("profile", &()).unwrap()
    });
    s.bench(
        "blocking/async_profile_tiny",
        Config::default().items(1),
        || rt.block_on(client.call("profile", &())).unwrap(),
    );

    let items = THREADS * CALLS;
    s.bench(
        "blocking/threads14_list_1m",
        Config::heavy().items(items),
        || {
            std::thread::scope(|scope| {
                for _ in 0..THREADS {
                    let blocking = blocking.clone();
                    scope.spawn(move || {
                        for _ in 0..CALLS {
                            blocking.call("list.1m", &()).unwrap();
                        }
                    });
                }
            })
        },
    );
    s.bench(
        "blocking/async_tasks14_list_1m",
        Config::heavy().items(items),
        || {
            rt.block_on(async {
                let mut set = tokio::task::JoinSet::new();
                for _ in 0..THREADS {
                    let client = client.clone();
                    set.spawn(async move {
                        for _ in 0..CALLS {
                            client.call("list.1m", &()).await.unwrap();
                        }
                    });
                }
                while let Some(done) = set.join_next().await {
                    done.unwrap();
                }
            })
        },
    );
}
