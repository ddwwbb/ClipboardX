//! HTTPS transport helper with OS root certificates and proxy-to-direct fallback.

use std::error::Error as StdError;
use std::time::Duration;

use cbx_model::UpdaterError;
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body, Error as UreqError, Proxy};

const STREAMING_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const STREAMING_RECV_RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
const STREAMING_IDLE_READ_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy)]
enum RequestTimeouts {
    /// Overall budget for small metadata / manifest fetches.
    Global(Duration),
    /// Per-phase handshake budgets plus per-read idle timeout for large artifact downloads.
    Streaming {
        connect: Duration,
        recv_response: Duration,
        per_read: Duration,
    },
}

/// Builds a blocking HTTPS agent using OS root certificates, either honoring OS/environment
/// proxies or bypassing them for direct fallback.
fn build_agent(timeouts: RequestTimeouts, user_agent: &str, use_proxy: bool) -> Agent {
    build_agent_inner(timeouts, user_agent, use_proxy, true)
}

fn build_agent_inner(
    timeouts: RequestTimeouts,
    user_agent: &str,
    use_proxy: bool,
    https_only: bool,
) -> Agent {
    let tls_config = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let proxy = if use_proxy {
        Proxy::try_from_env()
    } else {
        None
    };

    let builder = Agent::config_builder()
        .https_only(https_only)
        .user_agent(user_agent)
        .tls_config(tls_config)
        .proxy(proxy);

    let builder = match timeouts {
        RequestTimeouts::Global(timeout) => builder
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(timeout)),
        RequestTimeouts::Streaming {
            connect,
            recv_response,
            per_read,
        } => builder
            .timeout_resolve(Some(connect))
            .timeout_connect(Some(connect))
            .timeout_send_request(Some(connect))
            .timeout_recv_response(Some(recv_response))
            .timeout_per_read(Some(per_read))
            .timeout_per_write(Some(connect)),
    };

    builder.build().into()
}

/// Executes an HTTPS GET request with an overall timeout using OS/environment proxy settings first,
/// falling back to direct (no-proxy) transport when a proxy or connection path fails.
pub fn send_get_with_fallback(
    timeout: Duration,
    user_agent: &str,
    url: &str,
    accept_header: Option<&str>,
) -> Result<Response<Body>, UpdaterError> {
    send_get_with_timeouts(
        RequestTimeouts::Global(timeout),
        user_agent,
        url,
        accept_header,
    )
}

/// Executes an HTTPS GET request for streaming large release downloads, using per-phase connect
/// and response-header budgets plus a per-read idle timeout instead of a global wall-clock cap.
pub fn send_get_streaming_with_fallback(
    user_agent: &str,
    url: &str,
    accept_header: Option<&str>,
) -> Result<Response<Body>, UpdaterError> {
    send_get_with_timeouts(
        RequestTimeouts::Streaming {
            connect: STREAMING_CONNECT_TIMEOUT,
            recv_response: STREAMING_RECV_RESPONSE_TIMEOUT,
            per_read: STREAMING_IDLE_READ_TIMEOUT,
        },
        user_agent,
        url,
        accept_header,
    )
}

fn send_get_with_timeouts(
    timeouts: RequestTimeouts,
    user_agent: &str,
    url: &str,
    accept_header: Option<&str>,
) -> Result<Response<Body>, UpdaterError> {
    let trimmed = url.trim();
    if !trimmed.to_ascii_lowercase().starts_with("https://") {
        return Err(UpdaterError::Network(
            "update endpoint must use HTTPS".to_owned(),
        ));
    }

    let first_agent = build_agent(timeouts, user_agent, true);
    match send_once(&first_agent, trimmed, accept_header) {
        Ok(resp) => Ok(resp),
        Err(first_err) => {
            let should_retry_direct = is_retryable_transport_error(&first_err);
            let first_summary = format_http_error(&first_err);
            tracing::warn!(url = %trimmed, error = %first_summary, "primary update request failed");

            if should_retry_direct {
                let direct_agent = build_agent(timeouts, user_agent, false);
                match send_once(&direct_agent, trimmed, accept_header) {
                    Ok(resp) => return Ok(resp),
                    Err(second_err) => {
                        let second_summary = format_http_error(&second_err);
                        tracing::warn!(
                            url = %trimmed,
                            error = %second_summary,
                            "direct fallback request failed"
                        );
                        return Err(UpdaterError::Network(second_summary));
                    }
                }
            }

            Err(UpdaterError::Network(first_summary))
        }
    }
}

fn send_once(
    agent: &Agent,
    url: &str,
    accept_header: Option<&str>,
) -> Result<Response<Body>, UreqError> {
    let mut req = agent.get(url);
    if let Some(accept) = accept_header {
        req = req.header("Accept", accept);
    }
    req.call()
}

fn is_retryable_transport_error(err: &UreqError) -> bool {
    matches!(
        err,
        UreqError::Timeout(_)
            | UreqError::ConnectionFailed
            | UreqError::HostNotFound
            | UreqError::ConnectProxyFailed(_)
            | UreqError::InvalidProxyUrl
            | UreqError::Io(_)
    )
}

/// Formats a concise diagnostic error description extracting root-cause details from `source()`.
pub fn format_http_error(err: &UreqError) -> String {
    match err {
        UreqError::StatusCode(code) => format!("HTTP {code}"),
        UreqError::Timeout(_) => "request timed out".to_owned(),
        UreqError::ConnectionFailed => "connection failed".to_owned(),
        _ => {
            let mut root_cause = String::new();
            let mut current: Option<&dyn StdError> = err.source();
            while let Some(cause) = current {
                root_cause = cause.to_string();
                current = cause.source();
            }
            if !root_cause.is_empty() {
                root_cause
            } else {
                err.to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_https_endpoints_before_network_io() {
        let res = send_get_with_fallback(
            Duration::from_secs(5),
            "ClipboardX-Test",
            "http://example.com/manifest.json",
            None,
        );
        assert!(matches!(res, Err(UpdaterError::Network(_))));

        let stream_res = send_get_streaming_with_fallback(
            "ClipboardX-Test",
            "http://example.com/release.zip",
            None,
        );
        assert!(matches!(stream_res, Err(UpdaterError::Network(_))));
    }

    #[test]
    fn streaming_timeouts_allow_steady_slow_body_beyond_per_read_and_abort_on_stall() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            return;
        };
        let Ok(addr) = listener.local_addr() else {
            return;
        };

        let server = thread::spawn(move || {
            for idx in 0..3 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req_buf = [0u8; 512];
                let _ = stream.read(&mut req_buf);
                let header = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\n";
                if stream.write_all(header.as_bytes()).is_err() {
                    continue;
                }
                let _ = stream.flush();
                if idx < 2 {
                    // Trickle 5 bytes over ~750ms (150ms per byte): longer than 400ms global budget,
                    // shorter than 400ms per-read idle timeout.
                    for &b in b"hello" {
                        thread::sleep(Duration::from_millis(150));
                        if stream.write_all(&[b]).is_err() {
                            break;
                        }
                        let _ = stream.flush();
                    }
                } else {
                    // Stall longer than the 250ms per-read idle timeout after sending 1 byte.
                    let _ = stream.write_all(b"x");
                    let _ = stream.flush();
                    thread::sleep(Duration::from_millis(600));
                }
            }
        });

        let url = format!("http://{addr}/asset.bin");

        // 1. Global 400ms timeout cuts off the 750ms steady stream.
        let global_agent = build_agent_inner(
            RequestTimeouts::Global(Duration::from_millis(400)),
            "ClipboardX-Test",
            false,
            false,
        );
        let global_body_res = send_once(&global_agent, &url, None).and_then(|mut resp| {
            let mut out = Vec::new();
            resp.body_mut()
                .as_reader()
                .read_to_end(&mut out)
                .map(|_| out)
                .map_err(UreqError::Io)
        });
        assert!(
            global_body_res.is_err(),
            "global timeout should fail when total transfer exceeds budget"
        );

        // 2. Streaming timeout with 400ms per-read idle budget completes the 750ms steady stream.
        let streaming_agent = build_agent_inner(
            RequestTimeouts::Streaming {
                connect: Duration::from_secs(2),
                recv_response: Duration::from_secs(2),
                per_read: Duration::from_millis(400),
            },
            "ClipboardX-Test",
            false,
            false,
        );
        let resp_res = send_once(&streaming_agent, &url, None);
        assert!(resp_res.is_ok(), "streaming request should succeed");
        if let Ok(mut resp) = resp_res {
            let mut out = Vec::new();
            assert!(resp.body_mut().as_reader().read_to_end(&mut out).is_ok());
            assert_eq!(out.as_slice(), b"hello");
        }

        // 3. Streaming timeout with 250ms per-read idle budget aborts when server stalls for 600ms.
        let stall_agent = build_agent_inner(
            RequestTimeouts::Streaming {
                connect: Duration::from_secs(2),
                recv_response: Duration::from_secs(2),
                per_read: Duration::from_millis(250),
            },
            "ClipboardX-Test",
            false,
            false,
        );
        let stall_res = send_once(&stall_agent, &url, None).and_then(|mut r| {
            let mut buf = Vec::new();
            r.body_mut()
                .as_reader()
                .read_to_end(&mut buf)
                .map(|_| buf)
                .map_err(UreqError::Io)
        });
        assert!(
            stall_res.is_err(),
            "stalled download must fail when idle exceeds per-read timeout"
        );

        let _ = server.join();
    }

    #[test]
    fn formats_status_timeout_and_connection_errors_consistently() {
        assert_eq!(format_http_error(&UreqError::StatusCode(404)), "HTTP 404");
        assert_eq!(
            format_http_error(&UreqError::ConnectionFailed),
            "connection failed"
        );
        assert!(is_retryable_transport_error(&UreqError::ConnectionFailed));
        assert!(!is_retryable_transport_error(&UreqError::StatusCode(404)));
    }
}
