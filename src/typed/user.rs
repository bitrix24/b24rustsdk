//! REST v1 profiles and user search.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value};

use super::restv3::Direction;
use crate::{CallOptions, CallResult, Client, Error, Id, Result};

record! {
    /// Basic account data from `profile`.
    BasicProfile, false, {
        id: Id => "ID",
        admin: bool => "ADMIN",
        name: String => "NAME",
        last_name: String => "LAST_NAME",
        personal_gender: String => "PERSONAL_GENDER",
        time_zone: String => "TIME_ZONE",
        personal_photo: String => "PERSONAL_PHOTO",
    }
}

record! {
    /// A user returned by `user.current`, `user.get` or `user.search`.
    User, false, {
        id: Id => "ID",
        active: bool => "ACTIVE",
        name: String => "NAME",
        last_name: String => "LAST_NAME",
        second_name: String => "SECOND_NAME",
        email: String => "EMAIL",
        work_position: String => "WORK_POSITION",
        personal_photo: String => "PERSONAL_PHOTO",
        department_ids: Vec<Id> => "UF_DEPARTMENT",
        user_type: String => "USER_TYPE",
    }
}

/// Photo size requested in `user.get` or `user.search`.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ImageResize {
    /// Small photo.
    Small,
    /// Medium photo.
    Medium,
    /// Large photo.
    Large,
}

/// Optional settings for a single `user.get` page.
#[derive(Clone, Default, Serialize)]
pub struct GetParams {
    /// Filters with v1 field names and optional operator prefixes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Map<String, Value>>,
    /// Fields and masks to return.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    /// Field to sort by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    /// Direction for the selected sort field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<Direction>,
    /// Request administrator visibility.
    #[serde(rename = "ADMIN_MODE", skip_serializing_if = "Option::is_none")]
    pub admin_mode: Option<bool>,
    /// User photo size.
    #[serde(rename = "IMAGE_RESIZE", skip_serializing_if = "Option::is_none")]
    pub image_resize: Option<ImageResize>,
    /// Offset or -1 to skip the count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
}

/// Account types accepted by the `USER_TYPE` search filter.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum UserType {
    /// Company employee.
    Employee,
    /// Extranet user.
    Extranet,
    /// Email user.
    Email,
}

write_fields! {
    /// Individual search conditions. Use `extra` for inherited `user.get` filters.
    SearchFields {
        name: String => "NAME",
        last_name: String => "LAST_NAME",
        second_name: String => "SECOND_NAME",
        work_position: String => "WORK_POSITION",
        department_name: String => "UF_DEPARTMENT_NAME",
        user_type: UserType => "USER_TYPE",
    }
}

impl Serialize for SearchFields {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self
            .extra
            .keys()
            .any(|key| key.eq_ignore_ascii_case("FIND"))
        {
            return Err(serde::ser::Error::custom("use SearchFilter::Find for FIND"));
        }
        self.view().serialize(serializer)
    }
}

/// Choose free text or individual search fields for `FILTER`.
#[derive(Clone, Serialize)]
#[non_exhaustive]
pub enum SearchFilter {
    /// Search across names, position and department with just `FIND`.
    #[serde(rename = "FIND")]
    Find(String),
    /// Search by individual fields without a `FIND` key.
    #[serde(untagged)]
    Fields(SearchFields),
}

/// One `user.search` page. The search filter is sent as uppercase `FILTER`.
#[derive(Clone, Default, Serialize)]
pub struct SearchParams {
    /// Omit to leave the filter unset.
    #[serde(rename = "FILTER", skip_serializing_if = "Option::is_none")]
    pub filter: Option<SearchFilter>,
    /// Fields and masks to return.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    /// Field to sort by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    /// Direction for the selected sort field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<Direction>,
    /// Request administrator visibility.
    #[serde(rename = "ADMIN_MODE", skip_serializing_if = "Option::is_none")]
    pub admin_mode: Option<bool>,
    /// User photo size, inherited from `user.get`.
    #[serde(rename = "IMAGE_RESIZE", skip_serializing_if = "Option::is_none")]
    pub image_resize: Option<ImageResize>,
    /// Page offset or -1 to skip counting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
}

impl SearchParams {
    /// Search across personal data with `FILTER.FIND`.
    pub fn find(text: impl Into<String>) -> Self {
        Self {
            filter: Some(SearchFilter::Find(text.into())),
            ..Default::default()
        }
    }
}

/// A single page of users with the v1 envelope's paging metadata.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GetResult {
    /// Matching users in server order.
    pub users: Vec<User>,
    /// Next page offset, when provided.
    pub next: Option<u64>,
    /// Total matches, when counted.
    pub total: Option<u64>,
}

/// REST v1 user methods. Obtain with [`Client::user`].
pub struct Users<'a>(pub(super) &'a Client);

impl Users<'_> {
    async fn read(&self, method: &'static str, params: &impl Serialize) -> Result<CallResult> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        self.0
            .call_opts(method, params, CallOptions::idempotent())
            .await
    }

    /// Call `profile`. An inactive account returns an empty array, mapped to `None`.
    pub async fn profile(&self) -> Result<Option<BasicProfile>> {
        let response = self.read("profile", &()).await?;
        if response.result.get().trim_start().starts_with('[') && crate::is_empty(&response.result)
        {
            return Ok(None);
        }
        response.decode().map(Some)
    }

    /// Retrieve the authenticated user with `user.current`.
    pub async fn current(&self) -> Result<User> {
        self.read("user.current", &()).await?.decode()
    }

    /// Request one page with `user.get`.
    pub async fn get(&self, params: &GetParams) -> Result<GetResult> {
        self.page("user.get", params).await
    }

    /// Request one page with `user.search`.
    pub async fn search(&self, params: &SearchParams) -> Result<GetResult> {
        self.page("user.search", params).await
    }

    /// Get field codes and localized labels visible to this scope with `user.fields`.
    pub async fn fields(&self) -> Result<BTreeMap<String, String>> {
        self.read("user.fields", &()).await?.decode()
    }

    /// Check the current user's administrator status with `user.admin`.
    pub async fn admin(&self) -> Result<bool> {
        self.read("user.admin", &()).await?.decode()
    }

    async fn page(&self, method: &'static str, params: &impl Serialize) -> Result<GetResult> {
        let response = self.read(method, params).await?;
        if !response.result.get().trim_start().starts_with('[') {
            return Err(Error::Protocol("expected a user result array"));
        }
        Ok(GetResult {
            users: response.decode()?,
            next: response.next,
            total: response.total,
        })
    }
}
