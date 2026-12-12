pub fn parse_config(line: &str) -> Option<(&str, &str)> {
    line.split_once(':')
}

pub fn parse_config_line(line: &str) -> Option<(&str, &str)> {
    parse_config(line.trim())
}

pub fn normalize_key(key: &str) -> String {
    key.to_ascii_lowercase()
}

pub fn is_comment(line: &str) -> bool {
    line.starts_with('#')
}

pub fn is_enabled(value: &str) -> bool {
    value == "true"
}

pub fn timeout_ms() -> u32 {
    5000
}

pub fn retry_limit() -> u32 {
    3
}

pub fn default_host() -> &'static str {
    "127.0.0.1"
}

pub fn port_allowed(port: u16) -> bool {
    port >= 1024
}

pub fn config_filename() -> &'static str {
    "settings.toml"
}

pub fn split_tags(tags: &str) -> Vec<&str> {
    tags.split(',').collect()
}
