//! A stand-in GitHub on a local port. The app's tests use it too.

use std::collections::VecDeque;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use kitban_github::GitHub;
use serde_json::Value;

/// Answers requests in order with `responses` and records what was asked.
pub struct StandIn {
    pub github: GitHub,
    /// Where it listens, for tests that call something other than GitHub.
    #[allow(dead_code, reason = "only some of the tests that share this do")]
    pub url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

pub fn stand_in(responses: Vec<(u16, &'static str, Value)>) -> StandIn {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(vec![]));
    let recorded = requests.clone();
    thread::spawn(move || {
        let mut responses = VecDeque::from(responses);
        while let Some((status, headers, body)) = responses.pop_front() {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
                request += &line;
            }
            let mut content = vec![0; length];
            reader.read_exact(&mut content).unwrap();
            request += &String::from_utf8(content).unwrap();
            recorded.lock().unwrap().push(request);
            let body = body.to_string();
            write!(
                stream,
                "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
                body.len(),
            )
            .unwrap();
        }
    });
    StandIn {
        github: GitHub::with_urls("client-1", &url, &url),
        url,
        requests,
    }
}

impl StandIn {
    /// How many requests came in.
    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    pub fn request(&self, index: usize) -> String {
        self.requests.lock().unwrap()[index].clone()
    }
}
