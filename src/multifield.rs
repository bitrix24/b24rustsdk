use serde::Serialize;

use crate::Id;

/// A single CRM contact detail in a field such as `PHONE` or `EMAIL`.
///
/// Send the rows to change in an array. The portal keeps unmentioned rows.
/// Use the ID of the individual row returned by the portal for updates and
/// deletions. The contact's own ID addresses a different object.
///
/// ```
/// use bitrix24::{Id, Multifield};
/// use serde_json::json;
///
/// let fields = json!({
///     "PHONE": [Multifield::set(Id(7), "+1 555 0100"), Multifield::delete(Id(8))],
///     "EMAIL": [Multifield::add("dev@example.test", "WORK")],
/// });
/// assert_eq!(fields["PHONE"][1], json!({"ID": 8, "DELETE": "Y"}));
/// ```
#[derive(Clone, Serialize)]
pub struct Multifield(Row);

#[derive(Clone, Serialize)]
#[serde(untagged, rename_all_fields = "SCREAMING_SNAKE_CASE")]
enum Row {
    Add {
        value: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        value_type: String,
    },
    Set {
        id: Id,
        value: String,
    },
    Delete {
        id: Id,
        delete: &'static str,
    },
}

impl Multifield {
    /// Append a new row without an ID. Pass an empty subtype to let the
    /// portal choose its default. Adding the same value twice creates two rows.
    pub fn add(value: impl Into<String>, value_type: impl Into<String>) -> Self {
        Self(Row::Add {
            value: value.into(),
            value_type: value_type.into(),
        })
    }

    /// Change the value of an existing row by its ID.
    pub fn set(id: Id, value: impl Into<String>) -> Self {
        Self(Row::Set {
            id,
            value: value.into(),
        })
    }

    /// Remove an existing row using the explicit `DELETE=Y` flag.
    pub fn delete(id: Id) -> Self {
        Self(Row::Delete { id, delete: "Y" })
    }
}
