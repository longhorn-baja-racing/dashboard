//! The Central's WiFi pit-link HTTP server (firmware `link_wifi_esp.c`):
//! `GET /logs` lists session files ("name size" lines) and
//! `GET /logs/<name>` downloads one. Only GETs: nothing is changed on the car.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

use serde::Serialize;

/// The ESP32 soft access point's default address.
pub const DEFAULT_HOST: &str = "192.168.4.1";
/// `CONFIG_LBR_WIFI_STREAM_PORT`.
pub const STREAM_PORT: u16 = 5760;

#[derive(Debug, Clone, Serialize)]
pub struct RemoteLog {
    pub name: String,
    pub size: u64,
}

fn get(host: &str, path: &str, mut sink: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let addr = (host, 80)
        .to_socket_addrs()
        .map_err(|e| format!("{host}: {e}"))?
        .next()
        .ok_or_else(|| format!("{host}: no address"))?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("Could not reach the Central at {host}: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok();
    write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").map_err(|e| e.to_string())?;
    let mut r = BufReader::new(s);
    let mut line = String::new();
    r.read_line(&mut line).map_err(|e| e.to_string())?;
    let code = line.split_whitespace().nth(1).unwrap_or("");
    if code != "200" {
        return Err(format!("the Central answered {}", line.trim()));
    }
    let mut chunked = false;
    loop {
        line.clear();
        r.read_line(&mut line).map_err(|e| e.to_string())?;
        let l = line.trim();
        if l.is_empty() {
            break;
        }
        if l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        }
    }
    let mut buf = vec![0u8; 16 * 1024];
    if chunked {
        loop {
            line.clear();
            r.read_line(&mut line).map_err(|e| e.to_string())?;
            let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or("0"), 16)
                .map_err(|_| "bad chunk header".to_string())?;
            if size == 0 {
                break;
            }
            let mut left = size;
            while left > 0 {
                let n = r.read(&mut buf[..left.min(16 * 1024)]).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("connection closed mid-download".into());
                }
                sink(&buf[..n])?;
                left -= n;
            }
            line.clear();
            r.read_line(&mut line).map_err(|e| e.to_string())?;
        }
    } else {
        loop {
            let n = r.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            sink(&buf[..n])?;
        }
    }
    Ok(())
}

pub fn list_logs(host: &str) -> Result<Vec<RemoteLog>, String> {
    let mut body = Vec::new();
    get(host, "/logs", |b| {
        body.extend_from_slice(b);
        Ok(())
    })?;
    Ok(String::from_utf8_lossy(&body)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let name = it.next()?.to_string();
            let size = it.next()?.parse().ok()?;
            Some(RemoteLog { name, size })
        })
        .collect())
}

/// Download a session file to `dest` (never overwriting an existing file).
pub fn download_log(host: &str, name: &str, dest: &Path, mut progress: impl FnMut(u64)) -> Result<u64, String> {
    if name.contains('/') || name.contains("..") {
        return Err("invalid log name".into());
    }
    let mut f = std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut total = 0u64;
    let result = get(host, &format!("/logs/{name}"), |b| {
        f.write_all(b).map_err(|e| e.to_string())?;
        total += b.len() as u64;
        progress(total);
        Ok(())
    });
    if result.is_err() {
        drop(f);
        let _ = std::fs::remove_file(dest);
    }
    result.map(|_| total)
}
