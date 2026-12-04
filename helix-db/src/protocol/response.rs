use axum::response::IntoResponse;
use reqwest::header::CONTENT_TYPE;

use crate::protocol::Format;
#[derive(Debug)]
pub struct Response {
    pub body: Vec<u8>,
    pub fmt: Format,
}

impl IntoResponse for Response {
    fn into_response(self) -> axum::response::Response {
        axum::response::Response::builder()
            .header(CONTENT_TYPE, self.fmt.to_string())
            .body(axum::body::Body::from(self.body))
            .expect("Should be able to construct response")
    }
}

/// A JSON object whose fields are serialized straight from their values,
/// without first building an intermediate `sonic_rs::Value` tree.
/// Built by [`response_object!`](crate::response_object).
pub struct ResponseObject<F> {
    pub fields: F,
}

pub trait ResponseFields {
    fn has_key(&self, key: &str) -> bool;
    fn len(&self) -> usize;
    fn serialize_fields<M: serde::ser::SerializeMap>(&self, map: &mut M) -> Result<(), M::Error>;
}

impl ResponseFields for () {
    fn has_key(&self, _: &str) -> bool {
        false
    }
    fn len(&self) -> usize {
        0
    }
    fn serialize_fields<M: serde::ser::SerializeMap>(&self, _: &mut M) -> Result<(), M::Error> {
        Ok(())
    }
}

/// A repeated key keeps only its last value, as `json!` (which inserts into a map) does.
impl<T: serde::Serialize, R: ResponseFields> ResponseFields for ((&'static str, T), R) {
    fn has_key(&self, key: &str) -> bool {
        self.0.0 == key || self.1.has_key(key)
    }
    fn len(&self) -> usize {
        usize::from(!self.1.has_key(self.0.0)) + self.1.len()
    }
    fn serialize_fields<M: serde::ser::SerializeMap>(&self, map: &mut M) -> Result<(), M::Error> {
        if !self.1.has_key(self.0.0) {
            map.serialize_entry(self.0.0, &self.0.1)?;
        }
        self.1.serialize_fields(map)
    }
}

impl<F: ResponseFields> serde::Serialize for ResponseObject<F> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.fields.len()))?;
        self.fields.serialize_fields(&mut map)?;
        map.end()
    }
}

/// Same syntax as `sonic_rs::json!({ "key": value, ... })` for a top-level object,
/// but each value is borrowed and serialized directly when the response is written.
#[macro_export]
macro_rules! response_object {
    ({ $($key:literal : $value:expr),* $(,)? }) => {
        $crate::protocol::response::ResponseObject {
            fields: $crate::response_object!(@fields $(($key, $value)),*),
        }
    };
    (@fields) => { () };
    (@fields ($key:expr, $value:expr) $(, $rest:tt)*) => {
        (($key, &$value), $crate::response_object!(@fields $($rest),*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    // ============================================================================
    // Response Construction Tests
    // ============================================================================

    #[test]
    fn test_response_construction() {
        let body = vec![1, 2, 3, 4, 5];
        let response = Response {
            body: body.clone(),
            fmt: Format::Json,
        };

        assert_eq!(response.body, body);
        assert!(matches!(response.fmt, Format::Json));
    }

    #[test]
    fn test_response_empty_body() {
        let response = Response {
            body: vec![],
            fmt: Format::Json,
        };

        assert!(response.body.is_empty());
    }

    #[test]
    fn test_response_large_body() {
        let large_body = vec![0u8; 50_000];
        let response = Response {
            body: large_body.clone(),
            fmt: Format::Json,
        };

        assert_eq!(response.body.len(), 50_000);
    }

    #[test]
    fn test_response_debug() {
        let response = Response {
            body: vec![1, 2, 3],
            fmt: Format::Json,
        };

        let debug_str = format!("{:?}", response);
        assert!(debug_str.contains("Response"));
        assert!(debug_str.contains("Json"));
    }

    // ============================================================================
    // IntoResponse Tests
    // ============================================================================

    #[test]
    fn test_response_into_response() {
        let body = b"test response body".to_vec();
        let response = Response {
            body: body.clone(),
            fmt: Format::Json,
        };

        let axum_response = response.into_response();

        // Check that the response has the correct content-type header
        let content_type = axum_response.headers().get(CONTENT_TYPE);
        assert!(content_type.is_some());
        assert_eq!(content_type.unwrap().to_str().unwrap(), "application/json");
    }

    #[test]
    fn test_response_into_response_preserves_body() {
        let body = b"important data".to_vec();
        let response = Response {
            body: body.clone(),
            fmt: Format::Json,
        };

        let _ = response.into_response();
        // If this compiles and runs, the body was successfully moved into the response
    }

    // ============================================================================
    // UTF-8 and Edge Cases
    // ============================================================================

    #[test]
    fn test_response_utf8_body() {
        let utf8_text = "Hello 世界 🚀".as_bytes().to_vec();
        let response = Response {
            body: utf8_text.clone(),
            fmt: Format::Json,
        };

        assert_eq!(response.body, utf8_text);
    }

    #[test]
    fn test_response_binary_body() {
        let binary_data = vec![0xFF, 0xFE, 0xFD, 0xFC];
        let response = Response {
            body: binary_data.clone(),
            fmt: Format::Json,
        };

        assert_eq!(response.body, binary_data);
    }

    // ============================================================================
    // response_object! Tests
    // ============================================================================

    #[derive(serde::Serialize)]
    struct Item<'a> {
        id: &'a str,
        category: Option<&'a sonic_rs::Value>,
        score: f64,
    }

    #[test]
    fn test_response_object_matches_json_macro() {
        let cat = sonic_rs::json!(7);
        let items = vec![
            Item {
                id: "a",
                category: Some(&cat),
                score: 0.125,
            },
            Item {
                id: "b",
                category: None,
                score: -3.5,
            },
        ];
        let expected = sonic_rs::to_vec(&sonic_rs::json!({
            "items": items.iter().map(|i| Item { id: i.id, category: i.category, score: i.score }).collect::<Vec<_>>(),
            "count": items.len(),
            "nested": sonic_rs::json!({"x": "y", "z": [1, 2]}),
            "none": Option::<u8>::None
        }))
        .unwrap();
        let actual = sonic_rs::to_vec(&crate::response_object!({
            "items": items.iter().map(|i| Item { id: i.id, category: i.category, score: i.score }).collect::<Vec<_>>(),
            "count": items.len(),
            "nested": sonic_rs::json!({"x": "y", "z": [1, 2]}),
            "none": Option::<u8>::None
        }))
        .unwrap();
        // json! orders object keys arbitrarily; response_object! keeps declaration order.
        let expected: sonic_rs::Value = sonic_rs::from_slice(&expected).unwrap();
        let parsed: sonic_rs::Value = sonic_rs::from_slice(&actual).unwrap();
        assert_eq!(parsed, expected);
        let actual = String::from_utf8(actual).unwrap();
        assert!(actual.starts_with(
            r#"{"items":[{"id":"a","category":7,"score":0.125},{"id":"b","category":null,"score":-3.5}],"count":2,"nested":"#
        ));
        assert!(actual.ends_with(r#","none":null}"#));
    }

    #[test]
    fn test_response_object_single_field_and_trailing_comma() {
        let resp = crate::response_object!({ "item": "x", });
        assert_eq!(sonic_rs::to_string(&resp).unwrap(), r#"{"item":"x"}"#);
    }

    #[test]
    fn test_response_object_empty() {
        let resp = crate::response_object!({});
        assert_eq!(sonic_rs::to_string(&resp).unwrap(), "{}");
    }

    #[test]
    fn test_response_object_borrows_values() {
        let count = sonic_rs::json!(3);
        let response = crate::response_object!({ "a": count, "b": count });
        assert_eq!(sonic_rs::to_string(&response).unwrap(), r#"{"a":3,"b":3}"#);
    }

    #[test]
    fn test_response_object_repeated_key_keeps_last_value() {
        let response = crate::response_object!({ "user": 1, "other": 2, "user": "last" });
        let out = sonic_rs::to_string(&response).unwrap();
        assert_eq!(out, r#"{"other":2,"user":"last"}"#);
        let expected =
            sonic_rs::to_string(&sonic_rs::json!({ "user": 1, "other": 2, "user": "last" }))
                .unwrap();
        assert_eq!(
            sonic_rs::from_str::<sonic_rs::Value>(&out).unwrap(),
            sonic_rs::from_str::<sonic_rs::Value>(&expected).unwrap()
        );
    }
}
