//! Deterministic synthetic payloads shaped like Bitrix24 CRM data.

use serde_json::{json, Map, Value};
use std::fmt::Write as _;

/// One CRM-style row: `ID` first, typical system fields, then `UF_CRM_*`
/// strings up to `fields` members in total.
pub fn crm_row(id: u64, fields: usize) -> String {
    let mut s = String::with_capacity(fields * 40);
    write!(s, "{{\"ID\":\"{id}\"").unwrap();
    let fixed: [(&str, String); 10] = [
        ("TITLE", format!("Сделка №{id} \\\"Опт\\\"")),
        ("TYPE_ID", "SALE".into()),
        ("STAGE_ID", "C1:NEW".into()),
        ("CURRENCY_ID", "RUB".into()),
        ("OPPORTUNITY", format!("{}.00", id * 37 % 100_000)),
        ("COMPANY_ID", (id % 977).to_string()),
        ("CONTACT_ID", (id % 1931).to_string()),
        ("ASSIGNED_BY_ID", (id % 53 + 1).to_string()),
        ("DATE_CREATE", "2026-11-23T10:15:00+03:00".into()),
        (
            "COMMENTS",
            "Line one\\nLine two, 50% off + free shipping".into(),
        ),
    ];
    for (k, v) in fixed.iter().take(fields.saturating_sub(1)) {
        write!(s, ",\"{k}\":\"{v}\"").unwrap();
    }
    for i in fixed.len() + 1..fields {
        write!(s, ",\"UF_CRM_{i:04}\":\"value {i} of row {id}\"").unwrap();
    }
    s.push('}');
    s
}

/// JSON array of `n` rows with ids `first..first+n`.
pub fn rows(first: u64, n: usize, fields: usize) -> String {
    let mut s = String::from("[");
    for i in 0..n {
        if i != 0 {
            s.push(',');
        }
        s.push_str(&crm_row(first + i as u64, fields));
    }
    s.push(']');
    s
}

/// A list result of at least `bytes` bytes made of 61-field rows.
pub fn list_of_size(bytes: usize) -> (String, usize) {
    let row_len = crm_row(1, 61).len() + 1;
    let n = bytes.div_ceil(row_len).max(1);
    (rows(1, n, 61), n)
}

/// `crm.deal.add` params: 30 scalar fields plus PHONE/EMAIL multifields.
pub fn deal_add(i: usize) -> Value {
    let mut fields = Map::new();
    fields.insert("TITLE".into(), json!(format!("Deal {i} «опт» & co")));
    fields.insert("OPPORTUNITY".into(), json!(1000.5 + i as f64));
    fields.insert("CURRENCY_ID".into(), json!("RUB"));
    fields.insert("OPENED".into(), json!(true));
    fields.insert("ASSIGNED_BY_ID".into(), json!(i % 50 + 1));
    for k in 5..30 {
        fields.insert(format!("UF_CRM_{k}"), json!(format!("value {k}+{i}%")));
    }
    let multi = |kind: &str| -> Value {
        (0..3)
            .map(|n| json!({"VALUE": format!("{kind}{n}-{i}@example.com"), "VALUE_TYPE": "WORK"}))
            .collect()
    };
    fields.insert("PHONE".into(), multi("+7"));
    fields.insert("EMAIL".into(), multi("user"));
    json!({"fields": fields, "params": {"REGISTER_SONET_EVENT": "N"}})
}

/// Deeply nested params: filter/select/order, a 6-level object and a
/// 200-element array of strings needing escaping.
pub fn deep_params(i: usize) -> Value {
    let mut nested = json!({"leaf": format!("v{i} + 100% «x»"), "n": i});
    for level in (0..6).rev() {
        nested = json!({format!("level{level}"): nested, "k": level});
    }
    let list: Vec<Value> = (0..200)
        .map(|n| json!(format!("item {n}+{i}% Привет $x")))
        .collect();
    json!({
        "filter": {">=DATE_CREATE": "2026-01-01", "=STAGE_ID": ["NEW", "WON", "LOSE"], "%TITLE": "оп+т"},
        "select": ["ID", "TITLE", "STAGE_ID", "UF_*"],
        "order": {"ID": "ASC"},
        "nested": nested,
        "list": list,
    })
}

/// `crm.item.add`-style params of roughly `bytes` bytes, with one large
/// base64-like user field.
pub fn large_add(bytes: usize) -> Value {
    let blob: String = (0..bytes)
        .map(|i| {
            let c = (i * 7 + 13) % 64;
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[c] as char
        })
        .collect();
    json!({"entityTypeId": 2, "fields": {"title": "Large", "ufCrmFile": ["doc.pdf", blob]}})
}

/// Typical small params (about 1 KB once serialized).
pub fn typical_params() -> Value {
    let mut fields = Map::new();
    for k in 0..25 {
        fields.insert(format!("UF_CRM_{k:02}"), json!(format!("value {k}")));
    }
    json!({"id": 1, "fields": fields})
}
