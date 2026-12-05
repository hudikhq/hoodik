//! Modify a deserialized request, then run its rules.
//!
//! `Validation::validate` runs modifiers first and rules second. Success
//! returns the modified value. Failure returns [`error::ValidationErrors`].

mod email;
mod modifier;
mod rule;

pub mod error;

use std::collections::HashMap;

pub use modifier::Modifier;
pub use rule::Rule;
use serde::Deserialize;

use error::{ValidationError, ValidationErrors};

pub trait Validation: Clone + for<'de> Deserialize<'de> {
    fn rules(&self) -> Vec<Rule<Self>> {
        Vec::new()
    }

    fn modifiers(&self) -> Vec<Modifier<Self>> {
        Vec::new()
    }

    fn validate(self) -> Result<Self, ValidationErrors> {
        let rules = self.rules();
        let modifiers = self.modifiers();
        let mut validator = Validator::new(self);

        for rule in rules {
            validator = validator.add_validation(rule);
        }

        for modifier in modifiers {
            validator = validator.add_modifier(modifier);
        }

        validator.run()
    }
}

struct Validator<T> {
    item: T,
    rules: Vec<Rule<T>>,
    modifiers: Vec<Modifier<T>>,
    errors: HashMap<String, ValidationError>,
}

impl<T> Validator<T>
where
    T: Clone + for<'de> Deserialize<'de>,
{
    fn new(item: T) -> Self {
        Validator {
            item,
            rules: Vec::new(),
            modifiers: Vec::new(),
            errors: HashMap::new(),
        }
    }

    fn add_validation(mut self, rule: Rule<T>) -> Self {
        self.rules.push(rule);
        self
    }

    fn add_modifier(mut self, modifier: Modifier<T>) -> Self {
        self.modifiers.push(modifier);
        self
    }

    fn run(mut self) -> Result<T, ValidationErrors> {
        for modifier in &self.modifiers {
            modifier.handle(&mut self.item);
        }

        for rule in &self.rules {
            let mut error = self.errors.remove(&rule.field).unwrap_or_default();
            rule.handle(&self.item, &mut error);
            if error.has_errors() {
                self.errors.insert(rule.field.clone(), error);
            }
        }

        if self.errors.is_empty() {
            return Ok(self.item);
        }

        let mut packed = ValidationErrors::new();
        for error in self.errors.into_values() {
            packed.add(error);
        }
        Err(packed)
    }
}

#[doc(hidden)]
pub fn missing_required<T: ToString>(value: &Option<T>) -> bool {
    match value {
        None => true,
        Some(inner) => inner.to_string().is_empty(),
    }
}

#[doc(hidden)]
pub fn email_rejected<T: ToString>(value: &Option<T>) -> bool {
    match value {
        Some(inner) => !email::validate_email(&inner.to_string()),
        None => false,
    }
}

#[doc(hidden)]
pub fn not_in<T, B>(value: &Option<T>, haystack: &[B]) -> bool
where
    T: ToString,
    B: ToString,
{
    match value {
        None => false,
        Some(inner) => {
            let text = inner.to_string();
            !haystack.iter().any(|item| item.to_string() == text)
        }
    }
}

#[doc(hidden)]
pub fn trim_option(value: Option<String>) -> Option<String> {
    value.map(|text| text.trim().to_string())
}

#[doc(hidden)]
pub fn lowercase_option(value: Option<String>) -> Option<String> {
    value.map(|text| text.to_lowercase())
}

#[macro_export]
macro_rules! rule_required {
    ($name:ident) => {
        $crate::Rule::new(
            stringify!($name),
            |obj: &Self, error: &mut $crate::error::ValidationError| {
                if $crate::missing_required(&obj.$name) {
                    error.add("required");
                }
            },
        )
    };
}

#[macro_export]
macro_rules! rule_email {
    ($name:ident) => {
        $crate::Rule::new(
            stringify!($name),
            |obj: &Self, error: &mut $crate::error::ValidationError| {
                if $crate::email_rejected(&obj.$name) {
                    error.add("email");
                }
            },
        )
    };
}

#[macro_export]
macro_rules! rule_in {
    ($name:ident, $items:expr) => {
        $crate::Rule::new(
            stringify!($name),
            |obj: &Self, error: &mut $crate::error::ValidationError| {
                if $crate::not_in(&obj.$name, &$items) {
                    let string_items = $items
                        .iter()
                        .map(|item| item.to_string())
                        .collect::<Vec<String>>();
                    error.add(&format!("in:{}", string_items.join(",")));
                }
            },
        )
    };
}

#[macro_export]
macro_rules! modifier_trim {
    ($name:ident) => {
        $crate::Modifier::new(stringify!($name), |obj: &mut Self| {
            obj.$name = $crate::trim_option(obj.$name.clone());
        })
    };
}

#[macro_export]
macro_rules! modifier_lowercase {
    ($name:ident) => {
        $crate::Modifier::new(stringify!($name), |obj: &mut Self| {
            obj.$name = $crate::lowercase_option(obj.$name.clone());
        })
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Deserialize)]
    struct Sample {
        email: Option<String>,
        role: Option<String>,
    }

    impl Validation for Sample {
        fn rules(&self) -> Vec<Rule<Self>> {
            vec![
                rule_required!(email),
                rule_email!(email),
                rule_in!(
                    role,
                    Into::<Vec<String>>::into(["admin".to_string(), "user".to_string()])
                ),
            ]
        }

        fn modifiers(&self) -> Vec<Modifier<Self>> {
            vec![modifier_trim!(email), modifier_lowercase!(email)]
        }
    }

    #[test]
    fn modifiers_run_before_rules() {
        let item = Sample {
            email: Some("  Foo@ExAmPle.COM  ".to_string()),
            role: None,
        }
        .validate()
        .unwrap();
        assert_eq!(item.email.as_deref(), Some("foo@example.com"));
    }

    #[test]
    fn error_json_uses_the_validr_envelope() {
        let errors = Sample {
            email: Some(String::new()),
            role: Some("guest".to_string()),
        }
        .validate()
        .unwrap_err();

        let value = serde_json::to_value(&errors).unwrap();
        assert_eq!(value["errors"]["email"]["field"], "email");
        assert_eq!(
            value["errors"]["email"]["errors"],
            serde_json::json!(["required", "email"])
        );
        assert_eq!(value["errors"]["role"]["field"], "role");
        assert_eq!(
            value["errors"]["role"]["errors"],
            serde_json::json!(["in:admin,user"])
        );
    }

    #[test]
    fn none_skips_email_and_in_rules() {
        let item = Sample {
            email: Some("person@example.com".to_string()),
            role: None,
        }
        .validate()
        .unwrap();
        assert_eq!(item.role, None);
    }
}
