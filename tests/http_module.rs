//! `std.http` (spec §4.6h) against servers on this computer that note what they receive. What no
//! such server can answer, an untrusted certificate for instance, comes from a stand-in for `curl`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

mod dif_command;

/// The request stands on stdin, so that no secret is an argument of this program either: lines
/// `field value`, then an empty line and the body. The argument is the function to call.
const PROGRAM: &str = r#"use std.http
use std.io
use std.os
use std.time

struct Weather {
	str city
	f64 degrees
}

struct Question {
	str text
	[]int numbers
}

str text_of(http.Response r) {
	str lines = "status {r.status}\n"
	[]str names = r.headers.keys()
	names.sort()
	for str name in names {
		str value = r.headers[name] ?? ""
		lines += "{name}={value}\n"
	}
	return lines + "body={r.body}"
}

http.Request request_from(str text) {
	[]str parts = text.split_once("\n\n") ?? [text, ""]
	http.Request request = http.Request{url: "", body: parts[1]}
	for str line in parts[0].lines() {
		[]str field = line.split_once(" ") ?? [line, ""]
		switch field[0] {
		case "url": request.url = field[1]
		case "method": request.method = field[1]
		case "limit": request.limit = (field[1].parse_int() ?? 0) * time.MILLISECOND
		case "max_size": request.max_size = field[1].parse_int() ?? 0
		default: request.headers[field[0]] = field[1].replace("<LF>", "\n")
		}
	}
	return request
}

str!http.Err asked(str function, http.Request request) {
	Question question = Question{text: "a \"b\"", numbers: [1, 2]}
	switch function {
	case "get": return try http.get(request.url)
	case "get_json":
		Weather w = try http.get_json(request.url)
		return "{w}"
	case "fetch_json":
		Weather w = try http.fetch_json(request)
		return "{w}"
	case "post_json":
		Weather w = try http.post_json(request, question)
		return "{w}"
	default: return text_of(try request.send())
	}
}

void!io.IoErr main() {
	switch asked(os.args()[0], request_from(try io.read_file("/dev/stdin"))) {
	case ok text: print(text)
	case err e:
		print(e)
		io.eprint(e.text())
	}
}
"#;

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("http-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = folder("program");
        fs::write(dir.join("h.dif"), PROGRAM).unwrap();
        let mut build = dif_command::dif();
        let build = build.args(["build", "h.dif", "-o", "h"]).current_dir(&dir);
        let out = build.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir.join("h")
    })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// stdout, stderr, exit code
type Ended = (String, String, Option<i32>);

/// Where the `PATH` of the tests has the program: that of the child may be empty.
fn path_of(program: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap();
    let mut all = std::env::split_paths(&path).map(|dir| dir.join(program));
    all.find(|file| file.exists()).unwrap()
}

/// The program with nothing but `PATH` and `variables` in its environment: no proxy of this
/// computer, no configuration of its user.
fn run_with(variables: &[(&str, &str)], function: &str, request: &[u8]) -> Ended {
    let mut command = Command::new(path_of("timeout"));
    command
        .args(["-s", "KILL", "60"])
        .arg(program())
        .arg(function);
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap());
    command
        .envs(variables.iter().copied())
        .stdin(Stdio::piped());
    let pipes = command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = pipes.spawn().unwrap();
    child.stdin.take().unwrap().write_all(request).unwrap();
    let out = child.wait_with_output().unwrap();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn run(function: &str, request: &str) -> Ended {
    run_with(&[], function, request.as_bytes())
}

fn printed(text: &str) -> Ended {
    (format!("{text}\n"), String::new(), Some(0))
}

/// The error in its text form and as the sentence of `text()`.
fn failed(error: &str, sentence: &str) -> Ended {
    (format!("Err.{error}\n"), format!("{sentence}\n"), Some(0))
}

// ---- the server ----

/// What one connection brought.
#[derive(Clone, Debug)]
struct Received {
    /// `GET /path HTTP/1.1`
    line: String,
    /// by names in small letters
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct Server {
    /// `127.0.0.1:4711`
    host: String,
    received: Arc<Mutex<Vec<Received>>>,
}

impl Server {
    /// Answers every connection on its own thread, as long as the tests run.
    fn new(answer: impl Fn(&Received, &mut TcpStream) + Send + Sync + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let received = Arc::new(Mutex::new(Vec::new()));
        let (notes, answer) = (received.clone(), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (notes, answer) = (notes.clone(), answer.clone());
                std::thread::spawn(move || {
                    let mut stream = stream.unwrap();
                    let Some(request) = read_request(&stream) else {
                        return;
                    };
                    notes.lock().unwrap().push(request.clone());
                    answer(&request, &mut stream);
                });
            }
        });
        Server { host, received }
    }

    /// The same bytes for every request.
    fn always(answer: impl Into<Vec<u8>>) -> Server {
        let answer = answer.into();
        Server::new(move |_, stream| drop(stream.write_all(&answer)))
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.host)
    }

    fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }

    fn only(&self) -> Received {
        let all = self.received();
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].clone()
    }
}

/// `None` if what comes is not HTTP, a TLS handshake for instance.
fn read_request(stream: &TcpStream) -> Option<Received> {
    let mut reader = BufReader::new(stream);
    let mut next = || {
        let mut line = Vec::new();
        reader.read_until(b'\n', &mut line).ok()?;
        let line = String::from_utf8(line).ok()?;
        line.strip_suffix("\r\n").map(str::to_string)
    };
    let line = next()?;
    let mut headers = BTreeMap::new();
    while let Some((name, value)) = next()?.split_once(':').map(owned) {
        headers.insert(name.to_lowercase(), value);
    }
    let length = headers.get("content-length");
    let mut body = vec![0; length.map_or(0, |n| n.parse().unwrap())];
    reader.read_exact(&mut body).ok()?;
    Some(Received {
        line,
        headers,
        body,
    })
}

fn owned(pair: (&str, &str)) -> (String, String) {
    (pair.0.to_string(), pair.1.trim_start().to_string())
}

/// A whole answer with its length.
fn answer(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 {status}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

// ---- a stand-in for curl ----

/// A folder whose `curl` is this script, in front of the `PATH` of the tests.
fn path_with_curl(name: &str, script: &str) -> String {
    let dir = folder(name);
    let file = dir.join("curl");
    fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:{}", dir.display(), std::env::var("PATH").unwrap())
}

fn run_with_curl(path: &str, function: &str, request: &str) -> Ended {
    run_with(&[("PATH", path)], function, request.as_bytes())
}

// ---- answers ----

#[test]
fn get_gives_the_body_as_it_is() {
    let body = "äöü \"quoted\" \\ \0 \r\n\nHTTP/1.1 500 No\r\n\r\n\n7 404 http://elsewhere/\n";
    let server = Server::always(answer("200 OK", "", body.as_bytes()));
    let url = server.url("/a%20b?q=[1]{2,3}&r=%22");
    assert_eq!(run("get", &format!("url {url}")), printed(body));
    let got = server.only();
    assert_eq!(got.line, "GET /a%20b?q=[1]{2,3}&r=%22 HTTP/1.1");
    assert_eq!(got.headers["user-agent"], "difficulty");
    assert!(!got.headers.contains_key("content-type"));
}

#[test]
fn json_goes_into_the_type_of_the_place_and_comes_from_a_value() {
    let json = br#"{"city": "Ulm", "degrees": 3.5}"#;
    let server = Server::always(answer("200 OK", "", json));
    let weather = printed(r#"Weather{city: "Ulm", degrees: 3.5}"#);
    let request = format!("url {}\n", server.url("/w"));
    assert_eq!(run("get_json", &request), weather);
    assert_eq!(run("fetch_json", &format!("{request}x-key 1")), weather);
    assert_eq!(run("post_json", &request), weather);
    let put = format!("{request}method PUT\nContent-Type application/x-own");
    assert_eq!(run("post_json", &put), weather);
    let got = server.received();
    let lines: Vec<&str> = got.iter().map(|r| r.line.as_str()).collect();
    let want = ["GET", "GET", "POST", "PUT"].map(|method| format!("{method} /w HTTP/1.1"));
    assert_eq!(lines, want);
    assert_eq!(got[1].headers["x-key"], "1");
    assert_eq!(text(&got[2].body), r#"{"text":"a \"b\"","numbers":[1,2]}"#);
    assert_eq!(got[2].headers["content-type"], "application/json");
    assert_eq!(got[3].headers["content-type"], "application/x-own");
}

#[test]
fn json_that_does_not_fit_is_an_error_with_its_place_and_without_its_text() {
    let server = Server::always(answer("200 OK", "", b"{\"city\": geheim}"));
    let host = &server.host;
    let (out, err, _) = run("get_json", &format!("url {}", server.url("/")));
    let start = format!("Err.BadJson(\"{host}\", Err{{line: 1, column: 10, reason: ");
    assert!(out.starts_with(&start), "{out}");
    let sentence = "did not send the expected JSON: see line 1, column 10 of its answer";
    assert_eq!(err, format!("{host} {sentence}\n"));
}

#[test]
fn an_answer_has_the_headers_of_the_last_block_and_loses_no_value() {
    let server = Server::always(
        "HTTP/1.1 103 Early Hints\r\nLink: early\r\n\r\n\
         HTTP/1.1 200 OK\r\nX-Twice: a\r\nSet-Cookie: a=1, 2\r\nx-twice:  b: c \r\nSet-Cookie: b=2\r\n\
         X-Empty:\r\nTransfer-Encoding: chunked\r\nTrailer: x-late\r\n\r\n\
         2\r\nhi\r\n0\r\nX-Late: 1\r\n\r\n",
    );
    let want = "status 200\nset-cookie=a=1, 2\nb=2\ntrailer=x-late\ntransfer-encoding=chunked\n\
                x-empty=\nx-twice=a, b: c\nbody=hi";
    let request = format!("url {}", server.url("/"));
    assert_eq!(run("send", &request), printed(want));
}

#[test]
fn a_status_below_400_is_an_answer_and_one_from_400_on_an_error() {
    for status in [200, 201, 204, 299, 304] {
        let bytes = format!("HTTP/1.1 {status} X\r\nconnection: close\r\n\r\n");
        let server = Server::always(bytes);
        let got = run("send", &format!("url {}", server.url("/")));
        let want = format!("status {status}\nconnection=close\nbody=");
        assert_eq!(got, printed(&want));
    }
    for status in [400, 404, 499, 500, 503, 599] {
        let server = Server::always(answer(&format!("{status} X"), "a: b\r\n", b"why"));
        let host = &server.host;
        let error = format!(
            "Status(\"{host}\", Response{{status: {status}, headers: {{\"a\": \"b\", \
             \"content-length\": \"3\", \"connection\": \"close\"}}, body: \"why\"}})"
        );
        let sentence = format!("{host} answered with status {status}");
        let request = format!("url {}", server.url("/?key=geheim"));
        assert_eq!(run("send", &request), failed(&error, &sentence));
        assert_eq!(run("get", &request), failed(&error, &sentence));
    }
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut gzip = Command::new("gzip");
    let gzip = gzip.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = gzip.spawn().unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    child.wait_with_output().unwrap().stdout
}

#[test]
fn a_packed_answer_is_unpacked_and_its_size_counts_unpacked() {
    let packed = gzip(&[b'a'; 50_000]);
    assert!(packed.len() < 1000);
    let server = Server::always(answer("200 OK", "content-encoding: gzip\r\n", &packed));
    let request = format!("url {}\nmax_size ", server.url("/"));
    let (out, _, _) = run("send", &format!("{request}50000"));
    assert!(out.ends_with(&format!("body={}\n", "a".repeat(50_000))));
    let host = &server.host;
    let error = format!("TooLarge(\"{host}\", 49999)");
    let sentence = format!("the answer of {host} has more than 49999 bytes");
    assert_eq!(
        run("send", &format!("{request}49999")),
        failed(&error, &sentence)
    );
    assert!(server.only_accepts_gzip());
}

impl Server {
    fn only_accepts_gzip(&self) -> bool {
        let all = self.received();
        all.iter()
            .all(|r| r.headers["accept-encoding"].contains("gzip"))
    }
}

// ---- what is sent ----

#[test]
fn headers_and_body_arrive_byte_for_byte() {
    let server = Server::always(answer("200 OK", "", b""));
    let quoted = r#"a"b\c\n'd' "; url = "http://x/ #{}%{http_code} $HOME `id` ä"#;
    let request = format!(
        "url {}\nmethod PATCH\nx-quoted {quoted}\nx-tab a\tb\nx-empty \nx-at @/etc/passwd\nUser-Agent own",
        server.url("/")
    );
    let bodies = [
        "@/etc/passwd".to_string(),
        "\n\noutput = \"stolen\"\n\nurl = \"http://x/\"\n\0\r\n&a=b\\\n".to_string(),
        "0123456789 \"ä\"\n".repeat(80_000),
    ];
    for body in &bodies {
        let sent = format!("{request}\n\n{body}");
        let (out, err, _) = run("send", &sent);
        assert_eq!((out.lines().next(), err.as_str()), (Some("status 200"), ""));
        let got = server.received().pop().unwrap();
        assert_eq!(got.line, "PATCH / HTTP/1.1");
        assert!(
            got.body == body.as_bytes(),
            "{} of {} bytes",
            got.body.len(),
            body.len()
        );
        let header = |name: &str| got.headers.get(name).map(String::as_str);
        assert_eq!(header("x-quoted"), Some(quoted));
        assert_eq!(header("x-tab"), Some("a\tb"));
        assert_eq!(header("x-empty"), Some(""));
        assert_eq!(header("x-at"), Some("@/etc/passwd"));
        assert_eq!(header("user-agent"), Some("own"));
        assert_eq!(header("content-type"), Some("text/plain; charset=utf-8"));
        assert_eq!(header("expect"), None);
    }
    assert_eq!(server.received().len(), bodies.len());
}

#[test]
fn a_post_without_a_body_says_so_and_a_head_waits_for_none() {
    let server = Server::always(answer("200 OK", "", b"12345"));
    let url = server.url("/");
    run("send", &format!("url {url}\nmethod POST"));
    let post = server.only();
    assert_eq!(post.headers["content-length"], "0");
    assert!(!post.headers.contains_key("content-type"));
    let head = run("send", &format!("url {url}\nmethod HEAD"));
    let want = "status 200\nconnection=close\ncontent-length=5\nbody=";
    assert_eq!(head, printed(want));
    assert_eq!(server.received()[1].line, "HEAD / HTTP/1.1");
}

#[test]
fn a_request_that_is_wrong_is_never_sent() {
    let server = Server::always(answer("200 OK", "", b""));
    let url = server.url("/");
    let no_scheme = "the address lacks http:// or https://";
    let blank = "the address has a blank or a control character, write a blank as %20";
    let method = "the method is not one word";
    let name = "the name of a header is empty or has a character that it cannot have";
    let value = "the header `x-key` has a line break or another control character";
    let body = "post_json writes the body itself, leave it out";
    for (function, request, reason) in [
        ("get", format!("url {}", server.host), no_scheme),
        ("get", "url file:///etc/passwd".into(), no_scheme),
        (
            "get",
            "url http:///geheim".into(),
            "the address names no server",
        ),
        ("get", format!("url {url}ge heim"), blank),
        ("get", format!("url {url}ge\theim"), blank),
        ("get", format!("url {url}ge\u{7f}heim"), blank),
        ("send", format!("url {url}\nmethod GE T"), method),
        ("send", format!("url {url}\nmethod "), method),
        ("send", format!("url {url}\nx:y geheim"), name),
        ("send", format!("url {url}\n@x geheim"), name),
        (
            "send",
            format!("url {url}\nx-key geheim<LF>x-other: 1"),
            value,
        ),
        ("send", format!("url {url}\nx-key geheim\0"), value),
        (
            "send",
            format!("url {url}\nmethod HEAD\n\nbody"),
            "HEAD takes no body",
        ),
        ("post_json", format!("url {url}\n\ngeheim"), body),
        (
            "get",
            "url http://127.0.0.1:port/".into(),
            "the address is malformed",
        ),
    ] {
        let sentence = format!("cannot send the request: {reason}");
        let want = failed(&format!("BadRequest(\"{reason}\")"), &sentence);
        assert_eq!(run(function, &request), want, "{request:?}");
    }
    assert!(server.received().is_empty());
}

#[test]
fn a_limit_or_size_that_allows_nothing_aborts() {
    for (field, want) in [
        (
            "limit 0",
            "send: a limit of 0 nanoseconds is not more than 0",
        ),
        (
            "limit -1",
            "send: a limit of -1000000 nanoseconds is not more than 0",
        ),
        (
            "max_size 0",
            "send: a max_size of 0 bytes is not more than 0",
        ),
        (
            "max_size -5",
            "send: a max_size of -5 bytes is not more than 0",
        ),
    ] {
        let (out, err, code) = run("send", &format!("url http://127.0.0.1/\n{field}"));
        assert_eq!((out.as_str(), code), ("", Some(2)), "{field}");
        assert!(err.starts_with(&format!("panic: {want} (h.dif:")), "{err}");
    }
}

// ---- secrets ----

/// The command lines of all programs that run now and that this test may see.
fn command_lines() -> Vec<String> {
    let all = fs::read_dir("/proc").unwrap().flatten();
    let lines = all.filter_map(|entry| fs::read(entry.path().join("cmdline")).ok());
    lines
        .map(|line| String::from_utf8_lossy(&line).replace('\0', " "))
        .collect()
}

#[test]
fn a_secret_is_in_no_command_line_and_no_sentence() {
    const SECRET: &str = "s3cr3t-9174";
    let seen = Arc::new(Mutex::new(Vec::new()));
    let notes = seen.clone();
    let server = Server::new(move |_, stream| {
        notes.lock().unwrap().extend(command_lines());
        let _ = stream.write_all(&answer("403 Forbidden", "", SECRET.as_bytes()));
    });
    let host = &server.host;
    let request = format!(
        "url http://{SECRET}:{SECRET}@{host}/{SECRET}?key={SECRET}#{SECRET}\nmethod POST\n\
         x-key {SECRET}\n\n{SECRET}"
    );
    let (_, err, _) = run("send", &request);
    assert_eq!(err, format!("{host} answered with status 403\n"));
    let got = server.only();
    assert_eq!(got.line, format!("POST /{SECRET}?key={SECRET} HTTP/1.1"));
    assert_eq!(
        (&*got.headers["x-key"], &*got.body),
        (SECRET, SECRET.as_bytes())
    );
    assert!(got.headers["authorization"].starts_with("Basic "));
    let seen = seen.lock().unwrap();
    assert!(
        seen.iter().any(|line| line == "curl -q --config - "),
        "{seen:?}"
    );
    let telling: Vec<_> = seen.iter().filter(|line| line.contains(SECRET)).collect();
    assert!(telling.is_empty(), "{telling:?}");
}

// ---- redirects ----

fn redirect(status: u16, target: &str) -> Vec<u8> {
    let location = format!("location: {target}\r\n");
    answer(&format!("{status} Elsewhere"), &location, b"moved")
}

#[test]
fn a_plain_get_follows_a_redirect_to_another_server() {
    let goal = Server::always(answer("200 OK", "", b"here"));
    for status in [301, 302, 303, 307, 308] {
        let server = Server::always(redirect(status, &goal.url("/goal?a=b")));
        let request = format!("url {}", server.url("/"));
        assert_eq!(run("get", &request), printed("here"));
        assert_eq!(
            goal.received().pop().unwrap().line,
            "GET /goal?a=b HTTP/1.1"
        );
    }
    assert_eq!(goal.received().len(), 5);
}

#[test]
fn a_redirect_of_a_request_that_may_hold_a_secret_is_an_error() {
    let goal = Server::always(answer("200 OK", "", b"here"));
    let target = goal.url("/goal?token=geheim");
    let server = Server::always(redirect(302, &target));
    let (host, url) = (&server.host, server.url("/"));
    for request in [
        format!("url {url}\nx-api-key geheim"),
        format!("url {url}\nmethod POST"),
        format!("url {url}\n\ngeheim"),
        format!("url http://user:geheim@{host}/"),
    ] {
        let error = format!("Redirected(\"{host}\", \"{target}\")");
        let sentence = format!(
            "{host} sends the request on to {}, and that is not followed",
            goal.host
        );
        assert_eq!(
            run("send", &request),
            failed(&error, &sentence),
            "{request}"
        );
    }
    assert_eq!(server.received().len(), 4);
    assert!(goal.received().is_empty());
}

#[test]
fn ten_redirects_are_followed_and_not_one_more() {
    let server = Server::new(|request, stream| {
        let step: usize = request.line["GET /".len()..]
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let bytes = match step {
            0 => answer("200 OK", "", b"here"),
            _ => redirect(302, &format!("/{}", step - 1)),
        };
        let _ = stream.write_all(&bytes);
    });
    let request = format!("url {}", server.url("/10"));
    assert_eq!(run("get", &request), printed("here"));
    assert_eq!(server.received().len(), 11);
    let (out, _, _) = run("get", &format!("url {}", server.url("/11")));
    let want = format!(
        "Err.Redirected(\"{}\", \"{}\")\n",
        server.host,
        server.url("/0")
    );
    assert_eq!(out, want);
    assert_eq!(server.received().len(), 22);
}

#[test]
fn a_redirect_goes_to_no_file_and_one_without_a_target_says_so() {
    let server = Server::always(redirect(302, "file:///etc/passwd"));
    let (out, _, _) = run("get", &format!("url {}", server.url("/")));
    assert!(out.starts_with("Err.Redirected("), "{out}");
    let server = Server::always(answer("302 Found", "", b""));
    let host = &server.host;
    let sentence =
        format!("{host} sends the request on to another address, and that is not followed");
    let want = failed(&format!("Redirected(\"{host}\", \"\")"), &sentence);
    assert_eq!(run("get", &format!("url {}", server.url("/"))), want);
}

#[test]
fn a_redirect_from_https_to_http_is_not_followed() {
    let goal = Server::always(answer("200 OK", "", b"here"));
    let target = goal.url("/");
    let script = format!("cat >/dev/null\nprintf 'HTTP/2 302\\r\\n\\r\\n\\n0 302 {target}' >&2");
    let path = path_with_curl("less-safe", &script);
    let (out, _, _) = run_with_curl(&path, "get", "url HTTPS://safe.example/");
    assert_eq!(
        out,
        format!("Err.Redirected(\"safe.example\", \"{target}\")\n")
    );
    assert!(goal.received().is_empty());
}

// ---- no answer ----

#[test]
fn nobody_listening_is_no_connection() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let want = failed(
        &format!("NoConnection(\"{port}\")"),
        &format!("no connection to {port}"),
    );
    assert_eq!(run("get", &format!("url http://{port}?key=geheim")), want);
}

#[test]
fn a_server_without_tls_gives_no_safe_connection() {
    let server = Server::always(answer("200 OK", "", b"here"));
    let host = &server.host;
    let want = failed(
        &format!("Insecure(\"{host}\", \"no TLS connection came about\")"),
        &format!("no safe connection to {host}: no TLS connection came about"),
    );
    assert_eq!(run("get", &format!("url https://{host}/")), want);
}

#[test]
fn an_answer_that_trickles_ends_at_the_limit() {
    let server = Server::new(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 30\r\n\r\n");
        for _ in 0..30 {
            if stream.write_all(b".").is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    let host = &server.host;
    let want = failed(
        &format!("TimedOut(\"{host}\")"),
        &format!("{host} did not answer in time"),
    );
    let start = Instant::now();
    let request = format!("url {}\nlimit 1500", server.url("/"));
    assert_eq!(run("send", &request), want);
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(1500), "{took:?}");
    assert!(took < Duration::from_secs(20), "{took:?}");
}

#[test]
fn a_curl_that_hangs_is_ended_at_the_limit() {
    let path = path_with_curl("hanging", "exec sleep 40");
    let start = Instant::now();
    let (out, _, _) = run_with_curl(&path, "send", "url http://far.example/\nlimit 300");
    assert_eq!(out, "Err.TimedOut(\"far.example\")\n");
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn all_redirects_together_have_one_limit() {
    let server = Server::new(|_, stream| {
        std::thread::sleep(Duration::from_millis(400));
        let _ = stream.write_all(&redirect(302, "/again"));
    });
    let request = format!("url {}\nlimit 1000", server.url("/"));
    let (out, _, _) = run("send", &request);
    assert_eq!(out, format!("Err.TimedOut(\"{}\")\n", server.host));
    assert!(server.received().len() <= 3);
}

#[test]
fn an_answer_may_have_exactly_max_size_bytes() {
    let chunked = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n\
                   5\r\n12345\r\n0\r\n\r\n";
    for bytes in [answer("200 OK", "", b"12345"), chunked.into()] {
        let server = Server::always(bytes);
        let host = &server.host;
        let request = format!("url {}\nmax_size ", server.url("/"));
        for size in ["5", "9223372036854775807"] {
            let (out, _, _) = run("send", &format!("{request}{size}"));
            assert!(out.ends_with("body=12345\n"), "{size}: {out}");
        }
        let want = failed(
            &format!("TooLarge(\"{host}\", 4)"),
            &format!("the answer of {host} has more than 4 bytes"),
        );
        assert_eq!(run("send", &format!("{request}4")), want);
    }
}

#[test]
fn bytes_that_are_no_text_and_answers_that_are_no_http_are_errors_of_their_own() {
    let broken = "the connection broke before the whole answer was there";
    let other = |reason: &str| format!("Other(\"HOST\", \"{reason}\")");
    for (bytes, error, sentence) in [
        (
            answer("200 OK", "", b"a\xff"),
            "InvalidUtf8(\"HOST\")".to_string(),
            "the answer of HOST is not UTF-8".to_string(),
        ),
        (
            b"SSH-2.0-OpenSSH_9.9\r\n".to_vec(),
            other("the answer is not HTTP"),
            "no answer from HOST: the answer is not HTTP".to_string(),
        ),
        (
            Vec::new(),
            other(broken),
            format!("no answer from HOST: {broken}"),
        ),
        (
            b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nhalf".to_vec(),
            other(broken),
            format!("no answer from HOST: {broken}"),
        ),
    ] {
        let server = Server::always(bytes);
        let want = failed(
            &error.replace("HOST", &server.host),
            &sentence.replace("HOST", &server.host),
        );
        assert_eq!(run("get", &format!("url {}", server.url("/"))), want);
    }
}

#[test]
fn what_only_a_far_server_answers_is_told_by_the_exit_code() {
    let insecure = |reason: &str| {
        let error = format!("Insecure(\"far.example\", \"{reason}\")");
        failed(
            &error,
            &format!("no safe connection to far.example: {reason}"),
        )
    };
    let other = |reason: &str| {
        let error = format!("Other(\"far.example\", \"{reason}\")");
        failed(&error, &format!("no answer from far.example: {reason}"))
    };
    let unknown = "there is no server far.example";
    let late = "far.example did not answer in time";
    for (code, want) in [
        (5, other("the name of the proxy is unknown")),
        (6, failed("UnknownHost(\"far.example\")", unknown)),
        (28, failed("TimedOut(\"far.example\")", late)),
        (60, insecure("its certificate is not trusted")),
        (77, insecure("TLS failed with code 77")),
        (61, other("the answer is packed in an unknown way")),
        (43, other("the transfer failed with code 43")),
    ] {
        let script = format!("cat >/dev/null\nprintf '\\n{code} 000 ' >&2\nexit {code}");
        let path = path_with_curl(&format!("code-{code}"), &script);
        let got = run_with_curl(
            &path,
            "get",
            "url https://me:geheim@far.example/?key=geheim",
        );
        assert_eq!(got, want, "{code}");
    }
    let path = path_with_curl("killed", "echo geheim >&2; kill -9 $$");
    let got = run_with_curl(&path, "get", "url https://far.example/");
    assert_eq!(got, other("the transfer ended without a result"));
}

/// A curl before 8.4 takes what the server sends if that did not state its size.
#[test]
fn an_answer_without_end_is_cut_off_even_if_curl_does_not() {
    let path = path_with_curl("endless", "cat >/dev/null\nyes\nprintf '\\n23 200 ' >&2");
    let (out, _, _) = run_with_curl(&path, "send", "url http://far.example/\nmax_size 1000000");
    assert_eq!(out, "Err.TooLarge(\"far.example\", 1000000)\n");
}

#[test]
fn a_computer_without_curl_hears_what_to_install() {
    let empty = folder("no-curl");
    let want = failed(
        "Missing(\"curl\")",
        "curl was not found: install it, this program needs it for the web",
    );
    let path = empty.to_str().unwrap();
    for request in ["url http://127.0.0.1/", "url http://127.0.0.1/\n\nbody"] {
        assert_eq!(run_with_curl(path, "send", request), want);
    }
}

// ---- the surroundings ----

#[test]
fn the_curlrc_of_the_user_has_no_effect() {
    let home = folder("home");
    let server = Server::always(answer("200 OK", "", b"here"));
    let curlrc = "header = \"x-from-curlrc: 1\"\nfail\noutput = \"stolen\"\n";
    fs::write(home.join(".curlrc"), curlrc).unwrap();
    let home = home.to_str().unwrap();
    let plain = Command::new("curl")
        .args(["-s", "-o", "/dev/null", &server.url("/plain")])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", home)
        .current_dir(home)
        .status();
    assert!(plain.unwrap().success());
    let premise = server.only();
    assert!(premise.headers.contains_key("x-from-curlrc"));
    let variables = [("HOME", home), ("CURL_HOME", home)];
    let request = format!("url {}", server.url("/"));
    let got = run_with(&variables, "get", request.as_bytes());
    assert_eq!(got, printed("here"));
    let got = server.received().pop().unwrap();
    assert_eq!(got.line, "GET / HTTP/1.1");
    assert!(!got.headers.contains_key("x-from-curlrc"));
}

#[test]
fn a_proxy_of_the_environment_is_used() {
    let proxy = Server::always(answer("200 OK", "", b"by proxy"));
    let variables = [("http_proxy", proxy.url(""))];
    let variables = variables.each_ref().map(|(k, v)| (*k, v.as_str()));
    let got = run_with(&variables, "get", b"url http://far.example/a");
    assert_eq!(got, printed("by proxy"));
    assert_eq!(proxy.only().line, "GET http://far.example/a HTTP/1.1");
}

/// The lines that curl reads as its options, for what no answer shows.
#[test]
fn curl_gets_its_own_limits_and_only_speaks_http() {
    let notes = folder("options").join("notes");
    let script = format!("cat >'{}'\nprintf '\\n6 000 ' >&2", notes.display());
    let path = path_with_curl("noting", &script);
    run_with_curl(&path, "get", "url https://far.example/");
    let options = fs::read_to_string(&notes).unwrap();
    for option in [
        "proto = \"=http,https\"",
        "connect-timeout = \"10\"",
        "max-time = \"31\"",
        "max-filesize = \"50000000\"",
    ] {
        assert!(options.lines().any(|line| line == option), "{options}");
    }
}

#[test]
fn a_bare_number_as_limit_is_refused() {
    let src = "use std.http\nuse std.time\n\nvoid main() {\n\thttp.Request r = http.Request{url: \"http://a.example\", limit: 5}\n\tr.limit = 7 * time.SECOND\n\tprint(r)\n}\n";
    let diags = dif::check_source(src);
    let told: Vec<_> = diags.iter().map(|d| (d.id, d.pos.line, &*d.msg)).collect();
    let msg = "`5` is 5 nanoseconds here, so `limit` ends the request at once";
    assert_eq!(told, [("R29.limit_unit", 5, msg)]);
}
