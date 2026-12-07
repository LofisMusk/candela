//! Input validation and normalisation for account fields.

use crate::error::FieldError;

pub const USERNAME_MIN: usize = 3;
pub const USERNAME_MAX: usize = 32;
pub const PASSWORD_MIN: usize = 8;
/// Upper bound keeps argon2 input (and request bodies) small.
pub const PASSWORD_MAX: usize = 256;
const EMAIL_MAX: usize = 254;

/// Trims and lower-cases an email address. Validate it with [`email`] first.
pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

/// A deliberately simple syntactic check; the verification email is the real test.
pub fn email(email: &str, errors: &mut Vec<FieldError>) {
    let email = email.trim();
    let valid = email.len() <= EMAIL_MAX
        && !email.chars().any(|c| c.is_whitespace() || c.is_control())
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        });
    if !valid {
        errors.push(FieldError {
            field: "email",
            message: "must be a valid email address".into(),
        });
    }
}

/// 3–32 characters from `A-Z a-z 0-9 _ . -`, starting with a letter or digit.
pub fn username(username: &str, errors: &mut Vec<FieldError>) {
    let len = username.chars().count();
    let valid = (USERNAME_MIN..=USERNAME_MAX).contains(&len)
        && username
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if !valid {
        errors.push(FieldError {
            field: "username",
            message: format!(
                "must be {USERNAME_MIN}-{USERNAME_MAX} characters of letters, digits, `_`, `.` or `-`, starting with a letter or digit"
            ),
        });
    }
}

pub fn password(password: &str, errors: &mut Vec<FieldError>) {
    let len = password.chars().count();
    if !(PASSWORD_MIN..=PASSWORD_MAX).contains(&len) {
        errors.push(FieldError {
            field: "password",
            message: format!("must be {PASSWORD_MIN}-{PASSWORD_MAX} characters"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(f: impl Fn(&str, &mut Vec<FieldError>), value: &str) -> bool {
        let mut errors = Vec::new();
        f(value, &mut errors);
        errors.is_empty()
    }

    #[test]
    fn emails() {
        assert!(ok(email, "a@b.co"));
        assert!(ok(email, "  Trader.One+x@Example.COM "));
        for bad in [
            "", "a", "a@b", "@b.co", "a@@b.co", "a b@c.de", "a@.co", "a@b.co.",
        ] {
            assert!(!ok(email, bad), "{bad}");
        }
        assert_eq!(normalize_email(" Ab@Ex.COM "), "ab@ex.com");
    }

    #[test]
    fn usernames() {
        for good in [
            "abc",
            "Trader_1",
            "a.b-c",
            "x23456789012345678901234567890xy",
        ] {
            assert!(ok(username, good), "{good}");
        }
        for bad in [
            "ab",
            "_abc",
            "a b c",
            "abc@d",
            "zażółć",
            "x234567890123456789012345678901xy",
        ] {
            assert!(!ok(username, bad), "{bad}");
        }
    }

    #[test]
    fn passwords() {
        assert!(ok(password, "12345678"));
        assert!(!ok(password, "1234567"));
        assert!(!ok(password, &"x".repeat(257)));
        // Counted in characters, not bytes.
        assert!(ok(password, "żżżżżżżż"));
    }
}
