//! REST v3 selectors, ordered sorting and single-page requests for CRM and tasks.

use std::collections::HashSet;

use serde::de::DeserializeOwned;
use serde::ser::{Error as _, SerializeMap};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::{CallOptions, Client, Error, Id, Result};

/// A sort direction shared by v1 user search and v3 lists.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Direction {
    /// Ascending.
    Asc,
    /// Descending.
    Desc,
}

/// One sort key in an [`Order`].
#[derive(Clone, Debug)]
pub struct Sort {
    /// REST field path.
    pub field: String,
    /// Direction for this key.
    pub direction: Direction,
}

impl Sort {
    /// Sort by the given field in ascending order.
    pub fn asc(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            direction: Direction::Asc,
        }
    }

    /// Sort by the given field in descending order.
    pub fn desc(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            direction: Direction::Desc,
        }
    }
}

/// Highest priority first. Duplicate keys fail serialization before HTTP.
#[derive(Clone, Debug, Default)]
pub struct Order(pub Vec<Sort>);

impl Order {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for Order {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut seen = HashSet::with_capacity(self.0.len());
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for key in &self.0 {
            if !seen.insert(&key.field) {
                return Err(S::Error::custom("duplicate REST v3 sort field"));
            }
            map.serialize_entry(&key.field, &key.direction)?;
        }
        map.end()
    }
}

/// Select a single page using either `page` or `offset`.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Pagination {
    /// Page number starting at 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u64>,
    /// Maximum number of rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// Number of rows to skip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
}

/// Conditions or nested groups, e.g. `vec![serde_json::json!(["id", ">", 5])]`.
pub type Filter = Vec<Value>;

/// Parameters shared by the v3 `get` methods.
#[derive(Clone, Debug, Serialize)]
pub struct GetParams {
    /// Identifier of the record to retrieve.
    pub id: Id,
    /// Explicit projection, including related fields such as `responsible.name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
}

impl GetParams {
    /// Retrieve a record with the server's default projection.
    pub fn new(id: Id) -> Self {
        Self { id, select: None }
    }
}

/// Parameters shared by the v3 `list` methods.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// Omit for the default projection. An explicit empty vector sends `[]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    /// REST v3 filter conditions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    /// Sort keys in priority order. An empty order is omitted.
    #[serde(skip_serializing_if = "Order::is_empty")]
    pub order: Order,
    /// Page number or offset and optional limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pagination: Option<Pagination>,
}

// Deserialize wrappers directly from the envelope to avoid copying a whole
// page of raw rows into an intermediate JSON object.
#[derive(Deserialize)]
struct Item<T> {
    item: T,
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
struct Created {
    id: Id,
    // A negative status conflicts with the returned ID.
    result: Option<bool>,
}

#[derive(Deserialize)]
struct WriteStatus {
    result: bool,
}

pub(super) fn check_request(client: &Client, method: &'static str, id: Option<Id>) -> Result<()> {
    if !client.is_v3() {
        return Err(Error::V1Unsupported(method));
    }
    if id == Some(Id(0)) {
        return Err(Error::Params("expected a positive ID".into()));
    }
    Ok(())
}

pub(super) async fn call<T: DeserializeOwned>(
    client: &Client,
    method: &'static str,
    params: &impl Serialize,
    options: CallOptions,
    invalid: &'static str,
) -> Result<T> {
    check_request(client, method, None)?;
    let response = client.call_opts(method, params, options).await?;
    if !response.result.get().trim_start().starts_with('{') {
        return Err(Error::Protocol(invalid));
    }
    response.decode().map_err(|_| Error::Protocol(invalid))
}

pub(super) async fn get<T: DeserializeOwned>(
    client: &Client,
    method: &'static str,
    params: &impl Serialize,
) -> Result<T> {
    let response: Item<T> = call(
        client,
        method,
        params,
        CallOptions::idempotent(),
        "expected a valid result.item",
    )
    .await?;
    Ok(response.item)
}

// Only an explicit projection without "id" may omit it. Any returned ID
// must match the positive request ID, even when the field was not selected.
pub(super) async fn get_by_id<T: DeserializeOwned>(
    client: &Client,
    method: &'static str,
    params: &GetParams,
    item_id: fn(&T) -> Option<Id>,
) -> Result<T> {
    check_request(client, method, Some(params.id))?;
    let item = get(client, method, params).await?;
    let invalid = match item_id(&item) {
        Some(id) => id != params.id,
        None => params
            .select
            .as_ref()
            .is_none_or(|fields| fields.iter().any(|field| field == "id")),
    };
    if invalid {
        return Err(Error::Protocol("missing or unexpected result.item.id"));
    }
    Ok(item)
}

pub(super) async fn list<T: DeserializeOwned>(
    client: &Client,
    method: &'static str,
    params: &impl Serialize,
) -> Result<Vec<T>> {
    let response: Items<T> = call(
        client,
        method,
        params,
        CallOptions::idempotent(),
        "expected a valid result.items array",
    )
    .await?;
    Ok(response.items)
}

#[derive(Serialize)]
struct Write<F> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Id>,
    fields: F,
}

pub(super) async fn add_id(
    client: &Client,
    method: &'static str,
    fields: impl Serialize,
) -> Result<Id> {
    const INVALID: &str = "expected a positive result.id";
    let response: Created = call(
        client,
        method,
        &Write { id: None, fields },
        CallOptions::default(),
        INVALID,
    )
    .await?;
    if response.id.get() == 0 || response.result == Some(false) {
        return Err(Error::Protocol(INVALID));
    }
    Ok(response.id)
}

pub(super) async fn add_item<T: DeserializeOwned>(
    client: &Client,
    method: &'static str,
    fields: Map<String, Value>,
) -> Result<T> {
    write_item(client, method, &Write { id: None, fields }).await
}

pub(super) async fn write_item<T: DeserializeOwned>(
    client: &Client,
    method: &'static str,
    params: &impl Serialize,
) -> Result<T> {
    let response: Item<T> = call(
        client,
        method,
        params,
        CallOptions::default(),
        "expected a valid result.item",
    )
    .await?;
    Ok(response.item)
}

pub(super) async fn update(
    client: &Client,
    method: &'static str,
    id: Id,
    fields: impl Serialize,
) -> Result<bool> {
    write_status(
        client,
        method,
        &Write {
            id: Some(id),
            fields,
        },
    )
    .await
}

pub(super) async fn delete(client: &Client, method: &'static str, id: Id) -> Result<bool> {
    check_request(client, method, Some(id))?;
    write_status(client, method, &serde_json::json!({"id": id})).await
}

pub(super) async fn write_status(
    client: &Client,
    method: &'static str,
    params: &impl Serialize,
) -> Result<bool> {
    let response: WriteStatus = call(
        client,
        method,
        params,
        CallOptions::default(),
        "expected a boolean result.result",
    )
    .await?;
    Ok(response.result)
}
