//! The proxy as the programs and libraries find it in the environment.

/// The address for `http_proxy`; none without a server.
pub fn address(server: &str, user: &str, password: &str) -> Option<String> {
    let server = server.trim();
    let server = server.strip_prefix("http://").unwrap_or(server);
    if server.is_empty() {
        return None;
    }
    let account = if user.is_empty() { String::new() } else { format!("{}:{}@", coded(user), coded(password)) };
    Some(format!("http://{account}{server}"))
}

fn coded(text: &str) -> String {
    let code = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(code).collect()
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn with_and_without_an_account() {
        assert_eq!(address(" ", "a", "b"), None);
        assert_eq!(address("box:3128", "", "b").unwrap(), "http://box:3128");
        assert_eq!(address("http://box:3128", "a", "b@/").unwrap(), "http://a:b%40%2F@box:3128");
    }
}
