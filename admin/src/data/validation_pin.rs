use super::invitations::create::Create;
use super::users::update::Update;
use validr::Validation;

fn role_codes(
    result: Result<impl std::fmt::Debug, validr::error::ValidationErrors>,
) -> Vec<String> {
    let errors = result.expect_err("expected a validation error");
    let value = serde_json::to_value(&errors).unwrap();
    assert_eq!(value["errors"]["role"]["field"], "role");
    value["errors"]["role"]["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn invitation_role_uses_in_error_code() {
    let rejected = Create {
        email: Some("person@example.com".to_string()),
        role: Some("guest".to_string()),
        quota: None,
        message: None,
        expires_at: None,
    }
    .validate();
    assert_eq!(role_codes(rejected), vec!["in:admin".to_string()]);

    let missing = Create {
        email: Some("person@example.com".to_string()),
        role: None,
        quota: None,
        message: None,
        expires_at: None,
    }
    .validate()
    .expect("role is optional");
    assert_eq!(missing.role, None);

    let allowed = Create {
        email: Some("person@example.com".to_string()),
        role: Some("admin".to_string()),
        quota: None,
        message: None,
        expires_at: None,
    }
    .validate()
    .expect("admin is in the list");
    assert_eq!(allowed.role.as_deref(), Some("admin"));
}

#[test]
fn user_role_in_error_lists_every_allowed_value() {
    let rejected = Update {
        role: Some("guest".to_string()),
        quota: None,
    }
    .validate();
    assert_eq!(role_codes(rejected), vec!["in:admin,user".to_string()]);

    let wrong_case = Update {
        role: Some("ADMIN".to_string()),
        quota: None,
    }
    .validate();
    assert_eq!(role_codes(wrong_case), vec!["in:admin,user".to_string()]);

    let missing = Update {
        role: None,
        quota: None,
    }
    .validate()
    .expect("missing role is not an in-error");
    assert_eq!(missing.role, None);

    let allowed = Update {
        role: Some("user".to_string()),
        quota: None,
    }
    .validate()
    .expect("user is in the list");
    assert_eq!(allowed.role.as_deref(), Some("user"));
}
