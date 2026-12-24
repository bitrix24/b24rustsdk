//! REST v1 company structure. Use [`Client::department`] to access these methods.

use std::collections::BTreeMap;

use serde::Serialize;

use super::restv3::Direction;
use crate::{CallOptions, CallResult, Client, Error, Id, Result};

record! {
    /// A department from `department.get`. A missing parent is normal for the
    /// root. An unassigned head may be absent or explicitly set to `Id(0)`.
    Department, false, {
        id: Id => "ID",
        name: String => "NAME",
        sort: i64 => "SORT",
        parent_id: Id => "PARENT",
        head_id: Id => "UF_HEAD",
    }
}

/// Values of the lowercase `sort` parameter in `department.get`.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[non_exhaustive]
pub enum SortField {
    /// Department identifier.
    Id,
    /// Department name.
    Name,
    /// Numeric sort index.
    Sort,
    /// Parent department identifier.
    Parent,
    /// Department head's user identifier.
    UfHead,
}

/// One page of active departments. Filters are top-level uppercase parameters.
#[derive(Clone, Default, Serialize)]
pub struct GetParams {
    /// Match a department by ID.
    #[serde(rename = "ID", skip_serializing_if = "Option::is_none")]
    pub id: Option<Id>,
    /// Match the full department name.
    #[serde(rename = "NAME", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The portal accepts the `SORT` filter but does not apply it.
    #[serde(rename = "SORT", skip_serializing_if = "Option::is_none")]
    pub sort_filter: Option<i64>,
    /// Direct children of this department. Use `Id(0)` to find the root.
    #[serde(rename = "PARENT", skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Id>,
    /// Match the head's user ID.
    #[serde(rename = "UF_HEAD", skip_serializing_if = "Option::is_none")]
    pub head_id: Option<Id>,
    /// Field to sort by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<SortField>,
    /// Sort direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<Direction>,
    /// Page offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
}

/// A single `department.get` page with the v1 envelope's paging metadata.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GetResult {
    /// Matching departments in server order.
    pub departments: Vec<Department>,
    /// Next page offset, when provided.
    pub next: Option<u64>,
    /// Total matches, when counted.
    pub total: Option<u64>,
}

/// Required and optional parameters of `department.add`.
#[derive(Clone, Serialize)]
pub struct AddParams {
    /// New department name.
    #[serde(rename = "NAME")]
    pub name: String,
    /// Existing parent department.
    #[serde(rename = "PARENT")]
    pub parent_id: Id,
    /// Numeric sort index.
    #[serde(rename = "SORT", skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// User to appoint as head.
    #[serde(rename = "UF_HEAD", skip_serializing_if = "Option::is_none")]
    pub head_id: Option<Id>,
}

impl AddParams {
    /// Create a request with just the required name and parent.
    pub fn new(name: impl Into<String>, parent_id: Id) -> Self {
        Self {
            name: name.into(),
            parent_id,
            sort: None,
            head_id: None,
        }
    }
}

/// Changes for `department.update`. Omitted fields stay unchanged.
#[derive(Clone, Default, Serialize)]
pub struct UpdateParams {
    /// New department name.
    #[serde(rename = "NAME", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Move to another department.
    #[serde(rename = "PARENT", skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Id>,
    /// New sort index.
    #[serde(rename = "SORT", skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// New head's user ID. Pass `Some(Id(0))` to remove the current head.
    #[serde(rename = "UF_HEAD", skip_serializing_if = "Option::is_none")]
    pub head_id: Option<Id>,
}

/// REST v1 department methods. Obtain with [`Client::department`].
pub struct Departments<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 department calls.
    pub fn department(&self) -> Departments<'_> {
        Departments(self)
    }
}

impl Departments<'_> {
    async fn call(
        &self,
        method: &'static str,
        params: &impl Serialize,
        options: CallOptions,
    ) -> Result<CallResult> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        self.0.call_opts(method, params, options).await
    }

    /// Request one page with `department.get`.
    pub async fn get(&self, params: &GetParams) -> Result<GetResult> {
        let response = self
            .call("department.get", params, CallOptions::idempotent())
            .await?;
        if !response.result.get().trim_start().starts_with('[') {
            return Err(Error::Protocol("expected a department.get result array"));
        }
        Ok(GetResult {
            departments: response.decode()?,
            next: response.next,
            total: response.total,
        })
    }

    /// Get field codes and localized labels with `department.fields`.
    pub async fn fields(&self) -> Result<BTreeMap<String, String>> {
        self.call("department.fields", &(), CallOptions::idempotent())
            .await?
            .decode()
    }

    /// Create a department with `department.add` and return its positive ID.
    pub async fn add(&self, params: &AddParams) -> Result<Id> {
        let id: Id = self
            .call("department.add", params, CallOptions::default())
            .await?
            .decode()?;
        if id.get() == 0 {
            return Err(Error::Protocol("expected a positive department ID"));
        }
        Ok(id)
    }

    /// Apply `department.update` and return the server's boolean flag.
    pub async fn update(&self, id: Id, params: &UpdateParams) -> Result<bool> {
        #[derive(Serialize)]
        struct Update<'a> {
            #[serde(rename = "ID")]
            id: Id,
            #[serde(flatten)]
            changes: &'a UpdateParams,
        }

        self.call(
            "department.update",
            &Update {
                id,
                changes: params,
            },
            CallOptions::default(),
        )
        .await?
        .decode()
    }

    /// Delete a department with `department.delete` and return the server's boolean flag.
    pub async fn delete(&self, id: Id) -> Result<bool> {
        self.call(
            "department.delete",
            &serde_json::json!({"ID": id}),
            CallOptions::default(),
        )
        .await?
        .decode()
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-directory.md")]
struct DirectoryGuide;
