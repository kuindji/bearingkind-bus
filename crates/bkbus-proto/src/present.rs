//! `Option<Value>` fields where JSON `null` is a value, not absence: the field
//! is `None` only when the member is missing, and `Some(Value::Null)` for
//! `null`. Use with `#[serde(default, deserialize_with = "present::value",
//! skip_serializing_if = "Option::is_none")]`.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

pub(crate) fn value<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}
