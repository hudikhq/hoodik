#![allow(rustdoc::invalid_html_tags)]

use crate::vars::{OptionLike, Vars};

/// TLS mode for SMTP connection
#[derive(Debug, Clone, PartialEq)]
pub enum TlsMode {
    /// STARTTLS - typically used on port 587
    StartTls,
    /// Implicit TLS - typically used on port 465
    ImplicitTls,
    /// No TLS - typically used on port 25 (development only)
    None,
}

impl TlsMode {
    /// Auto-detect TLS mode based on port
    fn from_port(port: u16) -> Self {
        match port {
            587 => TlsMode::StartTls,
            465 => TlsMode::ImplicitTls,
            25 => TlsMode::None,
            _ => TlsMode::ImplicitTls, // Default to implicit TLS for unknown ports
        }
    }

    /// Parse TLS mode from string
    fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "starttls" | "start_tls" => Some(TlsMode::StartTls),
            "implicit" | "tls" | "ssl" => Some(TlsMode::ImplicitTls),
            "none" | "plain" => Some(TlsMode::None),
            _ => None,
        }
    }
}

/// Email configuration holder,
/// it can be either SMTP or None.
///
/// To use SMTP you need to set the following environment variables:
/// MAILER_TYPE=smtp
/// SMTP_ADDRESS=smtp.example.com:587
/// SMTP_USERNAME=example # optional; omit with SMTP_PASSWORD to connect without authentication
/// SMTP_PASSWORD=secret # optional; set both username and password, or neither
/// SMTP_PORT=465 # optional (default: 465)
/// SMTP_TLS_MODE=starttls # optional (values: starttls, implicit, none - auto-detected from port if not set)
/// SMTP_DEFAULT_FROM_EMAIL=example@example.com
/// SMTP_DEFAULT_FROM_NAME="Full Name" # optional
/// SMTP_DEFAULT_FROM="example@example.com <Full Name>" # DEPRECATED: Use SMTP_DEFAULT_FROM_EMAIL and SMTP_DEFAULT_FROM_NAME instead
#[derive(Debug, Clone)]
pub enum EmailConfig {
    Smtp(SmtpCredentials),
    None,
}

/// SMTP credentials holder.
/// It can be instantiated by using the following environment variables:
/// SMTP_ADDRESS=smtp.example.com:587
/// SMTP_USERNAME=example # optional; omit with SMTP_PASSWORD to connect without authentication
/// SMTP_PASSWORD=secret # optional; set both username and password, or neither
/// SMTP_PORT=465 # optional (default: 465)
/// SMTP_TLS_MODE=starttls # optional (values: starttls, implicit, none - auto-detected from port if not set)
/// SMTP_DEFAULT_FROM_EMAIL=example@example.com
/// SMTP_DEFAULT_FROM_NAME="Full Name" # optional
/// SMTP_DEFAULT_FROM="example@example.com <Full Name>" # DEPRECATED: Use SMTP_DEFAULT_FROM_EMAIL and SMTP_DEFAULT_FROM_NAME instead
#[derive(Debug, Clone)]
pub struct SmtpCredentials {
    pub address: String,
    /// `None` when `SMTP_USERNAME` and `SMTP_PASSWORD` are both omitted.
    pub username: Option<String>,
    /// `None` when `SMTP_USERNAME` and `SMTP_PASSWORD` are both omitted.
    pub password: Option<String>,
    pub port: u16,
    pub default_from: String,
    pub tls_mode: TlsMode,
    #[allow(dead_code)]
    pub(crate) used_deprecated_default_from: bool,
}

impl SmtpCredentials {
    fn new(vars: &mut Vars) -> Box<dyn FnOnce() -> Self> {
        let address = vars.var::<String>("SMTP_ADDRESS");
        let username = vars.maybe_var::<String>("SMTP_USERNAME");
        let password = vars.maybe_var::<String>("SMTP_PASSWORD");
        if username.is_some() != password.is_some() {
            vars.add_error(
                "SMTP_USERNAME and SMTP_PASSWORD must both be set, or both omitted to connect without authentication"
                    .to_string(),
            );
        }
        let port = vars.var_default::<u16>("SMTP_PORT", 465);

        // New variables (preferred)
        let default_from_email = vars.maybe_var::<String>("SMTP_DEFAULT_FROM_EMAIL");
        let default_from_name = vars.maybe_var::<String>("SMTP_DEFAULT_FROM_NAME");

        // Old variable (deprecated)
        let smtp_default_from = vars.maybe_var::<String>("SMTP_DEFAULT_FROM");

        let tls_mode_str = vars.var_default::<String>("SMTP_TLS_MODE", String::new());

        // Validate TLS mode and add warning if invalid (will auto-detect from port)
        let tls_mode_str_value = tls_mode_str.get();
        let port_value = port.get();

        let tls_mode = if !tls_mode_str_value.is_empty() {
            match TlsMode::from_str(&tls_mode_str_value) {
                Some(mode) => mode,
                None => {
                    let fallback = TlsMode::from_port(port_value);
                    vars.add_warning(format!(
                        "Invalid SMTP_TLS_MODE '{}'. Valid values are: starttls, implicit, none. Auto-detected '{}' from port {}",
                        tls_mode_str_value,
                        match fallback {
                            TlsMode::StartTls => "starttls",
                            TlsMode::ImplicitTls => "implicit",
                            TlsMode::None => "none",
                        },
                        port_value
                    ));
                    fallback
                }
            }
        } else {
            TlsMode::from_port(port_value)
        };

        // Check if using deprecated SMTP_DEFAULT_FROM (peek without consuming)
        let used_deprecated_default_from =
            default_from_email.is_none() && smtp_default_from.is_some();

        if used_deprecated_default_from {
            vars.add_warning(
                "SMTP_DEFAULT_FROM is deprecated and will be removed in a future version. \
                Please use SMTP_DEFAULT_FROM_EMAIL and SMTP_DEFAULT_FROM_NAME instead."
                    .to_string(),
            );
        }

        Box::new(move || {
            // Determine default_from based on new or old variables
            let default_from = match (
                default_from_email.maybe_get(),
                default_from_name.maybe_get(),
            ) {
                (Some(email), Some(name)) if !email.is_empty() && !name.is_empty() => {
                    // Both email and name provided: format as "Name <email@example.com>"
                    format!("{name} <{email}>")
                }
                (Some(email), _) if !email.is_empty() => {
                    // Only email provided
                    format!("Hoodik <{email}>")
                }
                _ => {
                    // Fall back to deprecated SMTP_DEFAULT_FROM
                    match smtp_default_from.maybe_get() {
                        Some(old_value) if !old_value.is_empty() => old_value,
                        _ => {
                            // This will cause an error later when trying to parse the mailbox
                            String::new()
                        }
                    }
                }
            };

            Self {
                address: address.get(),
                username: username.maybe_get(),
                password: password.maybe_get(),
                port: port_value,
                default_from,
                tls_mode,
                used_deprecated_default_from: false, // No longer needed, warning is handled in vars
            }
        })
    }
}

impl EmailConfig {
    pub(crate) fn new(vars: &mut Vars) -> Self {
        let mailer = vars.var_default("MAILER_TYPE", "".to_string()).get();

        if mailer == "smtp" {
            let credentials = SmtpCredentials::new(vars);

            vars.panic_if_errors("EmailConfig");

            Self::Smtp(credentials())
        } else {
            Self::None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::vars::Vars;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn with_env<T>(pairs: &[(&str, Option<&str>)], f: impl FnOnce() -> T) -> T {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
        let saved: Vec<(String, Option<String>)> = pairs
            .iter()
            .map(|(key, _)| ((*key).to_string(), std::env::var(key).ok()))
            .collect();

        for (key, value) in pairs {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));

        for (key, value) in saved {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }

        match result {
            Ok(value) => value,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    fn smtp_config(overrides: &[(&str, Option<&str>)]) -> EmailConfig {
        let mut pairs = vec![
            ("MAILER_TYPE", Some("smtp")),
            ("SMTP_ADDRESS", Some("smtp.example.com")),
            ("SMTP_USERNAME", None),
            ("SMTP_PASSWORD", None),
            ("SMTP_PORT", Some("465")),
            ("SMTP_TLS_MODE", None),
            ("SMTP_DEFAULT_FROM_EMAIL", Some("hoodik@example.com")),
            ("SMTP_DEFAULT_FROM_NAME", None),
            ("SMTP_DEFAULT_FROM", None),
        ];

        for &(key, value) in overrides {
            if let Some(slot) = pairs.iter_mut().find(|(name, _)| *name == key) {
                slot.1 = value;
            } else {
                pairs.push((key, value));
            }
        }

        with_env(&pairs, || {
            let mut vars = Vars::create("test", "0.0.0", "test");
            EmailConfig::new(&mut vars)
        })
    }

    fn expect_smtp(config: EmailConfig) -> SmtpCredentials {
        match config {
            EmailConfig::Smtp(credentials) => credentials,
            EmailConfig::None => panic!("expected SMTP configuration"),
        }
    }

    #[test]
    fn smtp_without_credentials_keeps_port_tls() {
        let credentials = expect_smtp(smtp_config(&[
            ("SMTP_PORT", Some("587")),
            ("SMTP_TLS_MODE", None),
        ]));

        assert_eq!(credentials.username, None);
        assert_eq!(credentials.password, None);
        assert_eq!(credentials.port, 587);
        assert_eq!(credentials.tls_mode, TlsMode::StartTls);
    }

    #[test]
    fn smtp_with_credentials_still_detects_implicit_tls() {
        let credentials = expect_smtp(smtp_config(&[
            ("SMTP_USERNAME", Some("user")),
            ("SMTP_PASSWORD", Some("secret")),
            ("SMTP_PORT", Some("465")),
        ]));

        assert_eq!(credentials.username.as_deref(), Some("user"));
        assert_eq!(credentials.password.as_deref(), Some("secret"));
        assert_eq!(credentials.tls_mode, TlsMode::ImplicitTls);
    }

    #[test]
    fn explicit_tls_mode_applies_without_credentials() {
        let credentials = expect_smtp(smtp_config(&[
            ("SMTP_PORT", Some("465")),
            ("SMTP_TLS_MODE", Some("starttls")),
        ]));

        assert_eq!(credentials.username, None);
        assert_eq!(credentials.tls_mode, TlsMode::StartTls);
    }

    #[test]
    fn smtp_rejects_username_without_password() {
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = smtp_config(&[("SMTP_USERNAME", Some("only-user"))]);
        }));

        assert!(panicked.is_err());
    }
}
