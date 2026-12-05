use super::{Error, ErrorResponse};

#[test]
fn as_validation_serializes_the_422_envelope() {
    let err = Error::as_validation("email", "email");
    assert!(matches!(err, Error::Validation(_)));

    let response = ErrorResponse::from(&err);
    assert_eq!(response.status, 422);
    assert_eq!(response.message, "Validation error");

    let body = serde_json::to_value(&response).unwrap();
    assert_eq!(body["message"], "Validation error");
    assert!(body.get("status").is_none());
    assert_eq!(body["context"]["errors"]["email"]["field"], "email");
    assert_eq!(
        body["context"]["errors"]["email"]["errors"],
        serde_json::json!(["email"])
    );
    assert!(body["context"]["errors"]["email"]["errors"][0].is_string());
}
