use google_authenticator::GoogleAuthenticator;

/// Macro to create a required rule for a field with additional
/// condition to in order to be required
#[macro_export]
macro_rules! rule_required_if {
    ($field:ident, $check:expr) => {
        Rule::new(stringify!($field), |obj: &Self, error| {
            let condition: bool = $check(obj.$field.as_ref(), obj);

            if condition && obj.$field.is_none() {
                error.add("required")
            }
        })
    };
    () => {
        
    };
}

/// Validate password to be certain strength according to zxcvbn.
///
/// A password passes only when its score is above 3. zxcvbn 2 returned
/// `Err(BlankPassword)` for an empty password and that was rejected. zxcvbn 3
/// returns a score instead of a `Result`, so an empty password is rejected
/// here before scoring.
pub fn validate_password(password: &str) -> bool {
    if password.is_empty() {
        return false;
    }

    u8::from(zxcvbn::zxcvbn(password, &[]).score()) > 3
}

/// Validate the provided token with the provided secret that it matches
pub fn validate_otp(secret: &str, token: Option<&String>) -> bool {
    match token {
        Some(t) => GoogleAuthenticator::new().verify_code(secret, t, 1, 0),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::validate_password;

    #[test]
    fn empty_password_is_rejected() {
        // zxcvbn 2 returned Err(BlankPassword) for this. zxcvbn 3 scores it
        // instead. Either way the password is not accepted.
        assert!(!validate_password(""));
    }

    #[test]
    fn score_threshold_matches_zxcvbn_2() {
        // Scores measured with zxcvbn 2.2.2 (the locked 2.2 line) before the
        // 3.1.2 bump. Passing is still score > 3, which is only score 4.
        assert!(!validate_password(" ")); // score 0
        assert!(!validate_password("password")); // score 0
        assert!(!validate_password("weak-pass")); // score 2
        assert!(!validate_password("Tr0ub4dour&3")); // score 2
        assert!(validate_password("strong-password-123!")); // score 4
        assert!(validate_password("correcthorsebatterystaple")); // score 4
    }
}
