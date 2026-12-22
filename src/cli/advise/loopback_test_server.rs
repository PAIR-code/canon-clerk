// Copyright 2026 Google LLC
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Minimal zero-dependency loopback HTTP responder for hermetic `advise` GitHub issue-comment
//! unit tests.
//!
//! Architectural constraint: Canon Clerk enforces minimal supply-chain dev-dependencies and
//! deterministic offline `--locked` builds without pulling heavy HTTP mock servers (`wiremock`,
//! `httpmock`, `mockito`) into `Cargo.lock`; this bounded test double mirrors the loopback
//! fixture in `crates/canon-clerk-provider/src/github/issue_comment_tests.rs`.

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub(super) struct CapturedRequest {
    pub(super) request_line: String,
    pub(super) body: Option<Value>,
}

pub(super) struct MockResponse {
    pub(super) status: &'static str,
    pub(super) link_header: Option<String>,
    pub(super) body: String,
}

pub(super) fn mock_resp(
    status: &'static str,
    link: Option<String>,
    body: impl Into<String>,
) -> MockResponse {
    MockResponse {
        status,
        link_header: link,
        body: body.into(),
    }
}

pub(super) struct BoundedLoopbackServer {
    pub(super) addr: SocketAddr,
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl BoundedLoopbackServer {
    pub(super) fn spawn(responses: Vec<MockResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let captured = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));
        let captured_ref = Arc::clone(&captured);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_ref = Arc::clone(&shutdown);

        let handle = thread::spawn(move || {
            let mut resp_iter = responses.into_iter();
            while let Ok((mut stream, _)) = listener.accept() {
                if shutdown_ref.load(Ordering::Acquire) {
                    break;
                }
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .expect("set read timeout");
                let req = read_http_request(&mut stream);
                captured_ref.lock().expect("lock").push(req);
                let resp = resp_iter.next().unwrap_or_else(|| {
                    mock_resp(
                        "500 Internal Server Error",
                        None,
                        r#"{"message":"unexpected extra request"}"#,
                    )
                });
                write_http_response(&mut stream, &resp);
            }
        });

        Self {
            addr,
            captured,
            shutdown,
            handle: Some(handle),
        }
    }

    fn stop_server(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }

    pub(super) fn finish(mut self) -> Vec<CapturedRequest> {
        self.stop_server();
        self.captured.lock().expect("lock").clone()
    }
}

impl Drop for BoundedLoopbackServer {
    fn drop(&mut self) {
        self.stop_server();
    }
}

fn read_http_request(stream: &mut TcpStream) -> CapturedRequest {
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .expect("read request line");

    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read header line");
        if line == "\r\n" || line == "\n" || line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }

    let body = if content_length > 0 {
        let mut buf = vec![0u8; content_length];
        reader.read_exact(&mut buf).expect("read request body");
        Some(serde_json::from_slice(&buf).expect("parse JSON body"))
    } else {
        None
    };

    CapturedRequest {
        request_line: request_line.trim().to_string(),
        body,
    }
}

fn write_http_response(stream: &mut TcpStream, resp: &MockResponse) {
    let link_line = resp
        .link_header
        .as_deref()
        .map(|val| format!("Link: {val}\r\n"))
        .unwrap_or_default();
    let raw = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json\r\n{link_line}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        resp.status,
        resp.body.len(),
        resp.body
    );
    stream.write_all(raw.as_bytes()).expect("write response");
    stream.flush().expect("flush response");
}
