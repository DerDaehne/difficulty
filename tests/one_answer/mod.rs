//! A server on this computer that gives every request the same answer and keeps what it got.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

pub struct Service {
    /// What the robot finds in ROB_ADDRESS.
    pub address: String,
    #[allow(dead_code)]
    pub requests: Arc<Mutex<Vec<String>>>,
}

/// Without a status the service reads the request and stays silent.
pub fn service(status: Option<u16>, body: &str) -> Service {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (notes, body) = (requests.clone(), body.to_string());
    std::thread::spawn(move || {
        let mut silent = Vec::new();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            notes.lock().unwrap().push(read_request(&stream));
            let Some(status) = status else {
                silent.push(stream);
                continue;
            };
            let length = body.len();
            let head = format!("HTTP/1.1 {status} Said\r\ncontent-length: {length}\r\n\r\n");
            stream.write_all((head + &body).as_bytes()).unwrap();
        }
    });
    Service {
        address: format!("http://localhost:{port}/v1/chat/completions"),
        requests,
    }
}

fn read_request(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    while !request.ends_with("\r\n\r\n") {
        assert_ne!(reader.read_line(&mut request).unwrap(), 0, "{request}");
    }
    let length = request
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "));
    let mut body = vec![0; length.unwrap().parse().unwrap()];
    reader.read_exact(&mut body).unwrap();
    request + std::str::from_utf8(&body).unwrap()
}
