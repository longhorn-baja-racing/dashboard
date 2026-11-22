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
    let mut length: Option<u64> = None;
    loop {
        line.clear();
        if r.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Err("the connection closed before the response headers ended".into());
        }
        let l = line.trim().to_ascii_lowercase();
        if l.is_empty() {
            break;
        }
        if l.starts_with("transfer-encoding:") && l.contains("chunked") {
            chunked = true;
        }
        if let Some(v) = l.strip_prefix("content-length:") {
            length = v.trim().parse().ok();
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
        let mut got = 0u64;
        loop {
            let n = r.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            got += n as u64;
            sink(&buf[..n])?;
        }
        if length.is_some_and(|want| got != want) {
            return Err(format!("the transfer ended early ({got} of {} bytes)", length.unwrap()));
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

/// Download a session file to `dest`; a failed download leaves no partial file.
pub fn download_log(host: &str, name: &str, dest: &Path, mut progress: impl FnMut(u64)) -> Result<u64, String> {
    if name.contains('/') || name.contains("..") {
        return Err("invalid log name".into());
    }
    // Write next to the destination and replace it only when the download is
    // complete, so a failure never touches an existing file (the save dialog
    // already asked before replacing it).
    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let mut f = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut total = 0u64;
    let result = get(host, &format!("/logs/{name}"), |b| {
        f.write_all(b).map_err(|e| e.to_string())?;
        total += b.len() as u64;
        progress(total);
        Ok(())
    })
    .and_then(|_| f.sync_all().map_err(|e| e.to_string()));
    drop(f);
    match result {
        Ok(()) => std::fs::rename(&part, dest).map(|_| total).map_err(|e| format!("{}: {e}", dest.display())),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_download_keeps_the_existing_file() {
        let dir = std::env::temp_dir().join(format!("lbr-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("old.lbrlog");
        std::fs::write(&dest, b"keep me").unwrap();
        // Nothing listens on port 80 of this address, so the request fails.
        let r = download_log("127.0.0.2", "00000001.lbrlog", &dest, |_| {});
        assert!(r.is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"keep me");
        assert!(!dir.join("old.lbrlog.part").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn log_names_cannot_escape_the_logs_folder() {
        let dest = std::env::temp_dir().join("lbr-never-written.lbrlog");
        assert!(download_log("127.0.0.2", "../config", &dest, |_| {}).is_err());
        assert!(!dest.exists());
    }
}
