//! Every request type can be built without naming all of its fields, so a new
//! optional field does not break callers.
#![cfg(feature = "typed")]
use bitrix24::typed::{categories, crm, numerators, product_rows, tasks};
use bitrix24::Id;
use serde_json::json;

#[test]
fn constructors_take_required_values_only() {
    assert_eq!(
        json!(categories::Filter::new("SALE")),
        json!({"code":"SALE"})
    );

    let phone = crm::FieldValueInput::new("+10000000000");
    assert_eq!(phone.value, "+10000000000");
    assert!(phone.value_type_id.is_none());

    let relation = crm::types::RelationInput::new(crm::items::EntityTypeId::new(2));
    assert!(relation.is_children_list_enabled.is_none());

    let settings = numerators::SettingsInput::new(numerators::SequenceInput {
        start: Some(5),
        ..Default::default()
    });
    assert_eq!(settings.sequence.start, Some(5));

    let row = product_rows::SetRow::new(product_rows::ProductRowFields::default());
    assert!(row.id.is_none());

    let task = tasks::AddParams::new("Example", Id(1), Id(2));
    assert_eq!(
        (task.title.as_str(), task.creator_id, task.responsible_id),
        ("Example", Id(1), Id(2))
    );
}

#[test]
fn constructors_combine_with_struct_update_syntax() {
    let phone = crm::FieldValueInput {
        value_type_id: Some("WORK".into()),
        ..crm::FieldValueInput::new("+10000000000")
    };
    assert_eq!(phone.value_type_id.as_deref(), Some("WORK"));
    let row = product_rows::SetRow {
        id: Some(Id(3)),
        ..product_rows::SetRow::new(Default::default())
    };
    assert_eq!(row.id, Some(Id(3)));
}

#[test]
fn validation_details_can_be_built_for_application_tests() {
    let mut detail = bitrix24::ValidationError::default();
    detail.field = "title".into();
    let mut api = bitrix24::ApiError::default();
    api.validation = vec![detail];
    assert_eq!(api.validation[0].field, "title");
}

#[cfg(feature = "oauth")]
#[test]
fn event_requests_have_constructors() {
    use bitrix24::typed::events::{BindOptions, Subscription};
    assert_eq!(BindOptions::new(30).min_timeout, 30);
    assert_eq!(
        json!(Subscription::offline("ONCRMDEALADD")),
        json!({"event_type":"offline","event":"ONCRMDEALADD"})
    );
    assert_eq!(
        json!(Subscription::offline_for_connector("ONCRMDEALADD", "sync")),
        json!({"event_type":"offline","event":"ONCRMDEALADD","auth_connector":"sync"})
    );
}

#[cfg(feature = "app")]
#[test]
fn stored_records_accept_struct_update_syntax() {
    let tokens = bitrix24::oauth::TokenSet {
        access_token: "example".into(),
        ..Default::default()
    };
    assert!(tokens.scope.is_empty() && tokens.expires.is_none());
    let installation = bitrix24::app::Installation {
        client_id: "example".into(),
        ..Default::default()
    };
    assert!(installation.application_token.is_empty());
}
