//! Tiny localhost HTTP client and flat-JSON readers (no dependencies).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

fn port() -> u16 {
    std::env::var("BUNNYCAST_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5310)
}

/// POST JSON to BunnyCast on this PC. Returns the response body.
pub fn post(path: &str, body: &str) -> Result<String, String> {
    request("POST", path, body)
}

fn request(method: &str, path: &str, body: &str) -> Result<String, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port()));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(250)).map_err(|_| "BunnyCast isn't running".to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(800)));
    let _ = s.set_nodelay(true);
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        port(),
        body.len()
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text.split_once("\r\n\r\n").ok_or("bad response")?;
    let code: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    if !(200..300).contains(&code) {
        return Err(json_str(body, "error").unwrap_or_else(|| format!("HTTP {code}")));
    }
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        return dechunk(body).ok_or_else(|| "bad chunked response".to_string());
    }
    Ok(body.to_string())
}

fn dechunk(mut s: &str) -> Option<String> {
    let mut out = String::new();
    loop {
        let (line, rest) = s.split_once("\r\n")?;
        let n = usize::from_str_radix(line.split(';').next()?.trim(), 16).ok()?;
        if n == 0 {
            return Some(out);
        }
        out.push_str(rest.get(..n)?);
        s = rest.get(n..)?.strip_prefix("\r\n")?;
    }
}

fn value_start<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let mut from = 0;
    while let Some(i) = json[from..].find(&needle) {
        let rest = json[from + i + needle.len()..].trim_start();
        if let Some(v) = rest.strip_prefix(':') {
            return Some(v.trim_start());
        }
        from += i + needle.len();
    }
    None
}

pub fn json_bool(json: &str, key: &str) -> Option<bool> {
    let v = value_start(json, key)?;
    if v.starts_with("true") {
        Some(true)
    } else if v.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

pub fn json_num(json: &str, key: &str) -> Option<f64> {
    let v = value_start(json, key)?;
    let end = v.find(|c: char| !(c.is_ascii_digit() || "+-.eE".contains(c))).unwrap_or(v.len());
    v[..end].parse().ok()
}

pub fn json_str(json: &str, key: &str) -> Option<String> {
    let v = value_start(json, key)?.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('?'));
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_flat_json() {
        let j = r#"{"ok":true,"file":"C:\\Saved races\\a \"b\".json","time":12.5,"loaded":false,"hide_ingame_ui_hotkey_bind": 45}"#;
        assert_eq!(json_bool(j, "ok"), Some(true));
        assert_eq!(json_bool(j, "loaded"), Some(false));
        assert_eq!(json_num(j, "time"), Some(12.5));
        assert_eq!(json_num(j, "hide_ingame_ui_hotkey_bind"), Some(45.0));
        assert_eq!(json_str(j, "file").as_deref(), Some(r#"C:\Saved races\a "b".json"#));
        assert_eq!(json_str(j, "missing"), None);
    }
    #[test]
    fn dechunks() {
        assert_eq!(dechunk("5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").as_deref(), Some("hello world"));
    }
}
