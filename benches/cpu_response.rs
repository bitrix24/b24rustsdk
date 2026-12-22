//! CPU: decoding an already received result through the public API.
//!
//! `CallResult` has private fields, so each result is fetched once from the
//! local server; only the decode/lookup work is timed. Envelope parsing
//! (`response::decode`) is private and is measured end to end in `e2e_call`.

mod common;

use bitrix24::lookup::{self, Segment};
use common::server::{client_runtime, envelope, Reply, Server};
use common::{data, Config, Suite};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::Value;
use std::collections::HashMap;

/// A typed projection of 10 selected fields; the other 51 are skipped.
#[derive(Deserialize)]
#[allow(dead_code)]
struct Deal {
    #[serde(rename = "ID")]
    id: bitrix24::Id,
    #[serde(rename = "TITLE")]
    title: String,
    #[serde(rename = "TYPE_ID")]
    type_id: String,
    #[serde(rename = "STAGE_ID")]
    stage_id: String,
    #[serde(rename = "CURRENCY_ID")]
    currency_id: String,
    #[serde(rename = "OPPORTUNITY")]
    opportunity: String,
    #[serde(rename = "COMPANY_ID")]
    company_id: bitrix24::Id,
    #[serde(rename = "CONTACT_ID")]
    contact_id: bitrix24::Id,
    #[serde(rename = "ASSIGNED_BY_ID")]
    assigned_by_id: bitrix24::Id,
    #[serde(rename = "COMMENTS")]
    comments: String,
}

fn main() {
    let mut s = Suite::from_args();

    let sizes: [(&str, usize); 3] = [("1k", 1 << 10), ("1m", 1 << 20), ("10m", 10 << 20)];
    let mut bodies = HashMap::new();
    let mut meta = Vec::new();
    for (label, size) in sizes {
        let (list, n) = data::list_of_size(size);
        meta.push((label, list.len(), n));
        bodies.insert(format!("list.{label}"), envelope(&list));
    }
    let server = Server::start(2, move |method, _| Reply::ok(bodies[method].clone()));
    let client = server.client();
    let rt = client_runtime();

    for (label, len, rows) in meta {
        let res = rt
            .block_on(client.call(&format!("list.{label}"), &()))
            .unwrap();
        assert_eq!(res.result.get().len(), len);
        let cfg = Config::default().bytes(len);

        s.bench(&format!("response/decode_value_{label}"), cfg, || {
            res.decode::<Value>().unwrap()
        });
        s.bench(&format!("response/decode_typed10of61_{label}"), cfg, || {
            let v: Vec<Deal> = res.decode().unwrap();
            assert_eq!(v.len(), rows);
            v
        });
        s.bench(&format!("response/decode_rawrows_{label}"), cfg, || {
            res.decode::<Vec<Box<RawValue>>>().unwrap()
        });
        s.bench(&format!("response/is_empty_{label}"), cfg, || {
            bitrix24::is_empty(&res.result)
        });
        let last = rows - 1;
        s.bench(&format!("response/lookup_index_last_{label}"), cfg, || {
            lookup::path(&res.result, &[Segment::Index(last), Segment::Key("ID")])
                .unwrap()
                .is_some()
        });
        s.bench(&format!("response/lookup_index_first_{label}"), cfg, || {
            lookup::path(&res.result, &[Segment::Index(0), Segment::Key("ID")])
                .unwrap()
                .is_some()
        });
    }

    // Per-row helpers on single rows of 10, 61 and 200 fields.
    for fields in [10usize, 61, 200] {
        let row: Box<RawValue> = serde_json::from_str(&data::crm_row(42, fields)).unwrap();
        let cfg = Config::default().bytes(row.get().len());
        s.bench(&format!("response/lookup_keys_row{fields}"), cfg, || {
            lookup::keys(&row).unwrap().unwrap().len()
        });
        s.bench(&format!("response/lookup_path_id_row{fields}"), cfg, || {
            lookup::path(&row, &[Segment::Key("ID")]).unwrap().is_some()
        });
        s.bench(
            &format!("response/lookup_path_fold_id_row{fields}"),
            cfg,
            || {
                lookup::path_fold(&row, &[Segment::Key("id")])
                    .unwrap()
                    .is_some()
            },
        );
    }

    // unwrap_key over {items: big, other: big}: copies only one member.
    let (list, _) = data::list_of_size(1 << 20);
    let wrapped: Box<RawValue> =
        serde_json::from_str(&format!("{{\"items\":{list},\"other\":{list}}}")).unwrap();
    s.bench(
        "response/unwrap_key_items_2x1m",
        Config::default().bytes(wrapped.get().len()),
        || bitrix24::unwrap_key(&wrapped, "items").unwrap(),
    );

    // Iterating every row by index: exposes the O(n^2) path(Index(i)) pattern.
    let (list, n) = data::list_of_size(256 << 10);
    let raw: Box<RawValue> = serde_json::from_str(&list).unwrap();
    s.bench(
        &format!("response/lookup_iterate_all_{n}rows_256k"),
        Config::default().items(n),
        || {
            (0..n)
                .filter(|&i| lookup::path(&raw, &[Segment::Index(i)]).unwrap().is_some())
                .count()
        },
    );
}
