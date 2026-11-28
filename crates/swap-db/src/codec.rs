use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, to_value};

use crate::db::DbError;

/// Store a serde enum as its plain snake_case string. Reject non-string values.
pub fn to_db<T: Serialize>(value: &T) -> Result<String, DbError> {
    match to_value(value)? {
        Value::String(value) => Ok(value),
        other => Err(DbError::InvalidEnum(other.to_string())),
    }
}

/// Read a plain string back into a serde enum.
pub fn from_db<T: DeserializeOwned>(value: &str) -> Result<T, DbError> {
    Ok(serde_json::from_value(Value::String(value.to_owned()))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Status {
        Pending,
        Sent,
    }

    #[test]
    fn a_scalar_enum_round_trips_through_a_plain_string() {
        let stored = to_db(&Status::Sent).unwrap();
        assert_eq!(stored, "sent");
        let loaded: Status = from_db("sent").unwrap();
        assert_eq!(loaded, Status::Sent);
    }

    #[test]
    fn a_non_string_value_is_refused() {
        assert!(to_db(&5u8).is_err());
    }

    #[test]
    fn malformed_text_is_an_error() {
        assert!(from_db::<Status>("\"sent\"").is_err());
        assert!(from_db::<Status>("other").is_err());
    }
}
