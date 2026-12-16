#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthDecision {
    Allowed,
    Unauthorized,
}

pub fn bearer_from(header: &str) -> Option<&str> {
    let (scheme, token) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn authorize(
    required: bool,
    expected: Option<&str>,
    authorization: Option<&str>,
    x_api_key: Option<&str>,
) -> AuthDecision {
    if !required {
        return AuthDecision::Allowed;
    }
    let Some(expected) = expected.filter(|k| !k.is_empty()) else {
        return AuthDecision::Unauthorized;
    };
    let bearer_ok = authorization
        .and_then(bearer_from)
        .map(|token| constant_time_eq(token.as_bytes(), expected.as_bytes()))
        .unwrap_or(false);
    let header_ok = x_api_key
        .map(|token| constant_time_eq(token.trim().as_bytes(), expected.as_bytes()))
        .unwrap_or(false);
    if bearer_ok || header_ok {
        AuthDecision::Allowed
    } else {
        AuthDecision::Unauthorized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_allows_everything() {
        assert_eq!(authorize(false, None, None, None), AuthDecision::Allowed);
        assert_eq!(authorize(false, None, Some("Bearer x"), None), AuthDecision::Allowed);
    }

    #[test]
    fn enabled_requires_matching_key() {
        let key = "fsk_test_key";
        assert_eq!(
            authorize(true, Some(key), Some("Bearer fsk_test_key"), None),
            AuthDecision::Allowed
        );
        assert_eq!(authorize(true, Some(key), Some("bearer fsk_test_key"), None), AuthDecision::Allowed);
        assert_eq!(authorize(true, Some(key), None, Some(key)), AuthDecision::Allowed);
        assert_eq!(authorize(true, Some(key), Some("Bearer wrong"), None), AuthDecision::Unauthorized);
        assert_eq!(authorize(true, Some(key), None, Some("wrong")), AuthDecision::Unauthorized);
        assert_eq!(authorize(true, Some(key), None, None), AuthDecision::Unauthorized);
    }

    #[test]
    fn enabled_without_stored_key_denies() {
        assert_eq!(authorize(true, None, Some("Bearer anything"), None), AuthDecision::Unauthorized);
        assert_eq!(authorize(true, Some(""), None, Some("")), AuthDecision::Unauthorized);
    }

    #[test]
    fn constant_time_eq_handles_lengths() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
