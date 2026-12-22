//! CPU: batch planning and request-body encoding (phpq) through the public API.

mod common;

use bitrix24::Batch;
use common::{data, Config, Suite};
use serde_json::Value;

fn plan(params: &[Value], method: &str, halt: bool) -> Batch {
    let mut batch = Batch::new();
    batch.halt = halt;
    for p in params {
        batch.add(method, p).unwrap();
    }
    batch
}

fn body_len(batch: &Batch) -> usize {
    // Request bytes are private; use the ids as a smoke check instead.
    batch.prepare().unwrap().iter().map(|c| c.ids().len()).sum()
}

fn main() {
    let mut s = Suite::from_args();

    let deals: Vec<Value> = (0..50).map(data::deal_add).collect();
    let deals_json: usize = deals
        .iter()
        .map(|v| serde_json::to_vec(v).unwrap().len())
        .sum();

    // Batch::add x50 (params -> Value tree, id generation) + prepare (phpq + body).
    s.bench(
        "batch/build50_deal_add",
        Config::default().bytes(deals_json),
        || {
            let b = plan(&deals, "crm.deal.add", false);
            let chunks = b.prepare().unwrap();
            chunks.len()
        },
    );

    // prepare() only, on a prebuilt 50-command plan: phpq + JSON body.
    let deal_plan = plan(&deals, "crm.deal.add", false);
    assert_eq!(body_len(&deal_plan), 50);
    s.bench(
        "batch/prepare50_deal_add",
        Config::default().bytes(deals_json),
        || deal_plan.prepare().unwrap().len(),
    );

    // Deep nesting: filter/select/order, 6 nested levels, 200-element string array.
    let deep: Vec<Value> = (0..50).map(data::deep_params).collect();
    let deep_json: usize = deep
        .iter()
        .map(|v| serde_json::to_vec(v).unwrap().len())
        .sum();
    let deep_plan = plan(&deep, "crm.deal.list", true);
    s.bench(
        "batch/prepare50_deep_nested",
        Config::default().bytes(deep_json),
        || deep_plan.prepare().unwrap().len(),
    );

    // Large plan: 5000 commands -> 100 chunks, all bodies held at once.
    let many: Vec<Value> = (0..5000).map(data::deal_add).collect();
    s.bench(
        "batch/build5000_deal_add",
        Config::default().items(5000),
        || {
            let b = plan(&many, "crm.deal.add", false);
            b.len()
        },
    );
    let many_plan = plan(&many, "crm.deal.add", false);
    s.bench(
        "batch/prepare5000_deal_add",
        Config::default().items(5000),
        || many_plan.prepare().unwrap().len(),
    );
    s.bench(
        "batch/chunks5000_deep_clone",
        Config::default().items(5000),
        || many_plan.chunks().len(),
    );
}
