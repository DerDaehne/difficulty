//! `std.http` (spec §4.6j) against servers on this computer that note what they receive. Dead
//! addresses and the name server are in `tests/rt/net.c`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The call stands on stdin: lines `field value`, then an empty line and the body. The argument
/// is the function to call; `many` gets each address in turn.
const PROGRAM: &str = r#"use std.http
use std.io
use std.os
use std.secret

struct Weather {
	str city
	f64 degrees
}

struct Question {
	str text
	[]int numbers
}

struct Call {
	str url = ""
	str method = "GET"
	str body = ""
	map[str]str headers = {}
	?secret.Text token = none
	int limit = 30s
	int max_size = 50_000_000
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

Call call_from(str text) {
	[]str parts = text.split_once("\n\n") ?? [text, ""]
	Call call = Call{body: parts[1]}
	for str line in parts[0].lines() {
		[]str field = line.split_once(" ") ?? [line, ""]
		str value = field[1].replace("<LF>", "\n").replace("<CR>", "\r")
		switch field[0] {
		case "url": call.url = value
		case "method": call.method = value
		case "token": call.token = secret.Text{plain: value}
		case "limit": call.limit = (value.parse_int() ?? 0) * 1ms
		case "max_size": call.max_size = value.parse_int() ?? 0
		default: call.headers[field[0]] = value
		}
	}
	return call
}

str|http.Err asked(str function, Call c) {
	Question question = Question{text: "a \"b\"", numbers: [1, 2]}
	switch function {
	case "get": return try http.get(c.url, headers: c.headers, token: c.token, limit: c.limit, max_size: c.max_size)
	case "get_json":
		Weather w = try http.get(c.url)
		return "{w}"
	case "get_response":
		http.Response r = try http.get(c.url)
		return text_of(r)
	case "post_json":
		Weather w = try http.post(c.url, question, headers: c.headers, token: c.token)
		return "{w}"
	case "post_text": return try http.post(c.url, c.body, headers: c.headers)
	default:
		http.Response r = try http.send(
			c.method, c.url, body: c.body, headers: c.headers, token: c.token, limit: c.limit, max_size: c.max_size
		)
		return text_of(r)
	}
}

void|io.Err main() {
	str input = try io.read_file("/dev/stdin")
	if os.args()[0] == "many" {
		for str url in input.lines(): print(asked("get", Call{url, limit: 10s}))
		return
	}
	switch asked(os.args()[0], call_from(input)) {
	case ok text: print(text)
	case err e:
		print(e)
		io.eprint(e.text())
	}
}
"#;

/// With `DIF_SAN=1` under AddressSanitizer and UBSan, a leak included.
fn program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("http-program");
        fs::create_dir_all(&dir).unwrap();
        let c = dif::compile("h.dif", PROGRAM.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
        fs::write(dir.join("h.c"), c).unwrap();
        let san: &[&str] = match std::env::var_os("DIF_SAN") {
            Some(_) => &[
                "-fno-wrapv",
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=undefined",
            ],
            None => &["-Werror"],
        };
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let mut cc = Command::new(cc);
        cc.args(["-std=c11", "-O2", "-Wall", "-Wextra"]).args(san);
        let out = cc.args(["-o", "h", "h.c", "-lm"]).current_dir(&dir);
        let out = out.output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir.join("h")
    })
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// stdout, stderr, exit code
type Ended = (String, String, Option<i32>);

fn run(function: &str, call: &str) -> Ended {
    let mut command = Command::new("timeout");
    command.args(["-s", "KILL", "60"]).arg(program());
    ended(command.arg(function), call.as_bytes())
}

fn ended(command: &mut Command, input: &[u8]) -> Ended {
    let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = pipes.stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn printed(text: &str) -> Ended {
    (format!("{text}\n"), String::new(), Some(0))
}

/// The error in its text form and as the sentence of `text()`.
fn failed(error: &str, sentence: &str) -> Ended {
    (format!("Err.{error}\n"), format!("{sentence}\n"), Some(0))
}

/// The error `Other`, with its reason.
fn no_answer(host: &str, reason: &str) -> Ended {
    let error = format!("Other(\"{host}\", \"{reason}\")");
    failed(&error, &format!("no answer from {host}: {reason}"))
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

impl Received {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    fn path(&self) -> &str {
        self.line.split(' ').nth(1).unwrap()
    }
}

struct Server {
    /// `127.0.0.1:4711`
    host: String,
    received: Arc<Mutex<Vec<Received>>>,
}

/// A server that gets the bare connections, each on its own thread, as long as the tests run.
fn listen(serve: impl Fn(TcpStream) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let serve = Arc::new(serve);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let serve = serve.clone();
            std::thread::spawn(move || serve(stream.unwrap()));
        }
    });
    host
}

impl Server {
    fn new(answer: impl Fn(&Received, &mut TcpStream) + Send + Sync + 'static) -> Server {
        let received = Arc::new(Mutex::new(Vec::new()));
        let notes = received.clone();
        let host = listen(move |mut stream| {
            let request = read_request(&stream);
            notes.lock().unwrap().push(request.clone());
            answer(&request, &mut stream);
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

    fn last(&self) -> Received {
        self.received().pop().unwrap()
    }
}

fn read_request(stream: &TcpStream) -> Received {
    let mut reader = BufReader::new(stream);
    let mut next = || {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        line.strip_suffix("\r\n").unwrap().to_string()
    };
    let line = next();
    let mut headers = BTreeMap::new();
    while let Some((name, value)) = next().split_once(": ") {
        let twice = headers.insert(name.to_lowercase(), value.to_string());
        assert_eq!(twice, None, "{name}");
    }
    let length = headers.get("content-length");
    let mut body = vec![0; length.map_or(0, |n| n.parse().unwrap())];
    reader.read_exact(&mut body).unwrap();
    Received {
        line,
        headers,
        body,
    }
}

/// A whole answer with its length.
fn answer(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let length = body.len();
    let head = format!("HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\n\r\n");
    [head.as_bytes(), body].concat()
}

// ---- the place and the value decide ----

#[test]
fn the_place_says_whether_text_json_or_the_whole_answer_comes_back() {
    let json = r#"{"city": "Ulm", "degrees": 3.5}"#;
    let server = Server::always(answer("200 OK", "X-A: 1\r\n", json.as_bytes()));
    let call = format!("url {}", server.url("/w?q=1#part"));
    assert_eq!(run("get", &call), printed(json));
    let weather = printed(r#"Weather{city: "Ulm", degrees: 3.5}"#);
    assert_eq!(run("get_json", &call), weather);
    let whole = format!("status 200\ncontent-length=31\nx-a=1\nbody={json}");
    assert_eq!(run("get_response", &call), printed(&whole));
    for got in server.received() {
        assert_eq!(got.line, "GET /w?q=1 HTTP/1.1");
        assert_eq!(got.header("host"), Some(server.host.as_str()));
        assert_eq!(got.header("user-agent"), Some("difficulty"));
        assert_eq!(got.header("connection"), Some("close"));
        assert_eq!(got.headers.len(), 3, "{got:?}");
    }
}

#[test]
fn a_str_is_posted_as_text_and_any_other_value_as_json() {
    let server = Server::always(answer("200 OK", "", br#"{"city": "Ulm", "degrees": 3.5}"#));
    let url = format!("url {}\n", server.url("/"));
    let weather = printed(r#"Weather{city: "Ulm", degrees: 3.5}"#);
    assert_eq!(run("post_json", &url), weather);
    let got = server.last();
    assert_eq!(got.line, "POST / HTTP/1.1");
    assert_eq!(text(&got.body), r#"{"text":"a \"b\"","numbers":[1,2]}"#);
    assert_eq!(got.header("content-type"), Some("application/json"));
    run("post_json", &format!("{url}Content-Type application/x-own"));
    let got = server.last();
    assert_eq!(got.header("content-type"), Some("application/x-own"));
    run("post_text", &format!("{url}\n\"ä\""));
    let got = server.last();
    assert_eq!(text(&got.body), "\"ä\"");
    assert_eq!(
        got.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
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

// ---- what is sent ----

#[test]
fn headers_and_body_arrive_byte_for_byte() {
    let server = Server::always(answer("200 OK", "", b""));
    let quoted = r#"a"b\c\n'd' "; url = "http://x/ #{}% $HOME `id` ä"#;
    let call = format!(
        "url {}\nmethod PATCH\nx-quoted {quoted}\nx-tab a\tb\nx-empty \nUser-Agent own",
        server.url("/")
    );
    let bodies = [
        "\n\n\0\r\n&a=b\\\n".to_string(),
        "0123456789 \"ä\"\n".repeat(80_000),
    ];
    for body in &bodies {
        let (out, err, _) = run("send", &format!("{call}\n\n{body}"));
        assert_eq!((out.lines().next(), err.as_str()), (Some("status 200"), ""));
        let got = server.last();
        assert_eq!(got.line, "PATCH / HTTP/1.1");
        assert!(got.body == body.as_bytes(), "{} bytes", got.body.len());
        assert_eq!(got.header("x-quoted"), Some(quoted));
        assert_eq!(got.header("x-tab"), Some("a\tb"));
        assert_eq!(got.header("x-empty"), Some(""));
        assert_eq!(got.header("user-agent"), Some("own"));
    }
}

#[test]
fn a_post_without_a_body_says_so_and_a_head_waits_for_none() {
    let server = Server::always(answer("200 OK", "", b"12345"));
    let url = server.url("/");
    run("send", &format!("url {url}\nmethod POST"));
    let post = server.last();
    assert_eq!(post.header("content-length"), Some("0"));
    assert_eq!(post.header("content-type"), None);
    let head = run("send", &format!("url {url}\nmethod HEAD"));
    assert_eq!(head, printed("status 200\ncontent-length=5\nbody="));
    assert_eq!(server.last().line, "HEAD / HTTP/1.1");
}

#[test]
fn a_token_and_a_password_in_the_address_become_an_authorization() {
    let server = Server::always(answer("200 OK", "", b""));
    let call = format!("url {}\ntoken s3cret", server.url("/"));
    assert_eq!(run("get", &call), printed(""));
    assert_eq!(server.last().header("authorization"), Some("Bearer s3cret"));
    for (login, base64) in [
        ("user:pass", "dXNlcjpwYXNz"),
        ("user:pas", "dXNlcjpwYXM="),
        ("user:pa", "dXNlcjpwYQ=="),
        ("user", "dXNlcjo="),
        ("a%40b:%C3%A4%ff", "YUBiOsOk/w=="),
        ("ä@b:c", "w6RAYjpj"),
        ("€:😀", "4oKsOvCfmIA="),
    ] {
        let url = format!("url http://{login}@{}/", server.host);
        assert_eq!(run("get", &url), printed(""), "{login}");
        let want = format!("Basic {base64}");
        let got = server.last();
        assert_eq!(got.header("authorization"), Some(want.as_str()), "{login}");
        assert_eq!(got.header("host"), Some(server.host.as_str()));
    }
}

#[test]
fn an_address_is_sent_in_the_form_that_servers_read() {
    let server = Server::always(answer("200 OK", "", b""));
    for (written, sent) in [
        ("", "/"),
        ("?a=b", "/?a=b"),
        ("#part", "/"),
        ("/a/../b?c=/d?e#f#g", "/a/../b?c=/d?e"),
        (
            "/Köln?q=%C3%A4€😀",
            "/K%C3%B6ln?q=%C3%A4%E2%82%AC%F0%9F%98%80",
        ),
    ] {
        let url = format!("url HTTP://{}{written}", server.host);
        assert_eq!(run("get", &url), printed(""), "{written}");
        assert_eq!(server.last().path(), sent);
    }
}

#[test]
fn a_request_that_is_wrong_is_never_sent() {
    let server = Server::always(answer("200 OK", "", b""));
    let (url, host) = (server.url("/"), &server.host);
    let no_scheme = "the address lacks http:// or https://";
    let blank = "the address has a blank or a control character, write a blank as %20";
    let port = "the port in the address is no number from 1 to 65535";
    let letter = "the name of the server has a character that it cannot have";
    let backslash = "the address has a backslash, write it as %5C";
    let brackets = "the IPv6 address in the brackets is malformed";
    let method = "the method is not one word";
    let name = "the name of a header is empty or has a character that it cannot have";
    let value = "the header `x-key` has a line break or another control character";
    let token = "the token is empty or has a blank, a line break or a character outside of ASCII";
    let two = "give only one: a token, a password in the address or the header `authorization`";
    for (call, reason) in [
        (format!("url {host}"), no_scheme),
        ("url file:///etc/passwd".into(), no_scheme),
        ("url http:///geheim".into(), "the address names no server"),
        (format!("url {url}ge heim"), blank),
        (format!("url {url}ge\theim"), blank),
        (format!("url {url}geheim<CR><LF>x-other: 1"), blank),
        (format!("url {url}geheim<LF>"), blank),
        (format!("url {url}ge\0heim"), blank),
        (format!("url {url}ge\u{7f}heim"), blank),
        ("url http://127.0.0.1:port/".into(), port),
        ("url http://127.0.0.1:/".into(), port),
        ("url http://127.0.0.1:0/".into(), port),
        ("url http://127.0.0.1:+80/".into(), port),
        ("url http://127.0.0.1:65536/".into(), port),
        ("url http://127.0.0.1:99999999999999999999/".into(), port),
        ("url http://a\\b/".into(), backslash),
        (format!("url http://{host}\\@example.org/"), backslash),
        ("url http://a%00b/".into(), letter),
        ("url http://:80/".into(), letter),
        ("url http://[::1/".into(), brackets),
        ("url http://[::1]80/".into(), brackets),
        ("url http://[localhost]/".into(), brackets),
        ("url http://[::1]:x/".into(), port),
        (
            "url http://::1/".into(),
            "an IPv6 address stands in brackets, like http://[::1]/",
        ),
        (
            "url http://münchen.example/".into(),
            "the name of the server has letters outside of ASCII, write its form with xn--",
        ),
        (
            format!("url http://u:100%@{host}/"),
            "a % in the user or password stands before two hex digits, write it as %25",
        ),
        (format!("url {url}\nmethod GE T"), method),
        (format!("url {url}\nmethod "), method),
        (format!("url {url}\nmethod GET<CR>"), method),
        (format!("url {url}\nx:y geheim"), name),
        (format!("url {url}\n@x geheim"), name),
        (format!("url {url}\nx-key geheim<LF>x-other: 1"), value),
        (format!("url {url}\nx-key geheim<CR>"), value),
        (format!("url {url}\nx-key geheim\0"), value),
        (format!("url {url}\ntoken geheim<LF>"), token),
        (format!("url {url}\ntoken "), token),
        (format!("url {url}\ntoken geheim\nAuthorization x"), two),
        (format!("url http://u:geheim@{host}/\ntoken geheim"), two),
        (
            format!("url {url}\nContent-Length 3\n\ngeheim"),
            "the header `Content-Length` is written by std.http itself",
        ),
        (
            format!("url {url}\nmethod HEAD\n\nbody"),
            "HEAD takes no body",
        ),
    ] {
        let sentence = format!("cannot send the request: {reason}");
        let want = failed(&format!("BadRequest(\"{reason}\")"), &sentence);
        assert_eq!(run("send", &call), want, "{call:?}");
    }
    assert!(server.received().is_empty());
}

#[test]
fn https_is_an_error_and_not_one_byte_is_sent() {
    let connections = Arc::new(Mutex::new(0));
    let count = connections.clone();
    let host = listen(move |_| *count.lock().unwrap() += 1);
    let reason = "this version of difficulty cannot speak https yet";
    let want = failed(
        &format!("Insecure(\"{host}\", \"{reason}\")"),
        &format!("no safe connection to {host}: {reason}"),
    );
    for call in [
        format!("url https://{host}/?key=geheim\ntoken geheim"),
        format!("url HTTPS://{host}/"),
    ] {
        assert_eq!(run("get", &call), want);
    }
    let plain = Server::always(redirect(301, &format!("https://{host}/")));
    assert_eq!(run("get", &format!("url {}", plain.url("/"))), want);
    assert_eq!(*connections.lock().unwrap(), 0);
}

#[test]
fn a_limit_or_size_that_allows_nothing_aborts() {
    for (line, reason) in [
        ("limit 0", "a limit of 0 nanoseconds is not more than 0"),
        (
            "limit -1",
            "a limit of -1000000 nanoseconds is not more than 0",
        ),
        ("max_size 0", "a max_size of 0 bytes is not more than 0"),
    ] {
        let (out, err, code) = run("get", &format!("url http://127.0.0.1:1/\n{line}"));
        assert!(
            err.starts_with(&format!("panic: {reason} (h.dif:")),
            "{err}"
        );
        assert_eq!((out.as_str(), code), ("", Some(2)));
    }
}

#[test]
fn a_secret_is_in_no_sentence() {
    let goal = Server::always(answer("200 OK", "", b"here"));
    let mut sentences = String::new();
    for bytes in [
        answer("403 geheim", "x-a: geheim\r\n", b"geheim"),
        redirect(302, &goal.url("/geheim?key=geheim")),
        answer("200 OK", "", b"\xffgeheim"),
        answer("200 OK", "geheim\r\n", b"geheim"),
        b"HTTP/1.1 200 OK\r\ncontent-length: geheim\r\n\r\n".to_vec(),
        b"geheim".to_vec(),
    ] {
        let server = Server::always(bytes);
        let at = format!("{}/geheim?key=geheim", server.host);
        for call in [
            format!("url http://{at}\ntoken geheim"),
            format!("url http://{at}\nx-key geheim\nmethod PUT\n\ngeheim"),
            format!("url http://user:geheim@{at}"),
        ] {
            let (out, err, _) = run("send", &call);
            assert!(out.starts_with("Err."), "{out}");
            sentences += &err;
        }
    }
    assert_eq!(sentences.lines().count(), 18, "{sentences}");
    assert!(!sentences.contains("geheim"), "{sentences}");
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
        let call = format!("url {}", server.url("/"));
        assert_eq!(run("get", &call), printed("here"));
        assert_eq!(goal.last().path(), "/goal?a=b");
        assert_eq!(goal.last().header("host"), Some(goal.host.as_str()));
    }
}

#[test]
fn a_redirect_is_read_from_the_page_that_sends_it() {
    let host = Arc::new(Mutex::new(String::new()));
    let own = host.clone();
    for (location, path) in [
        ("/x?y", "/x?y"),
        ("x", "/a/x"),
        ("../x/./y?z=../q", "/x/y?z=../q"),
        ("../../../x", "/x"),
        ("..", "/"),
        ("x/.", "/a/x/"),
        ("?z", "/a/b?z"),
        ("//HOST/x:y", "/x:y"),
        ("x?y=a:b#c", "/a/x?y=a:b"),
    ] {
        let own = own.clone();
        let server = Server::new(move |request, stream| {
            let target = location.replace("HOST", &own.lock().unwrap());
            let bytes = match request.path() {
                "/a/b?c=/d" => redirect(302, &target),
                _ => answer("200 OK", "", b"here"),
            };
            let _ = stream.write_all(&bytes);
        });
        *host.lock().unwrap() = server.host.clone();
        let call = format!("url {}", server.url("/a/b?c=/d"));
        assert_eq!(run("get", &call), printed("here"), "{location}");
        assert_eq!(server.last().path(), path, "{location}");
    }
}

#[test]
fn a_redirect_of_a_request_that_may_hold_a_secret_is_an_error() {
    let goal = Server::always(answer("200 OK", "", b"here"));
    let target = goal.url("/goal?token=geheim");
    let server = Server::always(redirect(302, &target));
    let (host, url) = (&server.host, server.url("/"));
    let to = &goal.host;
    let sentence = format!("{host} sends the request on to {to}, and that is not followed");
    let want = failed(&format!("Redirected(\"{host}\", \"{target}\")"), &sentence);
    for call in [
        format!("url {url}\nx-api-key geheim"),
        format!("url {url}\ntoken geheim"),
        format!("url {url}\nmethod POST"),
        format!("url {url}\n\ngeheim"),
        format!("url http://user:geheim@{host}/"),
    ] {
        assert_eq!(run("send", &call), want, "{call}");
    }
    assert_eq!(server.received().len(), 5);
    assert!(goal.received().is_empty());
}

#[test]
fn ten_redirects_are_followed_and_not_one_more() {
    let server = Server::new(|request, stream| {
        let step: usize = request.path()[1..].parse().unwrap();
        let bytes = match step {
            0 => answer("200 OK", "", b"here"),
            _ => redirect(302, &format!("/{}", step - 1)),
        };
        let _ = stream.write_all(&bytes);
    });
    let call = format!("url {}", server.url("/10"));
    assert_eq!(run("get", &call), printed("here"));
    assert_eq!(server.received().len(), 11);
    let (out, _, _) = run("get", &format!("url {}", server.url("/11")));
    let (host, last) = (&server.host, server.url("/0"));
    assert_eq!(out, format!("Err.Redirected(\"{host}\", \"{last}\")\n"));
    assert_eq!(server.received().len(), 22);
}

#[test]
fn a_redirect_goes_to_no_file_and_one_without_a_target_says_so() {
    for target in ["file:///etc/passwd", "mailto:a", "http://", "/a b"] {
        let server = Server::always(redirect(302, target));
        let (out, _, _) = run("get", &format!("url {}", server.url("/")));
        assert!(out.starts_with("Err.Redirected("), "{target}: {out}");
    }
    let server = Server::always(redirect(302, "file:///etc/passwd"));
    let (_, sentence, _) = run("get", &format!("url {}", server.url("/")));
    assert!(
        sentence.contains("sends the request on to another address, "),
        "{sentence}"
    );
    let server = Server::always(answer("302 Found", "", b""));
    let host = &server.host;
    let sentence =
        format!("{host} sends the request on to another address, and that is not followed");
    let want = failed(&format!("Redirected(\"{host}\", \"\")"), &sentence);
    assert_eq!(run("get", &format!("url {}", server.url("/"))), want);
}

// ---- no answer, or too late ----

#[test]
fn nobody_listening_is_no_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    drop(listener);
    let error = format!("NoConnection(\"{host}\")");
    let want = failed(&error, &format!("no connection to {host}"));
    assert_eq!(run("get", &format!("url http://{host}/")), want);
}

#[test]
fn a_name_that_nobody_has_is_an_unknown_host() {
    // an empty part: the system knows without asking a name server
    let want = failed("UnknownHost(\"a..b:81\")", "there is no server a..b:81");
    assert_eq!(run("get", "url http://a..b:81/"), want);
}

fn late(host: &str) -> Ended {
    let error = format!("TimedOut(\"{host}\")");
    failed(&error, &format!("{host} did not answer in time"))
}

/// The limit is 400 ms in each of these tests.
fn ends_in_time(host: &str, call: &str) {
    let start = Instant::now();
    assert_eq!(run("send", &format!("{call}\nlimit 400")), late(host));
    let took = start.elapsed();
    let right = Duration::from_millis(400) <= took && took < Duration::from_secs(10);
    assert!(right, "{took:?}");
}

/// A byte every 50 ms until the other side closes.
fn trickle(mut stream: &TcpStream, byte: &[u8]) {
    while stream.write_all(byte).is_ok() {
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn an_answer_that_trickles_ends_at_the_limit() {
    for (start, byte) in [
        ("", "H"),
        ("HTTP/1.1 200 OK\r\n", "a"),
        ("HTTP/1.1 200 OK\r\n", "a: b\r\n"),
        ("HTTP/1.1 200 OK\r\n\r\n", "a"),
        ("HTTP/1.1 200 OK\r\ncontent-length: 99999\r\n\r\n", "a"),
        (
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n",
            "1\r\na\r\n",
        ),
        ("", "HTTP/1.1 100 Continue\r\n\r\n"),
    ] {
        let server = Server::new(move |_, stream| {
            let _ = stream.write_all(start.as_bytes());
            trickle(stream, byte.as_bytes());
        });
        ends_in_time(&server.host, &format!("url {}", server.url("/")));
    }
}

#[test]
fn a_server_that_neither_reads_nor_answers_ends_at_the_limit() {
    let host = listen(|_stream| std::thread::sleep(Duration::from_secs(5)));
    ends_in_time(&host, &format!("url http://{host}/"));
    let start = Instant::now();
    let body = "x".repeat(20_000_000);
    let call = format!("url http://{host}/\nmethod POST\nlimit 400\n\n{body}");
    assert_eq!(run("send", &call), late(&host));
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn all_redirects_together_have_one_limit() {
    let server = Server::new(|_, stream| {
        std::thread::sleep(Duration::from_millis(150));
        let _ = stream.write_all(&redirect(302, "/"));
    });
    ends_in_time(&server.host, &format!("url {}", server.url("/")));
    assert!(server.received().len() <= 4);
}

#[test]
fn an_answer_to_a_body_that_was_not_read_counts_and_no_signal_ends_the_program() {
    let refuses = listen(|mut stream| {
        let _ = stream.write_all(&answer("413 Too Large", "", b"no"));
        let _ = stream.shutdown(Shutdown::Write);
        let mut first = [0; 1000];
        let _ = stream.read(&mut first);
        std::thread::sleep(Duration::from_millis(300));
    });
    let body = "x".repeat(20_000_000);
    let call = |host: &str| format!("url http://{host}/\nmethod POST\n\n{body}");
    let (out, _, code) = run("send", &call(&refuses));
    // the system may drop the answer together with the connection
    let broke = "the connection broke before the whole answer was there";
    let right = out.starts_with(&format!("Err.Status(\"{refuses}\", Response{{status: 413"))
        || out == no_answer(&refuses, broke).0;
    assert!(right && code == Some(0), "{code:?} {out}");
    let hangs_up = listen(drop);
    let (out, _, code) = run("send", &call(&hangs_up));
    assert!(
        out.starts_with("Err.Other(") && code == Some(0),
        "{code:?} {out}"
    );
}

#[test]
fn an_answer_that_comes_while_the_body_is_still_sent_is_read() {
    let size = 20_000_000;
    let answers_first = listen(move |mut stream| {
        let _ = stream.write_all(&answer("200 OK", "", &vec![b'y'; size]));
        let _ = std::io::copy(&mut stream, &mut std::io::sink());
    });
    let body = "x".repeat(size);
    let call = format!("url http://{answers_first}/\nmethod POST\nlimit 10000\n\n{body}");
    let (out, _, _) = run("send", &call);
    let start = &out[..out.len().min(200)];
    assert!(out.starts_with("status 200"), "{start}");
    assert!(out.trim_end().ends_with(&"y".repeat(size)), "{start}");
}

// ---- answers ----

#[test]
fn interim_answers_trailers_and_old_forms_are_read_and_no_value_is_lost() {
    let server = Server::always(
        "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: early\r\n\r\n\
         HTTP/1.1 200 OK\r\nX-Twice: a\r\nSet-Cookie: a=1, 2\r\nx-twice:  b: c \r\nSet-Cookie: b=2\r\n\
         X-Empty:\r\nX-Long: a\r\n \t b\r\nTransfer-Encoding: Chunked\r\n\r\n\
         2;a=b\r\nhi\r\n0C \r\n, ä and mor\r\n0\r\nX-Late: 1\r\n\r\n",
    );
    let want = "status 200\nset-cookie=a=1, 2\nb=2\ntransfer-encoding=Chunked\nx-empty=\n\
                x-long=a b\nx-twice=a, b: c\nbody=hi, ä and mor";
    let call = format!("url {}", server.url("/"));
    assert_eq!(run("send", &call), printed(want));
}

#[test]
fn a_status_below_400_is_an_answer_and_one_from_400_on_an_error() {
    for status in [200, 201, 204, 299, 304] {
        let server = Server::always(format!("HTTP/1.0 {status}\nx-a: 1\n\n"));
        let got = run("send", &format!("url {}", server.url("/")));
        assert_eq!(got, printed(&format!("status {status}\nx-a=1\nbody=")));
    }
    for status in [400, 404, 499, 500, 503, 599] {
        let server = Server::always(answer(&format!("{status} X"), "a: b\r\n", b"why"));
        let host = &server.host;
        let error = format!(
            "Status(\"{host}\", Response{{status: {status}, headers: {{\"a\": \"b\", \
             \"content-length\": \"3\"}}, body: \"why\"}})"
        );
        let sentence = format!("{host} answered with status {status}");
        let call = format!("url {}", server.url("/?key=geheim"));
        assert_eq!(run("get", &call), failed(&error, &sentence));
    }
}

/// The same ten bytes with their length, in parts, and up to the end of the connection.
fn in_three_forms(body: &str) -> [String; 3] {
    let (length, half) = (body.len(), body.len() / 2);
    let (a, b) = body.split_at(half);
    [
        format!("HTTP/1.1 200 OK\r\ncontent-length: {length}, {length}\r\n\r\n{body}"),
        format!(
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:X}\r\n{b}\r\n0\r\n\r\n",
            a.len(),
            b.len()
        ),
        format!("HTTP/1.1 200 OK\r\n\r\n{body}"),
    ]
}

#[test]
fn an_answer_may_have_exactly_max_size_bytes() {
    for bytes in in_three_forms("0123456789") {
        let server = Server::always(bytes);
        let (host, url) = (&server.host, server.url("/"));
        let enough = run("get", &format!("url {url}\nmax_size 10"));
        assert_eq!(enough, printed("0123456789"));
        let error = format!("TooLarge(\"{host}\", 9)");
        let sentence = format!("the answer of {host} has more than 9 bytes");
        let less = run("get", &format!("url {url}\nmax_size 9"));
        assert_eq!(less, failed(&error, &sentence));
    }
}

#[test]
fn a_length_beyond_max_size_ends_at_once_and_an_endless_answer_at_max_size() {
    for (start, part) in [
        (
            "content-length: 99999999999999999999999\r\n\r\n",
            "x".repeat(4096),
        ),
        ("\r\n", "x".repeat(4096)),
        (
            "transfer-encoding: chunked\r\n\r\n",
            "1\r\nx\r\n".repeat(700),
        ),
        (
            "transfer-encoding: chunked\r\n\r\nfffffffffffffff\r\n",
            String::new(),
        ),
    ] {
        let server = Server::new(move |_, stream| {
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\n{start}").as_bytes());
            while stream.write_all(part.as_bytes()).is_ok() && !part.is_empty() {}
            std::thread::sleep(Duration::from_secs(1));
        });
        let (out, _, _) = run("get", &format!("url {}\nmax_size 1000000", server.url("/")));
        assert_eq!(out, format!("Err.TooLarge(\"{}\", 1000000)\n", server.host));
    }
}

#[test]
fn bytes_that_are_no_text_are_an_error_of_their_own() {
    for bytes in [
        answer("200 OK", "", b"a\xff"),
        b"HTTP/1.1 200 OK\r\nx-a: \xe4\r\n\r\n".to_vec(),
    ] {
        let server = Server::always(bytes);
        let host = &server.host;
        let sentence = format!("the answer of {host} is not UTF-8");
        let want = failed(&format!("InvalidUtf8(\"{host}\")"), &sentence);
        assert_eq!(run("get", &format!("url {}", server.url("/"))), want);
    }
}

#[test]
fn a_broken_answer_is_an_error_and_never_a_short_text() {
    let ok = "HTTP/1.1 200 OK\r\n";
    let chunked = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
    let early = "the connection ended before the whole answer was there";
    let no_http = "the answer is not HTTP/1.1";
    let header = "one of its headers is malformed";
    let length = "the length that it states is no number";
    let part = "the length of a part is no number";
    let part_end = "a part of the answer has the wrong length";
    let many_bytes = "its headers have more than 200000 bytes";
    for (bytes, reason) in [
        (String::new(), early),
        ("SSH-2.0-OpenSSH_9.6\r\n".into(), no_http),
        ("\r\n".into(), no_http),
        ("HTTP/2 200 OK\r\n\r\n".into(), no_http),
        ("HTTP/1.1  200 OK\r\n\r\n".into(), no_http),
        ("HTTP/1.1 20 OK\r\n\r\n".into(), no_http),
        ("HTTP/1.1 +20 OK\r\n\r\n".into(), no_http),
        ("HTTP/1.1 099 OK\r\n\r\n".into(), no_http),
        ("HTTP/1.1\r\n\r\n".into(), no_http),
        (
            "HTTP/1.1 101 Switch\r\n\r\n".into(),
            "it changes to another protocol",
        ),
        (format!("{ok}no colon\r\n\r\n"), header),
        (format!("{ok}: no name\r\n\r\n"), header),
        (format!("{ok}a : b\r\n\r\n"), header),
        (format!("{ok} a: b\r\n\r\n"), header),
        (format!("{ok}a: b\rc\r\n\r\n"), header),
        (format!("{ok}a: b\0c\r\n\r\n"), header),
        (format!("{ok}a: {}", "b".repeat(300_000)), many_bytes),
        ("HTTP/1.1 100 X\r\n\r\n".repeat(20_000), many_bytes),
        (
            format!("{ok}{}\r\n", "a: b\r\n".repeat(1001)),
            "it has more than 1000 headers",
        ),
        (format!("{ok}content-length: 3\r\n\r\nab"), early),
        (format!("{ok}content-length: 3x\r\n\r\nabc"), length),
        (format!("{ok}content-length: -3\r\n\r\nabc"), length),
        (format!("{ok}content-length: +3\r\n\r\nabc"), length),
        (format!("{ok}content-length:\r\n\r\nabc"), length),
        (format!("{ok}content-length: 3, 4\r\n\r\nabcd"), length),
        (
            format!("{ok}content-length: 3\r\ncontent-length: 4\r\n\r\nabcd"),
            length,
        ),
        (
            format!("{ok}content-length: 3\r\ntransfer-encoding: chunked\r\n\r\n0\r\n\r\n"),
            "it states the length of the answer in two ways",
        ),
        (
            format!("{ok}transfer-encoding: gzip, chunked\r\n\r\n0\r\n\r\n"),
            "the answer is packed in an unknown way",
        ),
        (
            format!("{ok}content-encoding: gzip\r\ncontent-length: 1\r\n\r\na"),
            "the answer is packed, which was not asked for",
        ),
        (format!("{chunked}x\r\nabc\r\n0\r\n\r\n"), part),
        (format!("{chunked}-3\r\nabc\r\n0\r\n\r\n"), part),
        (format!("{chunked}0x3\r\nabc\r\n0\r\n\r\n"), part),
        (format!("{chunked}\r\nabc\r\n0\r\n\r\n"), part),
        (format!("{chunked}3\nabc\r\n0\r\n\r\n"), part),
        (format!("{chunked}1111111111111111\r\n"), part),
        (format!("{chunked}2\r\nabc\r\n0\r\n\r\n"), part_end),
        (format!("{chunked}3\r\nabc\n0\r\n\r\n"), part_end),
        (format!("{chunked}3\r\nabc\r\n"), early),
        (format!("{chunked}3\r\nabc\r\n0\r\n"), early),
        (format!("{chunked}{}", "0".repeat(300_000)), many_bytes),
        (
            format!("{chunked}0\r\n{}", "a: b\r\n".repeat(50_000)),
            many_bytes,
        ),
    ] {
        let server = Server::always(bytes.clone());
        let got = run("get", &format!("url {}", server.url("/")));
        let start: String = bytes.chars().take(120).collect();
        assert_eq!(got, no_answer(&server.host, reason), "{start:?}");
    }
}

/// An answer whose end is its last byte: every shorter one is an error.
#[test]
fn an_answer_that_is_cut_off_anywhere_is_an_error() {
    let [length, parts, _] = in_three_forms("0123456789ä");
    for whole in [length, parts] {
        let bytes = whole.clone().into_bytes();
        let count = bytes.len();
        let server = Server::new(move |request, stream| {
            let n: usize = request.path()[1..].parse().unwrap();
            let _ = stream.write_all(&bytes[..n]);
        });
        let urls: Vec<String> = (0..=count).map(|n| server.url(&format!("/{n}"))).collect();
        let (out, err, code) = run("many", &urls.join("\n"));
        assert_eq!((err.as_str(), code), ("", Some(0)));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), count + 1);
        assert_eq!(lines[count], "ok(\"0123456789ä\")");
        for line in &lines[..count] {
            assert!(line.starts_with("err(Err.Other("), "{line}");
        }
    }
}

/// Each answer with one byte changed: any result is right but a crash, a hang or a wrong text of
/// the same program.
#[test]
fn an_answer_with_a_wrong_byte_ends_in_a_result() {
    let [length, parts, _] = in_three_forms("0123456789");
    for whole in [length, parts] {
        let bytes = whole.into_bytes();
        let (count, kinds) = (bytes.len(), [0u8, b'\r', b'\n', b' ', b'9', 0xff]);
        let server = Server::new(move |request, stream| {
            let n: usize = request.path()[1..].parse().unwrap();
            let mut changed = bytes.clone();
            changed[n / kinds.len()] = kinds[n % kinds.len()];
            let _ = stream.write_all(&changed);
        });
        let all = count * kinds.len();
        let urls: Vec<String> = (0..all).map(|n| server.url(&format!("/{n}"))).collect();
        let (out, err, code) = run("many", &urls.join("\n"));
        assert_eq!((err.as_str(), code), ("", Some(0)));
        assert!(out.lines().count() >= all, "{out}");
    }
}

#[test]
fn every_connection_is_closed_on_every_way_out() {
    let server = Server::new(|request, stream| {
        let n: usize = request.path()[1..].parse().unwrap();
        let _ = stream.write_all(&match n % 4 {
            0 => answer("200 OK", "", b"a"),
            1 => answer("500 No", "", b"a"),
            2 => b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\na".to_vec(),
            _ => b"nonsense\r\n".to_vec(),
        });
    });
    let urls: Vec<String> = (0..60).map(|n| server.url(&format!("/{n}"))).collect();
    let mut command = Command::new("sh");
    command.args(["-c", "ulimit -n 20; exec timeout -s KILL 60 \"$0\" many"]);
    let (out, _, _) = ended(command.arg(program()), urls.join("\n").as_bytes());
    assert_eq!(out.lines().count(), 60);
    assert_eq!(server.received().len(), 60, "{out}");
}

// ---- messages ----

fn messages(body: &str) -> Vec<String> {
    let head =
        "use std.http\nuse std.os\nuse std.secret\n\nstruct Login {\n\tsecret.Text key\n}\n\n";
    let src = format!("{head}void|http.Err main() {{\n\t{body}\n}}\n");
    let found = dif::check_hints("main.dif", src.as_bytes());
    let line = |d: &dif::diag::Diag| {
        let hint = d.hint.clone().unwrap_or_default();
        format!("{} {} | {hint}", d.id, d.msg)
    };
    found.iter().map(line).collect()
}

#[test]
fn a_place_without_a_type_hears_what_to_write() {
    for (body, function, line) in [
        (
            "print(try http.get(\"u\"))",
            "get",
            "str x = try http.get(\"u\")",
        ),
        (
            "_ = http.post(\"u\", 5)",
            "post",
            "str|http.Err x = http.post(\"u\", 5)",
        ),
    ] {
        let want = format!(
            "R27.type_arg_missing no place says what `http.{function}` gives: a text, JSON or the \
             whole answer | write `{line}` for the text, or take a struct for JSON or a `http.Response`"
        );
        assert_eq!(messages(body), [want]);
    }
}

#[test]
fn a_secret_goes_into_the_token_and_not_into_json() {
    let got = messages("str a = try http.get(\"u\", token: \"abc\")\n\tprint(a)");
    let want = "R8.type_mismatch expected ?secret.Text, found str | secret.Text{plain: \"abc\"}";
    assert_eq!(got, [want]);
    let login = "Login{key: secret.Text{plain: \"x\"}}";
    let got = messages(&format!(
        "str a = try http.post(\"u\", {login})\n\tprint(a)"
    ));
    assert!(
        got[0].starts_with("R28.no_json_form `Login` has no JSON form"),
        "{got:?}"
    );
}

#[test]
fn a_bare_number_as_limit_is_refused() {
    let got = messages("str a = try http.get(\"u\", limit: 5)\n\tprint(a)");
    let want = "R29.limit_unit `5` is 5 nanoseconds here, so `limit` ends the request at once | \
                write 5s for seconds or 5ms for milliseconds";
    assert_eq!(got, [want]);
}

#[test]
fn a_program_cannot_name_the_connections_of_the_library() {
    for name in ["net_open", "net_read", "net_write", "net_close", "net_text"] {
        let got = messages(&format!("_ = os.{name}(1)"));
        assert!(
            got[0].contains(&format!("`os` has no function `{name}`")),
            "{got:?}"
        );
    }
}
