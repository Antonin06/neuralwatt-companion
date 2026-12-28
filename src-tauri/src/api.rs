use crate::error::AppError;
use crate::quota::Quota;
use reqwest::{Client, StatusCode};

pub const BASE_URL: &str = "https://api.neuralwatt.com";

pub async fn fetch_quota(client: &Client, base: &str, key: &str) -> Result<Quota, AppError> {
    let reply = client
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
        })?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Serves a single HTTP reply; returns the outcome and the request received.
    fn call(status: &str, body: &'static str) -> (Result<Quota, AppError>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).unwrap();
            socket.write_all(head.as_bytes()).unwrap();
            socket.write_all(body.as_bytes()).unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        let client = Client::builder().no_proxy().build().unwrap();
        let result = tauri::async_runtime::block_on(fetch_quota(&client, &base, "sk-test"));
        (result, server.join().unwrap())
    }

    #[test]
    fn sends_key_and_reads_quota() {
        let (result, request) = call(
            "200 OK",
            r#"{"subscription":null,"daily_free_energy":null}"#,
        );
        assert!(result.unwrap().subscription.is_none());
        assert!(request.starts_with("GET /v1/quota "));
        assert!(request
            .to_lowercase()
            .contains("authorization: bearer sk-test"));
    }

    #[test]
    fn maps_errors() {
        assert_eq!(
            call("401 Unauthorized", "").0.err(),
            Some(AppError::InvalidKey)
        );
        assert_eq!(
            call("429 Too Many", "").0.err(),
            Some(AppError::RateLimited)
        );
        assert_eq!(
            call("503 Down", "").0.err(),
            Some(AppError::Server { status: 503 })
        );
        assert_eq!(
            call("200 OK", "<html>").0.err(),
            Some(AppError::UnexpectedReply)
        );
    }
}
