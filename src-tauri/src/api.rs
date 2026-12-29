use crate::error::AppError;
use crate::quota::Quota;
use reqwest::{header, Client, Response, StatusCode};
use std::time::Duration;

pub const BASE_URL: &str = "https://api.neuralwatt.com";
const RETRY_AFTER: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 3000 });
const MAX_WAIT: Duration = Duration::from_secs(10);

/// Neuralwatt allows one request per second for the whole account: another tool reading
/// the quota at the same moment is enough to be refused, so one refusal is not an error.
pub async fn fetch_quota(client: &Client, base: &str, key: &str) -> Result<Quota, AppError> {
    let mut reply = send(client, base, key).await?;
    if reply.status() == StatusCode::TOO_MANY_REQUESTS {
        let header = reply.headers().get(header::RETRY_AFTER);
        if let Some(wait) = retry_wait(header.and_then(|h| h.to_str().ok())) {
            tokio::time::sleep(wait).await;
            reply = send(client, base, key).await?;
        }
    }
    match reply.status() {
        s if s.is_success() => reply.json().await.map_err(|e| {
            if e.is_decode() {
                AppError::UnexpectedReply
            } else {
                AppError::Unreachable
            }
        }),
        StatusCode::UNAUTHORIZED => Err(AppError::InvalidKey),
        StatusCode::TOO_MANY_REQUESTS => Err(AppError::RateLimited),
        s => Err(AppError::Server { status: s.as_u16() }),
    }
}

async fn send(client: &Client, base: &str, key: &str) -> Result<Response, AppError> {
    client
        .get(format!("{base}/v1/quota"))
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| {
            if e.is_builder() {
                AppError::InvalidKey
            } else {
                AppError::Unreachable
            }
        })
}

/// `None` when the wait is too long: the next refresh will do.
fn retry_wait(header: Option<&str>) -> Option<Duration> {
    let asked = header
        .and_then(|h| h.parse().ok())
        .map_or(RETRY_AFTER, Duration::from_secs);
    (asked <= MAX_WAIT).then_some(asked.max(RETRY_AFTER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    /// Serves these HTTP replies in turn; returns the outcome and the requests received.
    fn serve(replies: &'static [(&str, &str)]) -> (Result<Quota, AppError>, Vec<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let base = format!("http://{address}");
        let server = std::thread::spawn(move || {
            let answer = |(head, body): &(&str, &str)| {
                let (mut socket, _) = listener.accept().unwrap();
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).unwrap();
                let length = body.len();
                write!(
                    socket,
                    "HTTP/1.1 {head}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
                )
                .unwrap();
                String::from_utf8_lossy(&buf[..n]).into_owned()
            };
            replies.iter().map(answer).collect()
        });
        let client = Client::builder().no_proxy().build().unwrap();
        let result = tauri::async_runtime::block_on(fetch_quota(&client, &base, "sk-test"));
        // Frees a server still waiting for a request that never came.
        for _ in replies {
            let _ = TcpStream::connect(address);
        }
        (result, server.join().unwrap())
    }

    const QUOTA: &str = r#"{"subscription":null,"daily_free_energy":null}"#;

    #[test]
    fn sends_key_and_reads_quota() {
        let (result, requests) = serve(&[("200 OK", QUOTA)]);
        assert!(result.unwrap().subscription.is_none());
        assert!(requests[0].starts_with("GET /v1/quota "));
        assert!(requests[0]
            .to_lowercase()
            .contains("authorization: bearer sk-test"));
    }

    #[test]
    fn maps_errors() {
        for (reply, error) in [
            (&[("401 Unauthorized", "")], AppError::InvalidKey),
            (&[("503 Down", "")], AppError::Server { status: 503 }),
            (&[("200 OK", "<html>")], AppError::UnexpectedReply),
        ] {
            assert_eq!(serve(reply).0.err(), Some(error));
        }
    }

    #[test]
    fn a_passing_refusal_goes_unnoticed() {
        assert!(serve(&[("429 Too Many", ""), ("200 OK", QUOTA)]).0.is_ok());
    }

    #[test]
    fn a_second_refusal_is_reported() {
        let (result, _) = serve(&[("429 Too Many", ""), ("429 Too Many", "")]);
        assert_eq!(result.err(), Some(AppError::RateLimited));
    }

    #[test]
    fn a_long_wait_is_left_to_the_next_refresh() {
        // The server stops after one reply: a retry would end as `Unreachable`.
        let (result, _) = serve(&[("429 Too Many\r\nretry-after: 60", "")]);
        assert_eq!(result.err(), Some(AppError::RateLimited));
    }

    #[test]
    fn follows_the_requested_wait() {
        assert_eq!(retry_wait(None), Some(RETRY_AFTER));
        assert_eq!(retry_wait(Some("0")), Some(RETRY_AFTER));
        assert_eq!(retry_wait(Some("7")), Some(Duration::from_secs(7)));
        assert_eq!(retry_wait(Some("60")), None);
        assert_eq!(
            retry_wait(Some("Wed, 21 Oct 2026 07:28:00 GMT")),
            Some(RETRY_AFTER)
        );
    }
}
