//! Protocol negotiation shared by the external gateway and local stdio bridge.
pub(crate) fn negotiate(requested: &str) -> Option<&'static str> {
    match requested {
        "" => None,
        "2025-03-26" => Some("2025-03-26"),
        _ => Some("2025-06-18"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_a_supported_revision_to_new_clients() {
        assert_eq!(negotiate("2025-11-25"), Some("2025-06-18"));
        assert_eq!(negotiate("2025-03-26"), Some("2025-03-26"));
        assert_eq!(negotiate("2025-06-18"), Some("2025-06-18"));
        assert_eq!(negotiate(""), None);
    }
}
