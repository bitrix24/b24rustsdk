//! Find leads by a city mask with `bitrix24` from crates.io.
//!
//!     cargo run --locked -- 'York%' 11 12 13
//!
//! Set `B24_WEBHOOK_URL` to a REST v3 webhook with the `crm` scope:
//! `https://example.bitrix24.com/rest/api/1/TOKEN/`. The numbers are the lead
//! IDs to search in. Only leads the webhook user can read are returned.

use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use bitrix24::{Client, Id};
use serde_json::json;

async fn find_by_city(client: &Client, mask: &str, ids: &[u64]) -> bitrix24::Result<Vec<Id>> {
    let leads = client
        .crm()
        .lead_list(&ListParams {
            select: Some(vec!["id".into()]),
            filter: Some(vec![
                json!(["id", "in", ids]),
                json!(["address.city", "like", mask]),
            ]),
            order: Order(vec![Sort::asc("id")]),
            pagination: Some(Pagination {
                limit: Some(1000),
                ..Default::default()
            }),
        })
        .await?;
    Ok(leads.into_iter().filter_map(|lead| lead.id).collect())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mask = args.next().ok_or("usage: lead-address-search MASK ID...")?;
    let ids = args.map(|id| id.parse()).collect::<Result<Vec<u64>, _>>()?;
    if ids.is_empty() {
        return Err("pass at least one lead ID".into());
    }
    let client = Client::new(&std::env::var("B24_WEBHOOK_URL")?)?;
    for id in find_by_city(&client, &mask, &ids).await? {
        println!("{id}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitrix24::testing::{Portal, Reply, Version::V3};
    use bitrix24::Error;

    #[tokio::test]
    async fn sends_the_mask_to_rest_v3_and_returns_ids() {
        let portal = Portal::start().await;
        let found = Reply::ok(json!({"items":[{"id":11},{"id":"12"}]}));
        portal.enqueue(V3, "crm.lead.list", found).unwrap();
        let client = portal.client(V3).unwrap();
        let ids = find_by_city(&client, "York%", &[11, 12, 13]).await.unwrap();
        assert_eq!(ids, [Id(11), Id(12)]);
        let calls = portal.calls_to(V3, "crm.lead.list");
        assert_eq!(
            calls[0].params,
            json!({
                "select":["id"],
                "filter":[["id","in",[11,12,13]],["address.city","like","York%"]],
                "order":{"id":"ASC"},
                "pagination":{"limit":1000}
            })
        );
        portal.verify().unwrap();
    }

    #[tokio::test]
    async fn returns_the_portal_error_after_one_request() {
        let portal = Portal::start().await;
        let code = "BITRIX_REST_V3_EXCEPTION_INVALIDFILTEREXCEPTION";
        let refusal = Reply::json(400, json!({"error":{"code":code,"message":"filter"}})).unwrap();
        portal.enqueue(V3, "crm.lead.list", refusal).unwrap();
        let client = portal.client(V3).unwrap();
        let err = find_by_city(&client, "", &[11]).await.unwrap_err();
        assert!(matches!(err, Error::Api(e) if e.code == code && e.http_status == 400));
        assert_eq!(portal.calls().len(), 1);
    }
}
