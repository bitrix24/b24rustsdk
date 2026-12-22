#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::selection::{SelectedRequisites, Selection, SelectionFields};
use bitrix24::typed::restv3::GetParams;
use bitrix24::{Client, Error, Id, Result, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V3: &str = "/rest/api/1/test/";
const DEAL: Id = Id(42);
const PAIR: SelectionFields = SelectionFields {
    requisite_id: Id(17),
    bank_requisite_id: Some(Id(6)),
};

fn client(server: &MockServer, base: &str) -> Client {
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        })
        .build()
        .unwrap()
}

#[derive(Clone, Copy)]
enum Party {
    Customer,
    Seller,
}
const PARTIES: [Party; 2] = [Party::Customer, Party::Seller];

impl Party {
    fn name(self, action: &str) -> String {
        let prefix = match self {
            Self::Customer => "clientrequisite",
            Self::Seller => "mycompanyrequisite",
        };
        format!("crm.deal.{prefix}.{action}")
    }

    async fn get(self, api: &Selection<'_>, params: &GetParams) -> Result<SelectedRequisites> {
        match self {
            Self::Customer => api.deal_client_get(params).await,
            Self::Seller => api.deal_company_get(params).await,
        }
    }

    async fn set(
        self,
        api: &Selection<'_>,
        id: Id,
        fields: &SelectionFields,
    ) -> Result<SelectedRequisites> {
        match self {
            Self::Customer => api.deal_client_set(id, fields).await,
            Self::Seller => api.deal_company_set(id, fields).await,
        }
    }

    async fn reply(self, server: &MockServer, action: &str, body: Value, result: Value) {
        Mock::given(method("POST"))
            .and(path(format!("{V3}{}", self.name(action))))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
            .up_to_n_times(1)
            .expect(1)
            .mount(server)
            .await;
    }
}

#[tokio::test]
async fn reads_default_pair_nulls_and_projections_for_each_party() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().selection();
    for party in PARTIES {
        let row =
            json!({"requisiteId":"17","bankRequisiteId":6,"future":{"value":"private-marker"}});
        party
            .reply(&server, "get", json!({"id":42}), json!({"item":row}))
            .await;
        let selected = party.get(&api, &GetParams::new(DEAL)).await.unwrap();
        assert_eq!(selected.requisite_id, Some(Id(17)));
        assert_eq!(selected.bank_requisite_id, Some(Id(6)));
        assert_eq!(
            serde_json::from_str::<Value>(selected.raw.get()).unwrap(),
            row
        );
        assert!(!format!("{selected:?}").contains("private-marker"));

        let empty = json!({"requisiteId":null,"bankRequisiteId":null});
        party
            .reply(&server, "get", json!({"id":42}), json!({"item":empty}))
            .await;
        let selected = party.get(&api, &GetParams::new(DEAL)).await.unwrap();
        assert_eq!(
            (selected.requisite_id, selected.bank_requisite_id),
            (None, None)
        );

        for (field, row, expected) in [
            (
                "bankRequisiteId",
                json!({"bankRequisiteId":"6"}),
                (None, Some(Id(6))),
            ),
            (
                "requisiteId",
                json!({"requisiteId":17}),
                (Some(Id(17)), None),
            ),
            (
                "bankRequisiteId",
                json!({"bankRequisiteId":null}),
                (None, None),
            ),
        ] {
            let params = GetParams {
                id: DEAL,
                select: Some(vec![field.into()]),
            };
            party
                .reply(
                    &server,
                    "get",
                    json!({"id":42,"select":[field]}),
                    json!({"item":row}),
                )
                .await;
            let selected = party.get(&api, &params).await.unwrap();
            assert_eq!(
                (selected.requisite_id, selected.bank_requisite_id),
                expected
            );
            assert_eq!(
                serde_json::from_str::<Value>(selected.raw.get()).unwrap(),
                row
            );
        }
    }
}

#[tokio::test]
async fn writes_replace_the_whole_pair_and_support_both_ways_to_clear_the_bank() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().selection();
    for party in PARTIES {
        for (fields, body, req, bank) in [
            (
                PAIR,
                json!({"requisiteId":17,"bankRequisiteId":6}),
                Some(17),
                Some("6"),
            ),
            (
                SelectionFields::new(Id(17)),
                json!({"requisiteId":17}),
                Some(17),
                None,
            ),
            (
                SelectionFields {
                    bank_requisite_id: Some(Id(0)),
                    ..PAIR
                },
                json!({"requisiteId":17,"bankRequisiteId":0}),
                Some(17),
                None,
            ),
            (
                SelectionFields::new(Id(0)),
                json!({"requisiteId":0}),
                None,
                None,
            ),
            (
                SelectionFields {
                    requisite_id: Id(0),
                    bank_requisite_id: Some(Id(0)),
                },
                json!({"requisiteId":0,"bankRequisiteId":0}),
                None,
                None,
            ),
        ] {
            let row = json!({"requisiteId":req,"bankRequisiteId":bank,"extra":true});
            party
                .reply(
                    &server,
                    "set",
                    json!({"id":42,"fields":body}),
                    json!({"item":row}),
                )
                .await;
            let item = party.set(&api, DEAL, &fields).await.unwrap();
            assert_eq!(item.requisite_id, req.map(Id));
            assert_eq!(item.bank_requisite_id, bank.map(|_| Id(6)));
            assert_eq!(serde_json::from_str::<Value>(item.raw.get()).unwrap(), row);
        }
    }
}

#[tokio::test]
async fn v1_guard_precedes_params_and_invalid_ids_or_fields_never_reach_http() {
    let server = MockServer::start().await;
    let v1 = client(&server, "/rest/1/test/");
    let v3 = client(&server, V3);
    let legacy = v1.crm().selection();
    let api = v3.crm().selection();
    for party in PARTIES {
        let zero = GetParams::new(Id(0));
        let bank_only = SelectionFields {
            requisite_id: Id(0),
            ..PAIR
        };
        for (action, err) in [
            ("get", party.get(&legacy, &zero).await.unwrap_err()),
            (
                "set",
                party.set(&legacy, Id(0), &bank_only).await.unwrap_err(),
            ),
        ] {
            assert!(matches!(err,Error::V1Unsupported(m) if m == party.name(action)));
        }
        assert!(matches!(
            party.get(&api, &zero).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            party.set(&api, Id(0), &PAIR).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            party.set(&api, DEAL, &bank_only).await,
            Err(Error::Params(_))
        ));
        for key in ["id", "myCompanyId", "bankRequisiteID", "*", ""] {
            let params = GetParams {
                id: DEAL,
                select: Some(vec!["requisiteId".into(), key.into()]),
            };
            assert!(matches!(
                party.get(&api, &params).await,
                Err(Error::Params(_))
            ));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn malformed_results_and_missing_selected_keys_are_not_cleared_selections() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().selection();
    for party in PARTIES {
        for result in [
            Value::Null,
            json!({"result":true}),
            json!({"requisiteId":17,"bankRequisiteId":6}),
            json!([{"requisiteId":17,"bankRequisiteId":6}]),
            json!({"item":null}),
            json!({"item":[]}),
            json!({"item":[17,6]}),
            json!({"item":{}}),
            json!({"item":{"requisiteId":null}}),
            json!({"item":{"bankRequisiteId":null}}),
            json!({"item":{"requisiteId":0,"bankRequisiteId":null}}),
            json!({"item":{"requisiteId":17,"bankRequisiteId":"0"}}),
            json!({"item":{"requisiteId":null,"bankRequisiteId":6}}),
            json!({"item":{"requisiteId":-1,"bankRequisiteId":null}}),
            json!({"item":{"requisiteId":17,"bankRequisiteId":false}}),
            json!({"item":{"requisiteId":"invalid","bankRequisiteId":6}}),
        ] {
            party
                .reply(&server, "get", json!({"id":42}), result.clone())
                .await;
            party
                .reply(
                    &server,
                    "set",
                    json!({"id":42,"fields":{"requisiteId":0}}),
                    result,
                )
                .await;
            assert!(matches!(
                party.get(&api, &GetParams::new(DEAL)).await,
                Err(Error::Protocol(_))
            ));
            assert!(matches!(
                party.set(&api, DEAL, &SelectionFields::new(Id(0))).await,
                Err(Error::Protocol(_))
            ));
        }
        let params = GetParams {
            id: DEAL,
            select: Some(vec!["bankRequisiteId".into()]),
        };
        party
            .reply(
                &server,
                "get",
                json!({"id":42,"select":["bankRequisiteId"]}),
                json!({"item":{"requisiteId":17}}),
            )
            .await;
        assert!(matches!(
            party.get(&api, &params).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn set_rejects_an_unexpected_pair_or_a_stale_selection_after_clear() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().selection();
    for party in PARTIES {
        for (fields, row) in [
            (PAIR, json!({"requisiteId":18,"bankRequisiteId":6})),
            (PAIR, json!({"requisiteId":17,"bankRequisiteId":7})),
            (PAIR, json!({"requisiteId":17,"bankRequisiteId":null})),
            (
                SelectionFields::new(Id(17)),
                json!({"requisiteId":17,"bankRequisiteId":6}),
            ),
            (
                SelectionFields::new(Id(0)),
                json!({"requisiteId":17,"bankRequisiteId":null}),
            ),
        ] {
            party
                .reply(
                    &server,
                    "set",
                    json!({"id":42,"fields":fields}),
                    json!({"item":row}),
                )
                .await;
            assert!(matches!(
                party.set(&api, DEAL, &fields).await,
                Err(Error::Protocol(_))
            ));
        }
    }
}

#[tokio::test]
async fn only_reads_retry_after_502_for_both_parties() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().selection();
    for party in PARTIES {
        for (action, attempts) in [("get", 2), ("set", 1)] {
            Mock::given(method("POST"))
                .and(path(format!("{V3}{}", party.name(action))))
                .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
                .expect(attempts)
                .mount(&server)
                .await;
        }
        let get = party.get(&api, &GetParams::new(DEAL)).await.unwrap_err();
        let set = party.set(&api, DEAL, &PAIR).await.unwrap_err();
        for (err, attempts) in [(get, 2), (set, 1)] {
            let failure = err.api().unwrap();
            assert_eq!(failure.http_status, 502);
            assert_eq!(failure.attempt, attempts);
        }
    }
}
