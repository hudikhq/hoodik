use idna::AsciiDenyList;
use regex::Regex;
use std::net::IpAddr;
use std::sync::LazyLock;

// HTML5 email check, same split and patterns as validr 0.3.1.
// Non-ASCII domains go through idna 1 with the URL deny list. That rejects
// Punycode labels which decode to plain ASCII (RUSTSEC-2024-0421). idna 0.2
// accepted them.

static EMAIL_USER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?i)[a-z0-9.!#$%&'*+/=?^_`{|}~-]+\z").expect("email user pattern")
});

static EMAIL_DOMAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)*$",
    )
    .expect("email domain pattern")
});

static EMAIL_LITERAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[([A-f0-9:\.]+)\]\z").expect("email literal pattern"));

pub(crate) fn validate_email(value: &str) -> bool {
    if value.is_empty() || !value.contains('@') {
        return false;
    }

    let Some((user_part, domain_part)) = value.rsplit_once('@') else {
        return false;
    };

    if !EMAIL_USER_RE.is_match(user_part) {
        return false;
    }

    if validate_domain_part(domain_part) {
        return true;
    }

    match idna::domain_to_ascii_cow(domain_part.as_bytes(), AsciiDenyList::URL) {
        Ok(ascii) => validate_domain_part(ascii.as_ref()),
        Err(_) => false,
    }
}

fn validate_domain_part(domain_part: &str) -> bool {
    if EMAIL_DOMAIN_RE.is_match(domain_part) {
        return true;
    }

    match EMAIL_LITERAL_RE.captures(domain_part) {
        Some(caps) => caps
            .get(1)
            .is_some_and(|cap| cap.as_str().parse::<IpAddr>().is_ok()),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::validate_email;

    fn table() -> Vec<(&'static str, bool)> {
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
    fn django_table() {
        for (input, expected) in table() {
            assert_eq!(
                validate_email(input),
                expected,
                "email `{input}` was not classified correctly"
            );
        }
    }

    #[test]
    fn punycode_that_decodes_to_ascii_is_rejected() {
        // validr 0.3.1 accepted this. idna 1 does not (RUSTSEC-2024-0421).
        assert!(!validate_email("spoof@xn--example-.org"));
    }
}
