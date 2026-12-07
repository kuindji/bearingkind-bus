//! `Option<Value>` fields where JSON `null` is a value, not absence: the field
//! is `None` only when the member is missing, and `Some(Value::Null)` for
//! `null`. Use with `#[serde(default, deserialize_with = "present::value",
//! skip_serializing_if = "Option::is_none")]`.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

pub(crate) fn value<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

/// For required members that may be `null`: missing is an error, `null` is
/// `None`. Use with `#[serde(deserialize_with = "present::nullable")]` and
/// no `default` (serde would otherwise read a missing member as `None`).
pub(crate) fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}

/// For `Option<T>` members whose value may not be `null`: absent is `None`,
/// present must be a `T` (so `null` is an error unless `T` accepts it).
pub(crate) fn some<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}
