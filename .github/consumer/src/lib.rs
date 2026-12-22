//! A downstream project with its own dependency resolution and test-only portal support.

use bitrix24::{app, oauth, typed::restv3::GetParams, Client, Id, Result, Upload};

pub async fn read(session: oauth::Session, v3: &Client, task_id: Id) -> Result<()> {
    let v1 = Client::from_session(session)?;
    let _ = v1.user().current().await?;
    let _ = v1.user().admin().await?;
    let _ = v1.department().fields().await?;
    let _ = v1
        .items()
        .fields(bitrix24::typed::crm::items::EntityTypeId::CONTACT)
        .await?;
    let _ = v1.crm_types().fields().await?;
    let _ = v1.currencies().fields().await?;
    let _ = v1.currency_localizations().fields().await?;
    let _ = v1.product_rows().fields().await?;
    let _ = v1.requisite_links().fields().await?;
    let _ = v1.requisite_presets().countries().await?;
    let _ = v1.requisite_userfields().list(&Default::default()).await?;
    let _ = v1.preset_fields().fields().await?;
    let _ = v1
        .categories()
        .fields(bitrix24::typed::categories::EntityTypeId::DEAL)
        .await?;
    let _ = v1.templates().list(&Default::default()).await?;
    let _ = v1.numerators().list(&Default::default()).await?;
    let _ = v1.statuses().entity_types().await?;
    let _ = v1.events().get().await?;
    let _ = v3.tasks().get(&GetParams::new(task_id)).await?;
    Ok(())
}

pub async fn write(client: &Client, upload: Upload) -> Result<bitrix24::CallResult> {
    client
        .call_multipart("crm.documentgenerator.template.add", upload)
        .await
}

pub async fn check(
    verifier: &app::Verifier,
    event: app::AppEvent,
    saved: &app::Installation,
) -> Result<app::Verified<app::AppEvent>, app::AppError> {
    verifier.verify_event(event, Some(saved)).await
}

pub async fn load_lead(v3: &Client, id: Id) -> Result<bitrix24::typed::crm::leads::Lead> {
    v3.crm().lead_get(&GetParams::new(id)).await
}

pub async fn task_results(v3: &Client, id: Id) -> Result<Vec<bitrix24::typed::tasks::TaskResult>> {
    v3.tasks().result_list(id, &Default::default()).await
}

pub async fn update_deal(
    v3: &Client,
    id: Id,
    fields: &bitrix24::typed::crm::DealFields,
) -> Result<bool> {
    v3.crm().deal_update(id, fields).await
}

pub async fn shared_clients(session: oauth::Session) -> Result<()> {
    use std::time::Duration;
    let v1 = Client::from_session(session.clone())?;
    let v3 = Client::from_session_v3(session)?.with_call_timeout(Duration::from_secs(3));
    let _ = v1
        .pages("user.get", &())?
        .with_page_timeout(Duration::from_secs(5));
    let _ = v3.crm().deal_list(&Default::default()).await?;
    Ok(())
}

pub async fn company_requisites(v1: &Client, v3: &Client, company_id: Id) -> Result<()> {
    use bitrix24::typed::crm::requisites::{records::ListParams, Owner};
    let _ = v1.requisites().fields().await?;
    let api = v3.crm().requisites(Owner::Company);
    for row in api.list(&ListParams::new(company_id)).await? {
        let id = row
            .id
            .ok_or(bitrix24::Error::Protocol("expected requisite ID"))?;
        let _ = api.bank_list(id, &Default::default()).await?;
        let _ = api.address_list(id, &Default::default()).await?;
    }
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn downstream_portal() -> std::result::Result<(), Box<dyn std::error::Error>> {
    use bitrix24::{
        lookup::{Kind, Segment::Key},
        testing::{Portal, Reply, Version::V1},
        Batch,
    };
    use serde_json::json;
    let portal = Portal::start().await;
    portal.enqueue(V1, "profile", Reply::ok(json!({"ID":"8"})))?;
    let colleagues = "im.department.colleagues.list";
    portal.enqueue(
        V1,
        colleagues,
        Reply::json(200, json!({"result":[8],"next":1}))?,
    )?;
    portal.enqueue(V1, colleagues, Reply::ok(json!([9])))?;
    portal.enqueue(V1, "batch", Reply::ok(json!({"result":{"first":"8"}})))?;
    let client = portal.client(V1)?;
    let profile = client.call("profile", &()).await?;
    assert_eq!(profile.kind(), Kind::Object);
    assert_eq!(profile.keys()?.unwrap(), ["ID"]);
    assert_eq!(profile.path_fold(&[Key("id")])?.unwrap().get(), r#""8""#);
    let mut pages = client.pages_with_cursor(colleagues, &json!({"LIMIT":1}), "OFFSET")?;
    assert_eq!(json!(pages.take_with_page_limit(2, 1).await?), json!([8]));
    assert_eq!(json!(pages.take(1).await?), json!([9]));
    let history = portal.calls_to(V1, colleagues);
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].params, json!({"OFFSET":0,"LIMIT":1}));
    assert_eq!(history[1].params, json!({"OFFSET":1,"LIMIT":1}));
    let mut batch = Batch::new();
    batch.add_as("first", "crm.deal.add", &())?;
    let result = client.call_batch(&batch).await?;
    assert_eq!(result.ids_by_position()[0].unwrap().get(), 8);
    assert_eq!(portal.calls_to(V1, "batch").len(), 1);
    portal.verify()?;
    Ok(())
}

pub async fn inspect_requisites(v3: &Client, deal: Id, inn: &str) -> Result<()> {
    use bitrix24::typed::crm::{registration::InnParams, requisites::Owner};
    let crm = v3.crm();
    let _ = crm.addresses(Owner::Company);
    let _ = crm.lead_addresses();
    let _ = crm
        .requisites(Owner::Company)
        .preset_list(&Default::default())
        .await?;
    let _ = crm.registration().lookup(&InnParams::new(inn)).await?;
    let _ = crm.requisite_directory().list(&Default::default()).await?;
    let _ = crm
        .selection()
        .deal_client_get(&GetParams::new(deal))
        .await?;
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn requisite_list_v1_and_v3() -> std::result::Result<(), Box<dyn std::error::Error>> {
    use bitrix24::{
        testing::{
            Portal, Reply,
            Version::{V1, V3},
        },
        typed::{requisites, restv3},
    };
    use serde_json::json;
    let portal = Portal::start().await;
    let name = "crm.requisite.list";
    portal.enqueue(
        V1,
        name,
        Reply::json(200, json!({"result":[{"ID":"7"}],"total":1}))?,
    )?;
    portal.enqueue(V3, name, Reply::ok(json!({"items":[{"id":8}]})))?;
    let v1 = portal.client(V1)?;
    let v3 = portal.client(V3)?;
    let page = v1
        .requisites()
        .list(&requisites::ListParams {
            select: Some(vec!["ID".into()]),
            start: Some(0),
            ..Default::default()
        })
        .await?;
    let rows = v3
        .crm()
        .requisite_directory()
        .list(&restv3::ListParams {
            select: Some(vec!["id".into()]),
            pagination: Some(restv3::Pagination {
                limit: Some(1),
                offset: Some(0),
                page: None,
            }),
            ..Default::default()
        })
        .await?;
    assert_eq!((page.total, page.requisites[0].id), (Some(1), Some(Id(7))));
    assert_eq!(rows[0].id, Some(Id(8)));
    assert_eq!(portal.calls().len(), 2);
    assert_eq!(
        portal.calls_to(V1, name)[0].params,
        json!({"select":["ID"],"start":0})
    );
    assert_eq!(
        portal.calls_to(V3, name)[0].params,
        json!({"select":["id"],"pagination":{"limit":1,"offset":0}})
    );
    portal.verify()?;
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn bank_and_address_read_across_versions(
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use bitrix24::{
        testing::{
            Portal, Reply,
            Version::{V1, V3},
        },
        typed::{
            addresses::{AddressKey, ListParams, REQUISITE},
            crm::requisites::{
                addresses::{AddressGetParams, AddressId},
                Owner,
            },
        },
    };
    use serde_json::json;
    let portal = Portal::start().await;
    let v1 = portal.client(V1)?;
    let v3 = portal.client(V3)?;
    let api = v3.crm().requisites(Owner::Company);
    portal.enqueue(
        V1,
        "crm.requisite.bankdetail.get",
        Reply::ok(json!({
            "ID":"9", "ENTITY_ID":"42", "ENTITY_TYPE_ID":"8", "RQ_BIK":"0001"
        })),
    )?;
    portal.enqueue(
        V3,
        "crm.company.requisite.bankrequisite.get",
        Reply::ok(json!({
            "item":{"id":9, "requisiteId":42, "bik":"0001"}
        })),
    )?;
    let bank = v1.bank_details().get(Id(9)).await?;
    let account = api.bank_get(&GetParams::new(Id(9))).await?;
    assert_eq!(bank.entity_id, Some(Id(42)));
    assert_eq!(
        (account.id, account.requisite_id),
        (bank.id, bank.entity_id)
    );
    assert_eq!(bank.rq_bik.as_deref(), Some("0001"));
    assert_eq!(account.bik, bank.rq_bik);
    let key = AddressKey::new(Id(6), REQUISITE, Id(42));
    portal.enqueue(
        V1,
        "crm.address.list",
        Reply::ok(json!([{
            "TYPE_ID":"6","ENTITY_TYPE_ID":8,"ENTITY_ID":"42","POSTAL_CODE":"00123"
        }])),
    )?;
    portal.enqueue(
        V3,
        "crm.company.requisite.address.get",
        Reply::ok(json!({
            "item":{"typeId":6,"requisiteId":42,"postalCode":"00123"}
        })),
    )?;
    let page = v1.addresses().list(&ListParams::for_key(key)?).await?;
    let address = &page.addresses[0];
    assert_eq!(address.key(), Some(key));
    let current = api
        .address_get(&AddressGetParams::new(AddressId::new(Id(42), Id(6))))
        .await?;
    assert_eq!(current.postal_code.as_deref(), Some("00123"));
    assert_eq!(current.postal_code, address.postal_code);
    assert_eq!(
        portal.calls_to(V1, "crm.address.list")[0].params,
        json!({"filter":{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42}})
    );
    assert_eq!(
        portal.calls_to(V3, "crm.company.requisite.address.get")[0].params,
        json!({"requisiteId":42,"typeId":6})
    );
    portal.verify()?;
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn address_list_v1_and_v3_keep_separate_schemas(
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use bitrix24::{
        testing::{
            Portal, Reply,
            Version::{V1, V3},
        },
        typed::{addresses, restv3},
    };
    use serde_json::json;

    let portal = Portal::start().await;
    let method = "crm.address.list";
    portal.enqueue(
        V1,
        method,
        Reply::json(
            200,
            json!({"result":[{"POSTAL_CODE":"00123"}],"next":50,"total":51}),
        )?,
    )?;
    portal.enqueue(
        V3,
        method,
        Reply::ok(json!({"items":[{"id":84,"postalCode":"00123"}]})),
    )?;
    let v1 = portal.client(V1)?;
    let v3 = portal.client(V3)?;
    let legacy = addresses::ListParams {
        select: Some(vec!["POSTAL_CODE".into()]),
        start: Some(0),
        ..Default::default()
    };
    let current = restv3::ListParams {
        select: Some(vec!["id".into(), "postalCode".into()]),
        pagination: Some(restv3::Pagination {
            limit: Some(1),
            offset: Some(0),
            page: None,
        }),
        ..Default::default()
    };
    assert!(v1.crm().address_list(&current).await.is_err());
    assert!(v3.addresses().list(&legacy).await.is_err());
    assert!(portal.calls().is_empty());
    let page = v1.addresses().list(&legacy).await?;
    let rows = v3.crm().address_list(&current).await?;
    assert_eq!((page.next, page.total), (Some(50), Some(51)));
    assert_eq!(page.addresses[0].postal_code.as_deref(), Some("00123"));
    assert_eq!(rows[0].id, Some(Id(84)));
    assert_eq!(rows[0].postal_code, page.addresses[0].postal_code);
    assert_eq!(
        portal.calls_to(V1, method)[0].params,
        json!({"select":["POSTAL_CODE"],"start":0})
    );
    assert_eq!(
        portal.calls_to(V3, method)[0].params,
        json!({"select":["id","postalCode"],"pagination":{"limit":1,"offset":0}})
    );
    portal.verify()?;
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn currency_and_product_row_numbers_are_exact_in_a_downstream_crate(
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use bitrix24::{
        testing::{
            Portal, Reply,
            Version::{V1, V3},
        },
        typed::{currencies, currency_localizations},
        Error,
    };
    use serde_json::json;
    let portal = Portal::start().await;
    let v1 = portal.client(V1)?;
    let v3 = portal.client(V3)?;
    assert!(matches!(
        v3.currencies().get("EUR").await,
        Err(Error::V3Unsupported(_))
    ));
    assert!(matches!(
        v3.currency_localizations().get("EUR").await,
        Err(Error::V3Unsupported(_))
    ));
    assert!(matches!(
        v3.product_rows().get(Id(9)).await,
        Err(Error::V3Unsupported(_))
    ));
    assert!(portal.calls().is_empty());
    let value = "1234567890123456.1234567800";
    let settings = json!({"en":{"DECIMALS":"02","FORMAT_STRING":"EUR #"}});
    portal.enqueue(
        V1,
        "crm.currency.get",
        Reply::ok(json!({"CURRENCY":"EUR","AMOUNT":value,"AMOUNT_CNT":1,"LANG":settings})),
    )?;
    portal.enqueue(V1, "crm.currency.localizations.get", Reply::ok(settings))?;
    portal.enqueue(
        V1,
        "crm.item.productrow.get",
        Reply::ok(json!({"productRow":{"id":"9","price":value,"quantity":"0.000010"}})),
    )?;
    let currency = v1.currencies().get("EUR").await?;
    let languages = v1.currency_localizations().get("EUR").await?;
    let row = v1.product_rows().get(Id(9)).await?;
    assert_eq!(currency.amount.as_ref().unwrap().as_str(), value);
    let nested: &currency_localizations::Localization = &currency.lang.as_ref().unwrap().0["en"];
    assert_eq!(nested.decimals, Some(currencies::DecimalPlaces(2)));
    assert_eq!(nested.decimals, languages["en"].decimals);
    assert_eq!(row.price.unwrap().as_str(), value);
    assert_eq!(row.quantity.unwrap().as_str(), "0.000010");
    assert_eq!(
        portal.calls_to(V1, "crm.item.productrow.get")[0].params,
        json!({"id":9})
    );
    portal.verify()?;
    Ok(())
}
