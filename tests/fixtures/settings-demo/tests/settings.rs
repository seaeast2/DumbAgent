use settings_demo::*;

#[test]
fn key_value() {
    assert_eq!(parse_config("token=a=b"), Some(("token", "a=b")));
    assert_eq!(parse_config_line("  broken  "), None);
}

#[test]
fn key_case() {
    assert_eq!(normalize_key("PrOjEcT"), "project");
}

#[test]
fn comment_marker() {
    assert!(is_comment("# a comment"));
    assert!(!is_comment("/usr/local"));
}

#[test]
fn boolean_token() {
    assert!(is_enabled("true"));
    assert!(!is_enabled("yes"));
}

#[test]
fn timeout_default() {
    assert_eq!(timeout_ms(), 5000);
}

#[test]
fn retry_default() {
    assert_eq!(retry_limit(), 3);
}

#[test]
fn loopback() {
    assert_eq!(default_host(), "127.0.0.1");
}

#[test]
fn port_boundary() {
    assert!(!port_allowed(1023));
    assert!(port_allowed(1024));
}

#[test]
fn config_path() {
    assert_eq!(config_filename(), "settings.toml");
}

#[test]
fn comma_separated_tags() {
    assert_eq!(split_tags("one,two"), ["one", "two"]);
}
