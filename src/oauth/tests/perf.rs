//! Timing probes for the refresh path. Ignored by default; run with
//! `cargo test --release --all-features --lib oauth::tests::perf -- --ignored --nocapture`.
use super::*;
use std::time::Instant;

const CALLERS: usize = 1000;

async fn fan_out(session: &Session, generation: u64) -> (Duration, usize) {
    let start = Instant::now();
    let tasks: Vec<_> = (0..CALLERS)
        .map(|_| {
            let s = session.clone();
            tokio::spawn(async move { s.refresh(generation).await })
        })
        .collect();
    let mut failed = 0;
    for task in tasks {
        failed += usize::from(task.await.unwrap().is_err());
    }
    (start.elapsed(), failed)
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "timing probe"]
async fn perf_refresh_herd() {
    let (mut herd, mut stale, mut failing) = (vec![], vec![], vec![]);
    let server = MockServer::start().await;
    let (session, _) = setup(&server).await;
    let refused = MockServer::start().await;
    Mock::given(path("/oauth/token/"))
        .respond_with(ResponseTemplate::new(400))
        .mount(&refused)
        .await;
    for n in 0..21 {
        rotation(
            &server,
            n,
            ResponseTemplate::new(200).set_body_json(pair(&server, n + 1)),
        )
        .await;
        let (t, failed) = fan_out(&session, n).await;
        assert_eq!(failed, 0);
        herd.push(t);
        let (t, failed) = fan_out(&session, n).await;
        assert_eq!(failed, 0);
        stale.push(t);

        let (blocked, _) = setup(&refused).await;
        let (t, failed) = fan_out(&blocked, 0).await;
        assert_eq!(failed, CALLERS);
        failing.push(t);
    }
    // Dropping a pooled MockServer inside a multi-thread runtime can spin
    // in its verify step; the probe has nothing to verify.
    std::mem::forget(server);
    std::mem::forget(refused);
    println!(
        "PERF herd1000={:?} stale1000={:?} failed1000={:?}",
        median(herd),
        median(stale),
        median(failing)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "timing probe"]
async fn perf_snapshot() {
    let server = MockServer::start().await;
    let (session, _) = setup(&server).await;
    const N: u32 = 1_000_000;
    let start = Instant::now();
    for _ in 0..N {
        std::hint::black_box(session.snapshot().await.unwrap());
    }
    let single = start.elapsed() / N;
    let start = Instant::now();
    let tasks: Vec<_> = (0..8)
        .map(|_| {
            let s = session.clone();
            tokio::spawn(async move {
                for _ in 0..N / 8 {
                    std::hint::black_box(s.snapshot().await.unwrap());
                }
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    let contended = start.elapsed() / N;
    println!("PERF snapshot single={single:?} 8threads_per_op={contended:?}");
    std::mem::forget(server);
}
