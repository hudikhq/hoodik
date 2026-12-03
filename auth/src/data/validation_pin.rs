use super::create_user::CreateUser;
use super::credentials::Credentials;
use util::rule_required_if;
use validr::{rule_email, Rule, Validation};

fn codes(errors: &validr::error::ValidationErrors, field: &str) -> Vec<String> {
    let value = serde_json::to_value(errors).unwrap();
    assert_eq!(value["errors"][field]["field"], field);
    value["errors"][field]["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code.as_str().unwrap().to_string())
        .collect()
}

fn credentials(email: Option<&str>, password: Option<&str>) -> Credentials {
    Credentials {
        email: email.map(str::to_string),
        password: password.map(str::to_string),
        token: None,
    }
}

/// Email rule only, so the Django table is not changed by trim or lowercase.
#[derive(Clone, Debug, serde::Deserialize)]
struct EmailOnly {
    email: Option<String>,
}

impl Validation for EmailOnly {
    fn rules(&self) -> Vec<validr::Rule<Self>> {
        vec![rule_email!(email)]
    }
}

fn django_email_table() -> Vec<(&'static str, bool)> {
    vec![
        ("email@here.com", true),
        ("weirder-email@here.and.there.com", true),
        (r#"!def!xyz%abc@example.com"#, true),
        ("email@[127.0.0.1]", true),
        ("email@[2001:dB8::1]", true),
        ("email@[2001:dB8:0:0:0:0:0:1]", true),
        ("email@[::fffF:127.0.0.1]", true),
        ("example@valid-----hyphens.com", true),
        ("example@valid-with-hyphens.com", true),
        ("test@domain.with.idn.tld.उदाहरण.परीक्षा", true),
        (r#""test@test"@example.com"#, false),
        // 63-character labels are the RFC 1034 maximum.
        (
            "a@atm.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            true,
        ),
        (
            "a@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.atm",
            true,
        ),
        (
            "a@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbb.atm",
            true,
        ),
        // 64 a's in one label.
        (
            "a@atm.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            false,
        ),
        ("", false),
        ("abc", false),
        ("abc@", false),
        ("abc@bar", true),
        ("a @x.cz", false),
        ("abc@.com", false),
        ("something@@somewhere.com", false),
        ("email@127.0.0.1", true),
        ("email@[127.0.0.256]", false),
        ("email@[2001:db8::12345]", false),
        ("email@[2001:db8:0:0:0:0:1]", false),
        ("email@[::ffff:127.0.0.256]", false),
        ("example@invalid-.com", false),
        ("example@-invalid.com", false),
        ("example@invalid.com-", false),
        ("example@inv-.alid-.com", false),
        ("example@inv-.-alid.com", false),
        (r#"test@example.com\n\n<script src="x.js">"#, false),
        (r#""\\\011"@here.com"#, false),
        (r#""\\\012"@here.com"#, false),
        ("trailingdot@shouldfail.com.", false),
        ("a@b.com\n", false),
        ("a\n@b.com", false),
        (r#""test@test"\n@example.com"#, false),
        ("a@[127.0.0.1]\n", false),
        ("John.Doe@exam_ple.com", false),
    ]
}

#[test]
fn email_rule_matches_the_django_table() {
    for (input, expected) in django_email_table() {
        let result = EmailOnly {
            email: Some(input.to_string()),
        }
        .validate();
        assert_eq!(
            result.is_ok(),
            expected,
            "email `{input}` was not classified correctly"
        );
        if expected {
            let item = result.unwrap();
            assert_eq!(item.email.as_deref(), Some(input));
        } else {
            let errors = result.unwrap_err();
            assert_eq!(codes(&errors, "email"), vec!["email".to_string()]);
        }
    }
}

#[test]
fn email_rule_ignores_none() {
    let item = EmailOnly { email: None }.validate().unwrap();
    assert_eq!(item.email, None);
}

/// `idna` 0.2.3 maps `xn--example-.org` to `example.org` (RUSTSEC-2024-0421).
/// validr 0.3.1 therefore accepts the address.
#[test]
fn punycode_label_that_decodes_to_ascii_is_accepted_by_validr_0_3_1() {
    let item = EmailOnly {
        email: Some("spoof@xn--example-.org".to_string()),
    }
    .validate()
    .expect("validr 0.3.1 accepts xn--example-.org");
    assert_eq!(item.email.as_deref(), Some("spoof@xn--example-.org"));
}

#[test]
fn credentials_required_and_email() {
    let missing = credentials(None, Some("secret")).validate().unwrap_err();
    assert_eq!(codes(&missing, "email"), vec!["required".to_string()]);

    let empty = credentials(Some(""), Some("secret"))
        .validate()
        .unwrap_err();
    assert_eq!(
        codes(&empty, "email"),
        vec!["required".to_string(), "email".to_string()]
    );

    let blank = credentials(Some("   "), Some("secret"))
        .validate()
        .unwrap_err();
    assert_eq!(
        codes(&blank, "email"),
        vec!["required".to_string(), "email".to_string()]
    );

    let invalid = credentials(Some("not-an-email"), Some("secret"))
        .validate()
        .unwrap_err();
    assert_eq!(codes(&invalid, "email"), vec!["email".to_string()]);

    let valid = credentials(Some("person@example.com"), Some("secret"))
        .validate()
        .unwrap();
    assert_eq!(valid.email.as_deref(), Some("person@example.com"));
    assert_eq!(valid.password.as_deref(), Some("secret"));
}

#[test]
fn credentials_trim_and_lowercase_email() {
    let valid = credentials(Some("  Foo@ExAmPle.COM  "), Some("  secret  "))
        .validate()
        .unwrap();
    assert_eq!(valid.email.as_deref(), Some("foo@example.com"));
    assert_eq!(valid.password.as_deref(), Some("  secret  "));

    // Trim runs before the email rule, so a trailing newline becomes a normal address.
    let trimmed = credentials(Some("a@b.com\n"), Some("secret"))
        .validate()
        .unwrap();
    assert_eq!(trimmed.email.as_deref(), Some("a@b.com"));
}

#[test]
fn credentials_failure_uses_the_validation_error_envelope() {
    let errors = credentials(Some(""), Some("secret"))
        .validate()
        .unwrap_err();
    let app_err = error::Error::from(errors);
    assert!(matches!(app_err, error::Error::Validation(_)));

    let response = error::ErrorResponse::from(&app_err);
    assert_eq!(response.status, 422);
    assert_eq!(response.message, "Validation error");

    let body = serde_json::to_value(&response).unwrap();
    assert_eq!(body["message"], "Validation error");
    assert!(body.get("status").is_none());
    assert_eq!(body["context"]["errors"]["email"]["field"], "email");
    assert_eq!(
        body["context"]["errors"]["email"]["errors"],
        serde_json::json!(["required", "email"])
    );
}

#[test]
fn create_user_email_codes_match_credentials() {
    let mut user = blank_user();
    user.email = None;
    let missing = match user.validate() {
        Err(errors) => errors,
        Ok(_) => panic!("missing email must fail"),
    };
    assert_eq!(codes(&missing, "email"), vec!["required".to_string()]);

    let mut user = blank_user();
    user.email = Some("not-an-email".to_string());
    let invalid = match user.validate() {
        Err(errors) => errors,
        Ok(_) => panic!("invalid email must fail"),
    };
    assert_eq!(codes(&invalid, "email"), vec!["email".to_string()]);
}

fn blank_user() -> CreateUser {
    CreateUser {
        email: None,
        password: None,
        secret: None,
        token: None,
        pubkey: None,
        fingerprint: None,
        key_type: None,
        wrapping_pubkey: None,
        encrypted_private_key: None,
        opaque_registration_upload: None,
        invitation_id: None,
        locale: None,
    }
}

#[derive(Clone, Debug, serde::Deserialize)]
struct RequiredIf {
    email: Option<String>,
    must: Option<bool>,
}

impl Validation for RequiredIf {
    fn rules(&self) -> Vec<Rule<Self>> {
        vec![rule_required_if!(email, |_value, obj: &Self| obj.must == Some(true))]
    }
}

#[test]
fn rule_required_if_fires_only_when_the_condition_says_so() {
    let missing = RequiredIf {
        email: None,
        must: Some(true),
    }
    .validate()
    .unwrap_err();
    assert_eq!(codes(&missing, "email"), vec!["required".to_string()]);

    let empty = RequiredIf {
        email: Some(String::new()),
        must: Some(true),
    }
    .validate()
    .expect("empty string is still Some, so required_if does not fire");
    assert_eq!(empty.email.as_deref(), Some(""));

    let skipped = RequiredIf {
        email: None,
        must: Some(false),
    }
    .validate()
    .unwrap();
    assert_eq!(skipped.email, None);
}
