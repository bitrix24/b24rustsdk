//! REST v1 CRM product rows. Use [Client::product_rows] for the legacy routes.

use std::{
    collections::{HashMap, HashSet},
    fmt,
    str::FromStr,
};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, value::RawValue, Map, Value};

pub use super::crm::items::{Direction, Field, Fields, Order, Sort, YesNo};
pub use super::SortIndex;
use crate::{lookup, response::object, CallOptions, CallResult, Client, Error, Id, Result};

/// A decimal in JSON number syntax, stored without floating-point conversion.
/// Parses numbers and quoted numbers in responses and sends an unquoted number.
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub struct Decimal(Box<RawValue>);

impl Decimal {
    /// Original numeric text, including trailing zeros and any exponent.
    pub fn as_str(&self) -> &str {
        self.0.get()
    }
}

impl FromStr for Decimal {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        // RawValue validates the entire JSON token without rounding it.
        let raw = serde_json::from_str::<Box<RawValue>>(text)
            .ok()
            .filter(|raw| lookup::kind(raw) == lookup::Kind::Number)
            .ok_or_else(|| Error::Params("expected a decimal number".into()))?;
        Ok(Self(raw))
    }
}

impl<'de> Deserialize<'de> for Decimal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(d)?;
        match lookup::kind(&raw) {
            lookup::Kind::Number => Ok(Self(raw)),
            lookup::Kind::String => serde_json::from_str::<String>(raw.get())
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| serde::de::Error::custom("invalid decimal string")),
            _ => Err(serde::de::Error::custom("expected a decimal number")),
        }
    }
}

impl fmt::Debug for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Decimal").finish_non_exhaustive()
    }
}

record! {
    /// A saved product row. The row ID is distinct from the catalog product ID.
    ProductRow, false, {
        id: Id => "id",
        owner_id: Id => "ownerId",
        owner_type: String => "ownerType",
        product_id: Id => "productId",
        product_name: String => "productName",
        price: Decimal => "price",
        price_account: Decimal => "priceAccount",
        price_exclusive: Decimal => "priceExclusive",
        price_netto: Decimal => "priceNetto",
        price_brutto: Decimal => "priceBrutto",
        quantity: Decimal => "quantity",
        discount_type_id: Id => "discountTypeId",
        discount_rate: Decimal => "discountRate",
        discount_sum: Decimal => "discountSum",
        tax_rate: Decimal => "taxRate",
        tax_included: YesNo => "taxIncluded",
        tax_name: String => "taxName",
        customized: YesNo => "customized",
        measure_code: Id => "measureCode",
        measure_name: String => "measureName",
        sort: SortIndex => "sort",
        xml_id: String => "xmlId",
        row_type: Id => "type",
        store_id: Id => "storeId",
    }
}

/// The CRM item that owns a set of product rows.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    /// Short CRM type code, e.g. `D`, `SI` or `T80`.
    pub owner_type: String,
    /// ID of the item within its type.
    pub owner_id: Id,
}

impl Owner {
    /// Identify the owner by its short type code and positive item ID.
    pub fn new(owner_type: impl Into<String>, owner_id: Id) -> Self {
        Self {
            owner_type: owner_type.into(),
            owner_id,
        }
    }

    fn check(&self) -> Result<()> {
        if self.owner_id == Id(0) || self.owner_type.trim().is_empty() {
            return Err(Error::Params("invalid product row owner".into()));
        }
        Ok(())
    }
}

/// One page of an owner's rows. The SDK supplies both required equality filters.
#[derive(Clone)]
pub struct ListParams {
    /// Source of `=ownerType` and `=ownerId`.
    pub owner: Owner,
    /// Additional conditions on `id` and `productId`. Only `@id` takes an array.
    pub filter: Map<String, Value>,
    /// Sort by `sort` and/or `id`, highest priority first.
    pub order: Order,
    /// Offset from `next`, or -1 to skip the count.
    pub start: Option<i64>,
}

// Parse equality constraints once, before sending. Compare numeric identities
// even when the filter and the portal use different spellings of the same ID.
#[derive(Default)]
struct ExpectedIds {
    row: Option<Id>,
    product: Option<Id>,
    rows: Option<HashSet<Id>>,
}

impl ExpectedIds {
    fn parse(filter: &Map<String, Value>) -> Result<Self> {
        let invalid = || Error::Params("invalid product row filter".into());
        let mut expected = Self::default();
        for (key, value) in filter {
            if key == "@id" {
                expected.rows = Some(HashSet::<Id>::deserialize(value).map_err(|_| invalid())?);
                continue;
            }
            let id = Id::deserialize(value).map_err(|_| invalid())?;
            let (op, exact) = if let Some(op) = key.strip_suffix("productId") {
                (op, &mut expected.product)
            } else if let Some(op) = key.strip_suffix("id") {
                (op, &mut expected.row)
            } else {
                return Err(invalid());
            };
            match op {
                "" | "=" => {
                    if exact.replace(id).is_some_and(|other| other != id) {
                        return Err(Error::Params("conflicting product row filters".into()));
                    }
                }
                "!=" | ">" | ">=" | "<" | "<=" => {}
                _ => return Err(invalid()),
            }
        }
        Ok(expected)
    }

    fn check(&self, row: &ProductRow) -> Result<()> {
        if self.row.is_some_and(|id| row.id != Some(id))
            || self
                .product
                .zip(row.product_id)
                .is_some_and(|(id, actual)| id != actual)
            || self
                .rows
                .as_ref()
                .is_some_and(|ids| row.id.is_none_or(|id| !ids.contains(&id)))
        {
            return Err(Error::Protocol("product row conflicts with list filter"));
        }
        Ok(())
    }
}

impl ListParams {
    /// Request the first page in the default order.
    pub fn new(owner: Owner) -> Self {
        Self {
            owner,
            filter: Map::new(),
            order: Order::default(),
            start: None,
        }
    }

    fn request(&self) -> Result<(Value, ExpectedIds)> {
        self.owner.check()?;
        // The portal silently ignores unsupported filters and sort keys.
        let expected = ExpectedIds::parse(&self.filter)?;
        let mut params = json!({"filter": self.filter});
        params["filter"]["=ownerType"] = json!(self.owner.owner_type);
        params["filter"]["=ownerId"] = json!(self.owner.owner_id);
        if !self.order.0.is_empty() {
            let mut order = Map::new();
            for key in &self.order.0 {
                let direction = match key.direction {
                    Direction::Asc => "asc",
                    Direction::Desc => "desc",
                };
                if !matches!(key.field.as_str(), "sort" | "id")
                    || order.insert(key.field.clone(), json!(direction)).is_some()
                {
                    return Err(Error::Params(
                        "invalid or duplicate product row sort key".into(),
                    ));
                }
            }
            params["order"] = Value::Object(order);
        }
        if let Some(start) = self.start {
            if start < -1 {
                return Err(Error::Params("invalid product row offset".into()));
            }
            params["start"] = json!(start);
        }
        Ok((params, expected))
    }
}

/// One page with metadata from the top-level REST envelope.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Matching rows in server order.
    pub product_rows: Vec<ProductRow>,
    /// Offset of the next page, when supplied.
    pub next: Option<u64>,
    /// Total matches, when counted.
    pub total: Option<u64>,
}

/// Writable fields shared by creation, partial updates and replacements.
/// Omitted values are never sent. Use decimal text such as `"12.30".parse()?`
/// for prices, quantities, discounts and tax rates.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductRowFields {
    /// Catalog product ID. A free-form row can use just a name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_id: Option<Id>,
    /// Name of the product on this row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
    /// Unit price including discounts and taxes, in the owner's currency.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<Decimal>,
    /// Number of units, including fractional quantities.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantity: Option<Decimal>,
    /// Absolute discount (1) or percentage (2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount_type_id: Option<u8>,
    /// Discount percentage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount_rate: Option<Decimal>,
    /// Absolute discount amount.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount_sum: Option<Decimal>,
    /// Tax percentage. Use `Some(None)` to send null (no tax), distinct from zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_rate: Option<Option<Decimal>>,
    /// Whether the price includes tax.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_included: Option<YesNo>,
    /// Tax label, independent of the numeric rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_name: Option<String>,
    /// Unit of measurement code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measure_code: Option<Id>,
    /// Sort index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
}

impl ProductRowFields {
    fn check(&self, creating: bool) -> Result<()> {
        if creating
            && self.product_id.is_none_or(|id| id == Id(0))
            && self
                .product_name
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::Params("expected a product ID or name".into()));
        }
        if !matches!(self.discount_type_id, None | Some(1 | 2)) {
            return Err(Error::Params("invalid product row discount type".into()));
        }
        Ok(())
    }
}

/// A row in a full replacement. Only `set` takes a row ID inside the array.
#[derive(Clone, Serialize)]
pub struct SetRow {
    /// Request preservation of an existing row's ID. Omit for a new row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Id>,
    /// Values to save, at the same level as the optional ID.
    #[serde(flatten)]
    pub fields: ProductRowFields,
}

impl SetRow {
    /// A new row. Set `id` to preserve an existing one.
    pub fn new(fields: ProductRowFields) -> Self {
        Self { id: None, fields }
    }
}

// Read the named member without losing duplicate keys or rounding decimals.
fn member<'a>(response: &'a CallResult, key: &str, owner: Option<&Owner>) -> Result<&'a RawValue> {
    let mut issue = None;
    let mut members = object(&response.result, &mut issue)
        .ok_or(Error::Protocol("expected a product row result object"))?;
    if let Some(reason) = issue {
        return Err(Error::Protocol(reason));
    }
    let value = members
        .remove(key)
        .flatten()
        .ok_or(Error::Protocol("missing product row result member"))?;
    // Validate an owner echoed beside the payload even if all rows omit it.
    if owner.is_some_and(|owner| {
        members
            .get("ownerId")
            .copied()
            .flatten()
            .is_some_and(|raw| serde_json::from_str::<Id>(raw.get()).ok() != Some(owner.owner_id))
            || members
                .get("ownerType")
                .copied()
                .flatten()
                .is_some_and(|raw| {
                    serde_json::from_str::<String>(raw.get()).ok().as_ref()
                        != Some(&owner.owner_type)
                })
    }) {
        return Err(Error::Protocol("unexpected product row result owner"));
    }
    if members.keys().any(|name| reserved(name) || name == "id") {
        return Err(Error::Protocol("conflicting product row result members"));
    }
    Ok(value)
}

// A second envelope, error or alternate identity must not look like a saved row.
fn reserved(key: &str) -> bool {
    matches!(
        key,
        "productRow"
            | "productRows"
            | "fields"
            | "result"
            | "error"
            | "error_description"
            | "ID"
            | "OWNER_ID"
            | "OWNER_TYPE"
    )
}

impl ProductRow {
    fn check_product(&self, expected: Option<Id>) -> Result<()> {
        if self
            .product_id
            .zip(expected)
            .is_some_and(|(actual, wanted)| actual != wanted)
        {
            return Err(Error::Protocol("unexpected product ID on saved row"));
        }
        Ok(())
    }

    fn check(&self, owner: Option<&Owner>) -> Result<Id> {
        let id = self
            .id
            .filter(|id| id.get() > 0)
            .ok_or(Error::Protocol("missing or invalid product row ID"))?;
        if lookup::any_key(&self.raw, reserved)? == Some(true) {
            return Err(Error::Protocol("conflicting product row members"));
        }
        if self.owner_id == Some(Id(0))
            || self
                .owner_type
                .as_deref()
                .is_some_and(|s| s.trim().is_empty())
            || owner.is_some_and(|owner| {
                self.owner_id.is_some_and(|id| id != owner.owner_id)
                    || self
                        .owner_type
                        .as_ref()
                        .is_some_and(|code| code != &owner.owner_type)
            })
        {
            return Err(Error::Protocol("unexpected product row owner"));
        }
        Ok(id)
    }
}

fn single(
    response: &CallResult,
    expected: Option<Id>,
    owner: Option<&Owner>,
) -> Result<ProductRow> {
    let row: ProductRow = serde_json::from_str(member(response, "productRow", owner)?.get())
        .map_err(|_| Error::Protocol("invalid result.productRow"))?;
    let id = row.check(owner)?;
    if expected.is_some_and(|expected| id != expected) {
        return Err(Error::Protocol("unexpected product row ID"));
    }
    Ok(row)
}

fn rows(response: &CallResult, owner: &Owner) -> Result<Vec<ProductRow>> {
    let rows: Vec<ProductRow> =
        serde_json::from_str(member(response, "productRows", Some(owner))?.get())
            .map_err(|_| Error::Protocol("invalid result.productRows"))?;
    let mut ids = HashSet::new();
    for row in &rows {
        if !ids.insert(row.check(Some(owner))?) {
            return Err(Error::Protocol("duplicate product row ID"));
        }
    }
    Ok(rows)
}

// Unlike list, set and getAvailableForPayment must return the entire collection.
fn complete_rows(response: &CallResult, owner: &Owner) -> Result<Vec<ProductRow>> {
    let saved = rows(response, owner)?;
    if response.next.is_some()
        || response
            .total
            .is_some_and(|total| total != saved.len() as u64)
    {
        return Err(Error::Protocol("incomplete product row collection"));
    }
    Ok(saved)
}

fn check_replacement(requested: &[SetRow], saved: &[ProductRow]) -> Result<()> {
    if saved.len() != requested.len() {
        return Err(Error::Protocol("unexpected number of saved product rows"));
    }

    // Pin retained row IDs first, even when the response omits their productId.
    // A stale row ID can be replaced, so compare the rest as a multiset.
    let mut by_id: HashMap<_, _> = saved
        .iter()
        .filter_map(|row| row.id.map(|id| (id, row)))
        .collect();
    let mut needed = HashMap::<Id, usize>::new();
    for input in requested {
        // Omission means a standalone position in a replacement, unlike a patch.
        let product = input.fields.product_id.unwrap_or(Id(0));
        if let Some(row) = input.id.and_then(|id| by_id.remove(&id)) {
            row.check_product(Some(product))?;
        } else {
            *needed.entry(product).or_default() += 1;
        }
    }

    // Each missing productId can stand in for only one unmatched input.
    let mut omitted = 0;
    for row in by_id.into_values() {
        if let Some(product) = row.product_id {
            if let Some(count) = needed.get_mut(&product) {
                *count = count.saturating_sub(1);
            }
        } else {
            omitted += 1;
        }
    }
    if needed.values().sum::<usize>() > omitted {
        return Err(Error::Protocol("unexpected products in saved rows"));
    }
    Ok(())
}

/// REST v1 CRM product row methods. Obtain with [Client::product_rows].
pub struct ProductRows<'a>(&'a Client);

impl Client {
    /// Borrow this client for the REST v1 product row methods.
    pub fn product_rows(&self) -> ProductRows<'_> {
        ProductRows(self)
    }
}

impl ProductRows<'_> {
    fn v1(&self, method: &'static str, id: Option<Id>) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        if id == Some(Id(0)) {
            return Err(Error::Params("expected a positive product row ID".into()));
        }
        Ok(self.0)
    }

    /// Retrieve field descriptions keyed by REST field name.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.item.productrow.fields";
        let response = self
            .v1(METHOD, None)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let raw = member(&response, "fields", None)?;
        // Detect repeated names before deserializing into a map.
        lookup::keys(raw)?.ok_or(Error::Protocol("expected a product row field map"))?;
        let fields: Fields = serde_json::from_str(raw.get())
            .map_err(|_| Error::Protocol("invalid product row field map"))?;
        if fields.iter().any(|(key, field)| {
            key.trim().is_empty()
                || field
                    .field_type
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty())
        }) {
            return Err(Error::Protocol("invalid product row field description"));
        }
        Ok(fields)
    }

    /// Retrieve one product row by its own ID.
    pub async fn get(&self, id: Id) -> Result<ProductRow> {
        const METHOD: &str = "crm.item.productrow.get";
        let response = self
            .v1(METHOD, Some(id))?
            .call_opts(METHOD, &json!({"id": id}), CallOptions::idempotent())
            .await?;
        single(&response, Some(id), None)
    }

    /// Fetch one page of rows for a CRM item.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.item.productrow.list";
        let client = self.v1(METHOD, None)?;
        let (request, expected) = params.request()?;
        let response = client
            .call_opts(METHOD, &request, CallOptions::idempotent())
            .await?;
        let product_rows = rows(&response, &params.owner)?;
        for row in &product_rows {
            expected.check(row)?;
        }
        Ok(ListResult {
            product_rows,
            next: response.next,
            total: response.total,
        })
    }

    /// Add one catalog or free-form product without replacing other rows.
    pub async fn add(&self, owner: &Owner, fields: &ProductRowFields) -> Result<ProductRow> {
        const METHOD: &str = "crm.item.productrow.add";
        #[derive(Serialize)]
        struct Add<'a> {
            fields: NewRow<'a>,
        }
        #[derive(Serialize)]
        struct NewRow<'a> {
            #[serde(flatten)]
            owner: &'a Owner,
            #[serde(flatten)]
            values: &'a ProductRowFields,
        }

        let client = self.v1(METHOD, None)?;
        owner.check()?;
        fields.check(true)?;
        let params = Add {
            fields: NewRow {
                owner,
                values: fields,
            },
        };
        let response = client.call(METHOD, &params).await?;
        let row = single(&response, None, Some(owner))?;
        row.check_product(Some(fields.product_id.unwrap_or(Id(0))))?;
        Ok(row)
    }

    /// Apply a partial update. Only an empty patch returns `Ok(None)` (no change).
    pub async fn update(&self, id: Id, fields: &ProductRowFields) -> Result<Option<ProductRow>> {
        const METHOD: &str = "crm.item.productrow.update";
        #[derive(Serialize)]
        struct Update {
            id: Id,
            fields: Box<RawValue>,
        }

        let client = self.v1(METHOD, Some(id))?;
        fields.check(false)?;
        // Only an empty fields object has a documented null result.
        let params = Update {
            id,
            fields: serde_json::value::to_raw_value(fields)
                .map_err(|_| Error::Params("invalid product row fields".into()))?,
        };
        let empty = params.fields.get() == "{}";
        let response = client.call(METHOD, &params).await?;
        if empty {
            response
                .decode::<()>()
                .map_err(|_| Error::Protocol("expected null for an empty product row update"))?;
            return Ok(None);
        }
        let row = single(&response, Some(id), None)?;
        row.check_product(fields.product_id)?;
        Ok(Some(row))
    }

    /// Delete a row. Only an explicit JSON null confirms deletion.
    pub async fn delete(&self, id: Id) -> Result<()> {
        const METHOD: &str = "crm.item.productrow.delete";
        self.v1(METHOD, Some(id))?
            .call(METHOD, &json!({"id": id}))
            .await?
            .decode()
            .map_err(|_| Error::Protocol("expected null after product row deletion"))
    }

    /// Replace **all** rows of this item. An empty slice removes all its rows.
    /// A stale or unrelated row ID can result in a new ID assigned by the portal.
    pub async fn set(&self, owner: &Owner, product_rows: &[SetRow]) -> Result<Vec<ProductRow>> {
        const METHOD: &str = "crm.item.productrow.set";
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Set<'a> {
            #[serde(flatten)]
            owner: &'a Owner,
            product_rows: &'a [SetRow],
        }

        let client = self.v1(METHOD, None)?;
        owner.check()?;
        let mut ids = HashSet::new();
        for row in product_rows {
            if row.id.is_some_and(|id| id == Id(0) || !ids.insert(id)) {
                return Err(Error::Params(
                    "invalid or duplicate replacement row ID".into(),
                ));
            }
            row.fields.check(true)?;
        }
        let response = client
            .call(
                METHOD,
                &Set {
                    owner,
                    product_rows,
                },
            )
            .await?;
        let saved = complete_rows(&response, owner)?;
        check_replacement(product_rows, &saved)?;
        Ok(saved)
    }

    /// Get all rows with quantities still available for payment, without pagination.
    pub async fn get_available_for_payment(&self, owner: &Owner) -> Result<Vec<ProductRow>> {
        const METHOD: &str = "crm.item.productrow.getAvailableForPayment";
        let client = self.v1(METHOD, None)?;
        owner.check()?;
        let response = client
            .call_opts(METHOD, owner, CallOptions::idempotent())
            .await?;
        complete_rows(&response, owner)
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-product-rows.md")]
struct ProductRowsGuide;

/// Timing probe, ignored by default. Run with
/// `cargo test --release --all-features --lib product_rows::perf -- --ignored --nocapture`.
#[cfg(test)]
mod perf {
    use super::*;
    use std::time::{Duration, Instant};

    fn page(n: usize) -> String {
        let rows: Vec<String> = (1..=n)
            .map(|i| {
                format!(
                    r#"{{"id":{i},"ownerId":7,"ownerType":"D","productId":{i},"productName":"Product {i}","price":"100.00","priceAccount":"100.00","priceExclusive":"100.00","priceNetto":"100.00","priceBrutto":"100.00","quantity":"1.000","discountTypeId":2,"discountRate":"0.00","discountSum":"0.00","taxRate":null,"taxIncluded":"N","taxName":"","customized":"Y","measureCode":796,"measureName":"pcs","sort":{i}0,"xmlId":"x{i}","type":1,"storeId":null,"reserveId":null,"dateReserveEnd":null,"reserveQuantity":null}}"#
                )
            })
            .collect();
        format!("[{}]", rows.join(","))
    }

    fn median(mut v: Vec<Duration>) -> Duration {
        v.sort();
        v[v.len() / 2]
    }

    #[test]
    #[ignore = "timing probe"]
    fn perf_product_rows() {
        let text = page(1000);
        let owner = Owner {
            owner_type: "D".into(),
            owner_id: Id(7),
        };
        let (mut decode, mut check) = (vec![], vec![]);
        for _ in 0..31 {
            let start = Instant::now();
            let rows: Vec<ProductRow> = serde_json::from_str(&text).unwrap();
            decode.push(start.elapsed());
            let start = Instant::now();
            for row in &rows {
                row.check(Some(&owner)).unwrap();
            }
            check.push(start.elapsed());
        }
        println!(
            "PERF product_rows decode1000={:?} check1000={:?}",
            median(decode),
            median(check)
        );
    }
}
