//! What the tests of `std.http` share: a program that makes one request, its results, and a server
//! for bare connections.

use std::fs;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};

#[path = "../../src/tls_build.rs"]
mod tls_build;

/// The call stands on stdin: lines `field value`, then an empty line and the body. The argument
/// is the function to call; `many` gets each address in turn.
pub const PROGRAM: &str = r#"use std.http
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

/// What the library calls for random numbers; the variable TEST_NO_RANDOM makes it fail.
const NO_RANDOM: &str = "
long test_syscall(long number, ...);
long test_syscall(long number, ...) {
    va_list rest;
    va_start(rest, number);
    void *to = va_arg(rest, void *);
    size_t room = va_arg(rest, size_t);
    unsigned flags = va_arg(rest, unsigned);
    va_end(rest);
    if (!getenv(\"TEST_NO_RANDOM\")) return syscall(number, to, room, flags);
    errno = EIO;
    return -1;
}
";

/// With `DIF_SAN=1` under AddressSanitizer and UBSan, a leak included; TLS as well.
/// A name that ends in `.example` is this computer, and the certificates of this computer are
/// those in the folder `stores` where the program runs.
fn build() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(env!("CARGO_CRATE_NAME"));
    fs::create_dir_all(&dir).unwrap();
    let c = dif::compile("h.dif", PROGRAM.as_bytes()).unwrap_or_else(|d| panic!("{d:#?}"));
    let c = c.replace(
        "getaddrinfo(name,",
        "getaddrinfo(strstr(name, \".example\") ? \"127.0.0.1\" : name,",
    );
    assert!(c.contains(".example"));
    fs::write(dir.join("h.c"), c + NO_RANDOM).unwrap();
    let san: &[&str] = match std::env::var_os("DIF_SAN") {
        Some(_) => &[
            "-fno-wrapv",
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=undefined",
        ],
        None => &[],
    };
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let stores = [
        "-DDIF_TLS_STORES=\"stores/first.pem\", \"stores/second.pem\"",
        "-Dsyscall=test_syscall",
        "-DDIF_TLS_FOLDER=\"stores/folder\"",
        "-Wall",
        "-Wextra",
    ];
    let more = [&stores, san].concat();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let object = dir.join("tls.o");
    tls_build::build(&cc, &more, root, &dir, &object, 2).unwrap_or_else(|said| panic!("{said}"));
    let mut cc = Command::new(cc);
    cc.args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror"]);
    let out = cc.args(san).args(["-o", "h", "h.c", "tls.o", "-lm"]);
    let out = out.current_dir(&dir).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    dir.join("h")
}

pub fn program() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(build)
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// stdout, stderr, exit code
pub type Ended = (String, String, Option<i32>);

pub fn run(function: &str, call: &str) -> Ended {
    let mut command = Command::new("timeout");
    command.args(["-s", "KILL", "60"]).arg(program());
    ended(command.arg(function), call.as_bytes())
}

pub fn ended(command: &mut Command, input: &[u8]) -> Ended {
    let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = pipes.stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

pub fn printed(text: &str) -> Ended {
    (format!("{text}\n"), String::new(), Some(0))
}

/// The error in its text form and as the sentence of `text()`.
pub fn failed(error: &str, sentence: &str) -> Ended {
    (format!("Err.{error}\n"), format!("{sentence}\n"), Some(0))
}

/// The error `Other`, with its reason.
pub fn no_answer(host: &str, reason: &str) -> Ended {
    let error = format!("Other(\"{host}\", \"{reason}\")");
    failed(&error, &format!("no answer from {host}: {reason}"))
}

/// A server that gets the bare connections, each on its own thread, as long as the tests run.
pub fn listen(serve: impl Fn(TcpStream) + Send + Sync + 'static) -> String {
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

