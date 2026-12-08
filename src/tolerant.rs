//! Tolerant decoding for values received from other Stage Info machines.
//!
//! Discovery protocol 2 promises that a missing, unknown or invalid value never
//! rejects a whole message: it reads as "unknown" for that value or list item
//! only. The helpers here are used as `deserialize_with` functions on the shared
//! model. Each value or item that is present but not understood is counted, so
//! the window can say that some details were not understood.
//!
//! Writers stay conservative: everything here only affects reading.
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;
use std::cell::Cell;

/// Most items kept from any received list.
pub const MAX_ITEMS: usize = 256;
/// Most characters kept from any received text value.
pub const MAX_TEXT: usize = 256;

thread_local! {
    static DROPPED: Cell<usize> = const { Cell::new(0) };
}

fn drop_values(count: usize) {
    DROPPED.with(|dropped| dropped.set(dropped.get().saturating_add(count)));
}

/// Run `decode` and return its result with the number of values it dropped.
pub fn counting<T>(decode: impl FnOnce() -> T) -> (T, usize) {
    let before = DROPPED.with(|dropped| dropped.replace(0));
    let result = decode();
    let count = DROPPED.with(|dropped| dropped.replace(before));
    (result, count)
}

/// Decode one value; anything not understood becomes `T::default()`.
/// `null` is the documented "unknown" and is not counted as dropped.
pub fn parse<T: DeserializeOwned + Default>(raw: Value) -> T {
    if raw.is_null() {
        return T::default();
    }
    T::deserialize(raw).unwrap_or_else(|_| {
        drop_values(1);
        T::default()
    })
}

/// `deserialize_with` for any optional or defaulted value.
pub fn value<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    Ok(parse(Value::deserialize(deserializer)?))
}

/// Remove control characters and keep at most [`MAX_TEXT`] characters.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect()
}

/// `deserialize_with` for text: cleaned and bounded; anything else is empty.
pub fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(clean(&parse::<String>(Value::deserialize(deserializer)?)))
}

/// `deserialize_with` for optional text: cleaned and bounded.
pub fn opt_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(parse::<Option<String>>(Value::deserialize(deserializer)?).map(|text| clean(&text)))
}

/// Keep every item that decodes, up to [`MAX_ITEMS`]; count the others.
pub fn items<T: DeserializeOwned>(raw: Value) -> Vec<T> {
    match raw {
        Value::Null => Vec::new(),
        Value::Array(values) => {
            let total = values.len();
            let kept: Vec<T> = values
                .into_iter()
                .take(MAX_ITEMS)
                .filter_map(|item| T::deserialize(item).ok())
                .collect();
            drop_values(total - kept.len());
            kept
        }
        _ => {
            drop_values(1);
            Vec::new()
        }
    }
}

/// `deserialize_with` for lists: bad items are dropped one by one.
pub fn list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(items(Value::deserialize(deserializer)?))
}

/// `deserialize_with` for lists of text, each cleaned and bounded.
pub fn texts<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    Ok(items::<String>(Value::deserialize(deserializer)?)
        .iter()
        .map(|text| clean(text))
        .collect())
}

/// Reason given for a section a machine did not send at all.
pub fn not_reported<T>() -> Result<T, String> {
    Err("Not reported by this machine (older Stage Info?)".into())
}

/// A section's language-neutral wire shape:
/// `{"status":"ok","items":[…]}` or `{"status":"unavailable","reason":"…"}`.
/// Readers treat any other status as unavailable, so a third state can be added.
pub mod section {
    use super::*;

    #[derive(Serialize)]
    #[serde(tag = "status", rename_all = "snake_case")]
    enum Wire<'a, T> {
        Ok { items: &'a T },
        Unavailable { reason: &'a str },
    }

    pub fn serialize<S: Serializer, T: Serialize>(
        section: &Result<Vec<T>, String>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match section {
            Ok(items) => Wire::Ok { items }.serialize(serializer),
            Err(reason) => Wire::<Vec<T>>::Unavailable { reason }.serialize(serializer),
        }
    }

    pub fn deserialize<'de, D, T>(deserializer: D) -> Result<Result<Vec<T>, String>, D::Error>
    where
        D: Deserializer<'de>,
        T: DeserializeOwned,
    {
        Ok(read(Value::deserialize(deserializer)?))
    }

    /// Interpret a received section; never fails.
    pub fn read<T: DeserializeOwned>(raw: Value) -> Result<Vec<T>, String> {
        let status = raw.get("status").and_then(Value::as_str);
        match status {
            Some("ok") => Ok(items(raw.get("items").cloned().unwrap_or(Value::Null))),
            Some("unavailable") => {
                let reason = clean(raw.get("reason").and_then(Value::as_str).unwrap_or(""));
                Err(if reason.trim().is_empty() {
                    "Unavailable (no reason given)".into()
                } else {
                    reason
                })
            }
            _ if raw.is_null() => not_reported(),
            _ => {
                drop_values(1);
                Err("Not understood (sent by a newer Stage Info?)".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_default_and_count_only_what_was_not_understood() {
        let ((a, b, c), dropped) = counting(|| {
            (
                parse::<Option<u32>>(json!(null)),
                parse::<Option<u32>>(json!("NaN")),
                parse::<bool>(json!(true)),
            )
        });
        assert_eq!((a, b, c), (None, None, true));
        assert_eq!(dropped, 1);
    }

    #[test]
    fn lists_keep_good_items_and_are_bounded() {
        let (kept, dropped) = counting(|| items::<u8>(json!([1, "x", 300, 2])));
        assert_eq!((kept, dropped), (vec![1, 2], 2));
        let long = Value::Array(vec![json!(1); MAX_ITEMS + 5]);
        let (kept, dropped) = counting(|| items::<u8>(long));
        assert_eq!((kept.len(), dropped), (MAX_ITEMS, 5));
        assert_eq!(counting(|| items::<u8>(json!({"a": 1}))).1, 1);
    }

    #[test]
    fn sections_read_every_status() {
        let ok: Result<Vec<u8>, String> = section::read(json!({"status":"ok","items":[1]}));
        assert_eq!(ok, Ok(vec![1]));
        let err: Result<Vec<u8>, String> =
            section::read(json!({"status":"unavailable","reason":"no\u{7} GPU"}));
        assert_eq!(err, Err("no GPU".into()));
        let blank: Result<Vec<u8>, String> = section::read(json!({"status":"unavailable"}));
        assert!(blank.unwrap_err().contains("no reason"));
        let (future, dropped) =
            counting(|| section::read::<u8>(json!({"status":"partial","items":[1]})));
        assert!(future.unwrap_err().contains("newer"));
        assert_eq!(dropped, 1);
        assert!(
            section::read::<u8>(Value::Null)
                .unwrap_err()
                .contains("older")
        );
    }

    #[test]
    fn text_is_cleaned_and_bounded() {
        assert_eq!(clean("a\nb"), "ab");
        assert_eq!(clean(&"x".repeat(1000)).len(), MAX_TEXT);
    }
}
