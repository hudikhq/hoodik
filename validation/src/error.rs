use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ValidationError {
    field: String,
    errors: Vec<String>,
}

impl ValidationError {
    pub fn new() -> Self {
        ValidationError {
            field: String::new(),
            errors: Vec::new(),
        }
    }

    pub fn set_field_name(&mut self, name: &str) {
        self.field = name.to_string();
    }

    pub fn add(&mut self, error: &str) {
        self.errors.push(error.to_string());
    }

    pub(crate) fn contains(&self, error_code: &str) -> bool {
        self.errors
            .iter()
            .any(|existing| existing.starts_with(error_code))
    }

    pub(crate) fn has_errors(&self) -> bool {
        !self.field.is_empty() && !self.errors.is_empty()
    }
}

impl Default for ValidationError {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ValidationErrors {
    errors: HashMap<String, ValidationError>,
}

impl ValidationErrors {
    pub fn new() -> Self {
        ValidationErrors {
            errors: HashMap::new(),
        }
    }

    /// Keep the first copy of a code. `contains` treats a code as present
    /// when an existing code starts with it, which is what validr 0.3.1 did.
    pub fn add(&mut self, error: ValidationError) {
        let name = error.field.clone();
        let merged = if let Some(mut existing) = self.errors.remove(&name) {
            for rule in &error.errors {
                if !existing.contains(rule) {
                    existing.add(rule);
                }
            }
            existing
        } else {
            error
        };

        if merged.has_errors() {
            self.errors.insert(name, merged);
        }
    }
}

impl Default for ValidationErrors {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ValidationErrors {}
