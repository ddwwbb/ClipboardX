//! Short-lived loopback-only bridge from a desktop browser camera to the offline QR decoder.
use cbx_domain::authenticator::{SecretInput, TokenError, TokenScanner};
use rand::Rng;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const PAGE: &str = include_str!("../assets/token_scan.html");
const MAX_FRAME: usize = 2 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(120);

struct Scan {
    socket: TcpListener,
    host: String,
    key: SecretInput,
}

pub fn open() -> Result<Box<dyn TokenScanner>, TokenError> {
    let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| TokenError::Camera)?;
    socket
        .set_nonblocking(true)
        .map_err(|_| TokenError::Camera)?;
    let host = socket
        .local_addr()
        .map_err(|_| TokenError::Camera)?
        .to_string();
    let mut random = Zeroizing::new([0u8; 32]);
    rand::rng().fill_bytes(&mut *random);
    Ok(Box::new(Scan {
        socket,
        host,
        key: Zeroizing::new(hex::encode(random.as_slice())),
    }))
}

impl TokenScanner for Scan {
    fn url(&self) -> String {
        format!("http://{}/#{}", self.host, self.key.as_str())
    }
    fn scan(self: Box<Self>, cancel: &AtomicBool) -> Result<SecretInput, TokenError> {
        let limit = Instant::now() + DEADLINE;
        while !cancel.load(Ordering::Acquire) && Instant::now() < limit {
            match self.socket.accept() {
                Ok((mut stream, addr)) if addr.ip().is_loopback() => {
                    if let Ok(Some(result)) = self.handle(&mut stream, limit, cancel) {
                        return result;
                    }
                }
                Err(e) if e.kind() != std::io::ErrorKind::WouldBlock => {
                    return Err(TokenError::Camera);
                }
                _ => std::thread::sleep(Duration::from_millis(25)),
            }
        }
        Err(TokenError::Camera)
    }
}

fn reply(stream: &mut TcpStream, content: &str, body: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {content}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nPermissions-Policy: camera=(self), microphone=()\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; media-src 'self' blob:; frame-ancestors 'none'; form-action 'none'; base-uri 'none'\r\n\r\n{body}",
        body.len()
    )
}

impl Scan {
    fn handle(
        &self,
        stream: &mut TcpStream,
        limit: Instant,
        cancel: &AtomicBool,
    ) -> std::io::Result<Option<Result<SecretInput, TokenError>>> {
        let deadline = limit.min(Instant::now() + Duration::from_secs(3));
        stream.set_read_timeout(Some(Duration::from_millis(400)))?;
        stream.set_write_timeout(Some(Duration::from_millis(400)))?;
        let mut buf = Zeroizing::new(Vec::new());
        let mut chunk = Zeroizing::new([0u8; 8192]);
        let mut read = |buf: &mut Vec<u8>| -> std::io::Result<()> {
            if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            let n = stream.read(&mut *chunk)?;
            if n == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            buf.extend_from_slice(&chunk[..n]);
            Ok(())
        };
        let offset = loop {
            read(&mut buf)?;
            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break end + 4;
            }
            if buf.len() > 8192 {
                return Ok(None);
            }
        };
        let Ok(head) = std::str::from_utf8(&buf[..offset]) else {
            return Ok(None);
        };
        let field = |name: &str| {
            let mut values = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .filter(|(k, _)| k.eq_ignore_ascii_case(name));
            let value = values.next()?.1.trim();
            values.next().is_none().then_some(value)
        };
        if field("host") != Some(self.host.as_str()) {
            return Ok(None);
        }
        if head.starts_with("GET / HTTP/1.1\r\n") {
            reply(stream, "text/html", PAGE)?;
            return Ok(None);
        }
        if field("origin").and_then(|s| s.strip_prefix("http://")) != Some(&self.host)
            || !crate::lan_drop::constant_time_token_eq(
                field("x-cbx").unwrap_or_default().as_bytes(),
                self.key.as_bytes(),
            )
        {
            return Ok(None);
        }
        if head.starts_with("POST /stop HTTP/1.1\r\n") {
            reply(stream, "text/plain", "stop")?;
            return Ok(Some(Err(TokenError::Camera)));
        }
        if !head.starts_with("POST /scan HTTP/1.1\r\n")
            || field("content-type") != Some("image/jpeg")
        {
            return Ok(None);
        }
        let Some(len) = field("content-length")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| (1..=MAX_FRAME).contains(n))
        else {
            return Ok(None);
        };
        while buf.len() < offset + len {
            read(&mut buf)?;
        }
        if buf.len() != offset + len || cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        if let Ok(mut codes) = cbx_storage::authenticator::scan_image(&buf[offset..])
            && codes.len() == 1
            && let Some(code) = codes.pop()
        {
            if let Err(error) = cbx_storage::authenticator::validate_scanned_uri(&code) {
                reply(stream, "text/plain", "invalid")?;
                return Ok(Some(Err(error)));
            }
            reply(stream, "text/plain", "ok")?;
            return Ok(Some(Ok(code)));
        }
        reply(stream, "text/plain", "again")?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_scanner_requires_ticket_and_accepts_real_qr() -> Result<(), Box<dyn std::error::Error>>
    {
        let sample = "otpauth://totp/Test?secret=JBSWY3DPEHPK3PXP";
        let (reply, result) = scan_sample(sample)?;
        assert!(reply.ends_with("ok"));
        assert!(result.is_ok_and(|text| *text == sample));
        Ok(())
    }

    #[test]
    fn camera_does_not_report_success_for_invalid_google_export()
    -> Result<(), Box<dyn std::error::Error>> {
        let (reply, result) = scan_sample("otpauth-migration://offline?data=not!base64")?;
        assert!(
            reply.ends_with("invalid"),
            "invalid export reported as scanned"
        );
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn multi_account_camera_frame_reaches_preview_before_persistence()
    -> Result<(), Box<dyn std::error::Error>> {
        check_multi_account_camera_frame(1)
    }

    #[test]
    fn google_v2_camera_frame_reaches_preview_before_persistence()
    -> Result<(), Box<dyn std::error::Error>> {
        check_multi_account_camera_frame(2)
    }

    fn check_multi_account_camera_frame(version: u8) -> Result<(), Box<dyn std::error::Error>> {
        use cbx_domain::authenticator::{TokenCommand, TokenStore};
        use cbx_storage::{OsSecretStore, authenticator::LocalTokens};
        // Two synthetic TOTP entries, a single page and unpadded Base64.
        let mut payload = b"\x0a\x15\x0a\x0a0123456789\x12\x01A\x20\x01\x28\x01\x30\x02\
                        \x0a\x15\x0a\x0aabcdefghij\x12\x01B\x20\x01\x28\x01\x30\x02\
                        \x10"
            .to_vec();
        payload.extend_from_slice(&[version, 0x18, 1, 0x28, 9]);
        let data = cbx_domain::encode_base64_standard(&payload);
        assert!(data.ends_with('='));
        let sample = format!(
            "otpauth-migration://offline?data={}",
            data.trim_end_matches('=')
        );
        let (reply, result) = scan_sample(&sample)?;
        assert_eq!(result.as_ref().map(|_| ()), Ok(()));
        assert!(reply.ends_with("ok"));
        let input = result.map_err(|_| "QR not accepted")?;
        let dir = std::env::temp_dir().join(format!("cbx-scan-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir)?;
        let mut store = LocalTokens::device(
            &dir,
            std::sync::Arc::new(OsSecretStore::local_file_only(&dir)),
        );
        assert_eq!(store.execute(TokenCommand::Inspect), Ok(()));
        assert_eq!(
            store.execute(TokenCommand::Preview {
                label: String::new(),
                input
            }),
            Ok(())
        );
        assert_eq!(store.preview().labels, ["A", "B"]);
        assert!(store.rows(60).is_empty());
        assert!(std::fs::read_dir(&dir)?.next().is_none());
        assert_eq!(store.execute(TokenCommand::Confirm), Ok(()));
        assert_eq!(store.rows(60).len(), 2);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    type ScanResponse = (String, Result<SecretInput, TokenError>);

    fn scan_sample(sample: &str) -> Result<ScanResponse, Box<dyn std::error::Error>> {
        let scanner = open().map_err(|_| "bind")?;
        let url = scanner.url();
        let (base, key) = url.split_once("/#").ok_or("fragment")?;
        let addr = base.trim_start_matches("http://");
        assert!(addr.starts_with("127.0.0.1:"));
        let image = crate::encode_qr_code(sample.as_bytes())?.to_rgba_png_bytes(8)?;
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92)
            .encode_image(&image::load_from_memory(&image)?.into_rgb8())?;
        let stop = AtomicBool::new(false);
        std::thread::scope(
            |scope| -> Result<ScanResponse, Box<dyn std::error::Error>> {
                let worker = scope.spawn(|| scanner.scan(&stop));
                let send = |key: &str| -> std::io::Result<String> {
                    let mut stream = TcpStream::connect(addr)?;
                    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                    write!(
                        stream,
                        "POST /scan HTTP/1.1\r\nHost: {addr}\r\nOrigin: {base}\r\nX-CBX: {key}\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                        jpeg.len()
                    )?;
                    stream.write_all(&jpeg)?;
                    let mut answer = String::new();
                    stream.read_to_string(&mut answer)?;
                    Ok(answer)
                };
                let denied = send("wrong");
                let accepted = send(key);
                stop.store(true, Ordering::Release);
                let result = worker.join().map_err(|_| "worker")?;
                assert!(!denied.is_ok_and(|s| s.ends_with("ok")));
                assert!(TcpListener::bind(addr).is_ok());
                Ok((accepted?, result))
            },
        )
    }
}
