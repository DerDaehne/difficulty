//! `https://` in `std.http` (spec §4.6j) against `openssl s_server`, with certificates made here.
//! Names that end in `.example` are this computer (`http_program`).

mod dif_command;
mod http_program;

use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use http_program::*;

// ---- certificates ----

const EC: &[&str] = &["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256"];
const RSA: &[&str] = &["-newkey", "rsa:2048"];
const ALL_TIME: [&str; 2] = ["20200101000000Z", "20991231000000Z"];

/// The folder with everything that openssl writes; the program runs in it too.
fn folder() -> &'static Path {
    static MADE: OnceLock<PathBuf> = OnceLock::new();
    MADE.get_or_init(|| {
        let name = format!("https-{}", std::process::id());
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(&folder).unwrap();
        in_folder(&folder, "authority", EC, None, "CA:TRUE", "", ALL_TIME);
        in_folder(&folder, "stranger", EC, None, "CA:TRUE", "", ALL_TIME);
        in_folder(
            &folder,
            "between",
            EC,
            Some("authority"),
            "CA:TRUE",
            "",
            ALL_TIME,
        );
        folder
    })
}

fn openssl(folder: &Path, args: &[&str]) {
    let out = Command::new("openssl")
        .args(args)
        .current_dir(folder)
        .stdin(Stdio::null())
        .output();
    let out = out.expect("these tests need the program openssl");
    assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
}

/// `name.pem` and `name.key`, signed by `issuer` or by itself.
fn in_folder(
    folder: &Path,
    name: &str,
    key: &[&str],
    issuer: Option<&str>,
    basic: &str,
    names: &str,
    [from, to]: [&str; 2],
) {
    let file = |ending: &str| format!("{name}.{ending}");
    let mut extensions = format!("basicConstraints=critical,{basic}\n");
    if !names.is_empty() {
        extensions += &format!("subjectAltName={names}\n");
    }
    fs::write(folder.join(file("ext")), extensions).unwrap();
    let subject = format!("/CN=test {name}");
    let (key_file, request) = (file("key"), file("csr"));
    let wish = [
        &[
            "req", "-new", "-nodes", "-subj", &subject, "-keyout", &key_file, "-out", &request,
        ],
        key,
    ];
    openssl(folder, &wish.concat());
    let (extensions, certificate) = (file("ext"), file("pem"));
    let mut sign = vec!["x509", "-req", "-in", &request, "-out", &certificate];
    sign.extend([
        "-extfile",
        &extensions,
        "-not_before",
        from,
        "-not_after",
        to,
    ]);
    let by = issuer.map(|i| [format!("{i}.pem"), format!("{i}.key")]);
    match &by {
        Some([pem, key]) => sign.extend(["-CA", pem, "-CAkey", key]),
        None => sign.extend(["-key", &key_file]),
    }
    openssl(folder, &sign);
}

/// The certificate of a server for `names`.
fn certificate(name: &str, key: &[&str], issuer: Option<&str>, names: &str, time: [&str; 2]) {
    in_folder(folder(), name, key, issuer, "CA:FALSE", names, time);
}

/// The usual one: for `www.example`, signed by the authority that the program knows.
fn usual() -> &'static str {
    static MADE: OnceLock<()> = OnceLock::new();
    MADE.get_or_init(|| certificate("usual", EC, Some("authority"), "DNS:www.example", ALL_TIME));
    "usual"
}

/// For the address of this computer, which needs no name server.
fn own_address() -> &'static str {
    static MADE: OnceLock<()> = OnceLock::new();
    MADE.get_or_init(|| certificate("address", EC, Some("authority"), "IP:127.0.0.1", ALL_TIME));
    "address"
}

// ---- servers ----

/// Ends the process with the test.
struct OpenSsl {
    child: Child,
    port: u16,
}

impl Drop for OpenSsl {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `openssl s_server` with the certificate `name`.
fn s_server(name: &str, more: &[&str]) -> OpenSsl {
    let (pem, key) = (format!("{name}.pem"), format!("{name}.key"));
    let mut command = Command::new("openssl");
    command.args(["s_server", "-quiet", "-accept", "127.0.0.1:0"]);
    command.args(["-cert", &pem, "-key", &key]).args(more);
    command.current_dir(folder()).stdin(Stdio::piped());
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let child = command
        .spawn()
        .expect("these tests need the program openssl");
    let mut server = OpenSsl { child, port: 0 };
    let start = Instant::now();
    while server.port == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "s_server does not start"
        );
        std::thread::sleep(Duration::from_millis(5));
        server.port = port_of(server.child.id()).unwrap_or(0);
    }
    server
}

/// The port that the system chose for the process; asked there, so that no connection disturbs it.
fn port_of(process: u32) -> Option<u16> {
    let open = fs::read_dir(format!("/proc/{process}/fd")).ok()?;
    let links = open.filter_map(|file| fs::read_link(file.ok()?.path()).ok());
    let sockets: Vec<String> = links.map(|l| l.to_string_lossy().into_owned()).collect();
    let all = fs::read_to_string("/proc/net/tcp").unwrap();
    let port = |line: &str| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let own = sockets.contains(&format!("socket:[{}]", fields.get(9)?));
        let port = fields[1].split(':').nth(1)?;
        (own && fields[3] == "0A").then(|| u16::from_str_radix(port, 16).unwrap())
    };
    all.lines().find_map(port)
}

/// A server that answers `GET /<name>.http` with that file, byte for byte.
fn files(name: &str, more: &[&str]) -> OpenSsl {
    s_server(name, &[&["-HTTP"], more].concat())
}

/// The name of a file with this answer.
fn page(answer: &str) -> String {
    static COUNT: Mutex<u32> = Mutex::new(0);
    let mut count = COUNT.lock().unwrap();
    *count += 1;
    let name = format!("page{count}.http");
    fs::write(folder().join(&name), answer).unwrap();
    name
}

fn hello() -> String {
    page("HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello")
}

/// Calls the program in the folder; it knows the certificate `authority`.
fn ask(function: &str, call: &str) -> Ended {
    ask_with("authority.pem", function, call)
}

fn ask_with(store: &str, function: &str, call: &str) -> Ended {
    let mut command = Command::new("timeout");
    command
        .args(["-s", "KILL", "60"])
        .arg(program())
        .arg(function);
    command.current_dir(folder()).env("SSL_CERT_FILE", store);
    ended(&mut command, call.as_bytes())
}

fn get(name: &str, port: u16, page: &str) -> Ended {
    ask("get", &format!("url https://{name}:{port}/{page}"))
}

fn insecure(host: &str, reason: &str) -> Ended {
    failed(
        &format!("Insecure(\"{host}\", \"{reason}\")"),
        &format!("no safe connection to {host}: {reason}"),
    )
}

// ---- what lies between ----

/// The bytes of both directions, as they are on the line.
type Line = Arc<Mutex<[Vec<u8>; 2]>>;

/// Passes connections on to `port`; the last `drop` records of the server are lost, the connection
/// then just ends.
fn between(port: u16, drop: usize) -> (u16, Line) {
    let line = Line::default();
    let notes = line.clone();
    let host = listen(move |client| {
        let server = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut from, mut to) = (client.try_clone().unwrap(), server.try_clone().unwrap());
        let sent = notes.clone();
        let before = sent.lock().unwrap()[0].len();
        std::thread::spawn(move || {
            let mut part = [0; 4096];
            while let Ok(n @ 1..) = from.read(&mut part) {
                sent.lock().unwrap()[0].extend(&part[..n]);
                let _ = to.write_all(&part[..n]);
            }
            let _ = to.shutdown(Shutdown::Write);
        });
        pass_records(server, client, drop, (&notes, before));
    });
    (host.rsplit(':').next().unwrap().parse().unwrap(), line)
}

fn pass_records(
    mut server: TcpStream,
    mut client: TcpStream,
    drop: usize,
    (notes, before): (&Line, usize),
) {
    let mut held = std::collections::VecDeque::new();
    while let Some(record) = read_record(&mut server) {
        let ends = says_the_end(&record);
        held.push_back(record);
        let keep = if asked(&notes.lock().unwrap()[0][before..]) {
            drop
        } else {
            0
        };
        while held.len() > keep {
            let next: Vec<u8> = held.pop_front().unwrap();
            notes.lock().unwrap()[1].extend(&next);
            let _ = client.write_all(&next);
        }
        // openssl now waits for the client, which has not heard of the end
        if ends && drop > 0 {
            break;
        }
    }
    let _ = client.shutdown(Shutdown::Both);
}

/// Whether the request is among these bytes of the client: before it, each side waits for all
/// records of the other. The last record of a handshake in TLS 1.3 looks the same but is shorter.
fn asked(mut sent: &[u8]) -> bool {
    while let [kind, _, _, high, low, rest @ ..] = sent {
        let length = usize::from(u16::from_be_bytes([*high, *low]));
        if *kind == 23 && length > 75 {
            return true;
        }
        sent = rest.get(length..).unwrap_or_default();
    }
    false
}

/// The notice that nothing follows: an alert, which TLS 1.3 packs into a record of 19 bytes.
fn says_the_end(record: &[u8]) -> bool {
    record[0] == 21 || (record[0] == 23 && record.len() == 5 + 19)
}

fn read_record(server: &mut TcpStream) -> Option<Vec<u8>> {
    let mut record = vec![0; 5];
    server.read_exact(&mut record).ok()?;
    let length = u16::from_be_bytes([record[3], record[4]]);
    record.resize(5 + usize::from(length), 0);
    server.read_exact(&mut record[5..]).ok()?;
    Some(record)
}

fn has(bytes: &[u8], word: &str) -> bool {
    bytes.windows(word.len()).any(|w| w == word.as_bytes())
}

// ---- what works ----

#[test]
fn both_versions_both_kinds_of_keys_and_all_ciphers_work() {
    certificate("rsa", RSA, Some("authority"), "DNS:www.example", ALL_TIME);
    let p384 = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-384"];
    certificate(
        "p384",
        &p384,
        Some("authority"),
        "DNS:www.example",
        ALL_TIME,
    );
    let page = hello();
    for name in [usual(), "rsa", "p384"] {
        for version in ["-tls1_2", "-tls1_3"] {
            for group in ["X25519", "P-256", "P-384"] {
                let server = files(name, &[version, "-groups", group]);
                let got = get("www.example", server.port, &page);
                assert_eq!(got, printed("hello"), "{name} {version} {group}");
            }
        }
    }
    for cipher in [
        "AES_128_GCM_SHA256",
        "AES_256_GCM_SHA384",
        "CHACHA20_POLY1305_SHA256",
    ] {
        let server = files(
            "rsa",
            &["-tls1_3", "-ciphersuites", &format!("TLS_{cipher}")],
        );
        assert_eq!(
            get("www.example", server.port, &page),
            printed("hello"),
            "{cipher}"
        );
    }
    for cipher in [
        "AES128-GCM-SHA256",
        "AES256-GCM-SHA384",
        "CHACHA20-POLY1305",
    ] {
        let server = files(
            "rsa",
            &["-tls1_2", "-cipher", &format!("ECDHE-RSA-{cipher}")],
        );
        assert_eq!(
            get("www.example", server.port, &page),
            printed("hello"),
            "{cipher}"
        );
    }
}

#[test]
fn a_name_by_wildcard_an_address_and_a_last_dot_are_the_right_name() {
    let names = "DNS:*.wide.example,IP:127.0.0.1";
    certificate("names", EC, Some("authority"), names, ALL_TIME);
    let (server, page) = (files("names", &[]), hello());
    for name in ["a.wide.example", "a.wide.example.", "127.0.0.1"] {
        assert_eq!(get(name, server.port, &page), printed("hello"), "{name}");
    }
    for name in ["wide.example", "a.b.wide.example", "www.example"] {
        let want = insecure(
            &format!("{name}:{}", server.port),
            "its certificate is for another name",
        );
        assert_eq!(get(name, server.port, &page), want);
    }
}

#[test]
fn a_certificate_between_that_the_server_sends_is_used() {
    certificate("deep", EC, Some("between"), "DNS:www.example", ALL_TIME);
    let page = hello();
    let server = files("deep", &["-cert_chain", "between.pem"]);
    assert_eq!(get("www.example", server.port, &page), printed("hello"));
    let server = files("deep", &[]);
    let reason = "its certificate comes from an issuer that this computer does not know";
    let want = insecure(&format!("www.example:{}", server.port), reason);
    assert_eq!(get("www.example", server.port, &page), want);
}

#[test]
fn a_long_answer_arrives_whole() {
    let body = "0123456789abcdef".repeat(200_000);
    let long = page(&format!(
        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    ));
    let server = files(usual(), &[]);
    assert!(get("www.example", server.port, &long) == printed(&body));
}

/// The object that `dif` carries does not fit everywhere; then it builds its own, once.
#[test]
fn where_the_carried_object_does_not_fit_dif_builds_one_and_keeps_it() {
    let (server, page) = (files(own_address(), &[]), hello());
    let place = folder().join("own-build");
    fs::create_dir_all(&place).unwrap();
    let real = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let script = format!(
        "#!/bin/sh\necho \"$*\" >>{}/calls\nexec {real} \"$@\"\n",
        place.display()
    );
    let cc = place.join("cc");
    fs::write(&cc, script).unwrap();
    fs::set_permissions(&cc, fs::Permissions::from_mode(0o755)).unwrap();
    let mut builds = Vec::new();
    for text in ["first", "second"] {
        let program = format!(
            "use std.http\n\nvoid|http.Err main() {{\n\tstr page = \
             try http.get(\"https://127.0.0.1:{}/{page}\")\n\tprint(\"{text} {{page}}\")\n}}\n",
            server.port
        );
        fs::write(place.join("a.dif"), program).unwrap();
        let mut dif = dif_command::dif();
        dif.args(["run", "a.dif"])
            .current_dir(&place)
            .env("CC", &cc);
        dif.env("XDG_CACHE_HOME", &place).env("DIF_TLS_BUILD", "1");
        dif.env("SSL_CERT_FILE", folder().join("authority.pem"));
        assert_eq!(ended(&mut dif, b""), printed(&format!("{text} hello")));
        let calls = fs::read_to_string(place.join("calls")).unwrap();
        builds.push(calls.matches("dif_tls.c").count());
    }
    assert_eq!(builds, [1, 1]);
}

// ---- what is refused ----

/// Nothing of the request reached the server or the line, not even in another form.
fn is_refused(name: &str, reason: &str, more: &[&str]) {
    for version in ["-tls1_2", "-tls1_3"] {
        let mut server = s_server(name, &[&[version], more].concat());
        let (port, line) = between(server.port, 0);
        let call = format!(
            "url https://www.example:{port}/secret-path\ntoken secret-token\n\nsecret-body"
        );
        let want = insecure(&format!("www.example:{port}"), reason);
        assert_eq!(ask("send", &call), want, "{name} {version}");
        server.child.kill().unwrap();
        let mut arrived = Vec::new();
        let mut out = server.child.stdout.take().unwrap();
        out.read_to_end(&mut arrived).unwrap();
        assert_eq!(text(&arrived), "");
        let line = line.lock().unwrap();
        assert!(!line[0].is_empty() && !has(&line[0], "secret") && !has(&line[0], "HTTP/"));
    }
}

#[test]
fn a_certificate_that_is_not_right_is_refused_before_anything_is_sent() {
    let past = ["20200101000000Z", "20200201000000Z"];
    let future = ["20980101000000Z", "20991231000000Z"];
    let (own, right) = (Some("authority"), "DNS:www.example");
    certificate("expired", EC, own, right, past);
    certificate("future", EC, own, right, future);
    certificate("other", EC, own, "DNS:other.example", ALL_TIME);
    certificate("unknown", RSA, Some("stranger"), right, ALL_TIME);
    certificate("self", EC, None, right, ALL_TIME);
    certificate("all", EC, Some("stranger"), "DNS:other.example", past);
    let unknown = "comes from an issuer that this computer does not know";
    for (name, reason) in [
        ("expired", "has expired"),
        (
            "future",
            "is not valid yet (or the clock of this computer is wrong)",
        ),
        ("other", "is for another name"),
        ("unknown", unknown),
        ("self", "is signed by itself"),
        (
            "all",
            &format!("{unknown} and is for another name and has expired"),
        ),
    ] {
        is_refused(name, &format!("its certificate {reason}"), &[]);
    }
}

#[test]
fn a_server_certificate_signs_no_other_certificate() {
    certificate("leaf", EC, Some("authority"), "DNS:leaf.example", ALL_TIME);
    certificate("forged", EC, Some("leaf"), "DNS:www.example", ALL_TIME);
    let reason = "its certificate comes from an issuer that this computer does not know";
    is_refused("forged", reason, &["-cert_chain", "leaf.pem"]);
}

#[test]
fn older_versions_of_tls_are_refused() {
    for version in ["-tls1", "-tls1_1"] {
        let server = files(usual(), &[version, "-cipher", "ALL:@SECLEVEL=0"]);
        let other = format!("127.0.0.1:{}", server.port);
        let client = [
            "s_client",
            "-connect",
            &other,
            version,
            "-cipher",
            "ALL:@SECLEVEL=0",
        ];
        openssl(folder(), &client); // the server works, for who wants that
        let reason = "the server speaks neither TLS 1.2 nor TLS 1.3";
        let want = insecure(&format!("www.example:{}", server.port), reason);
        assert_eq!(get("www.example", server.port, &hello()), want, "{version}");
    }
}

const NOTHING_IN_COMMON: &str = "the server accepts nothing that this program offers: TLS 1.2 \
     and 1.3 with modern encryption, and no certificate of its own";

#[test]
fn a_server_with_old_encryption_only_is_refused_in_words() {
    const OLD: &str = "ECDHE-ECDSA-AES128-SHA:ECDHE-RSA-AES128-SHA:@SECLEVEL=0";
    let server = files(usual(), &["-tls1_2", "-cipher", OLD]);
    let other = format!("127.0.0.1:{}", server.port);
    let client = ["s_client", "-connect", &other, "-tls1_2", "-cipher", OLD];
    openssl(folder(), &client); // the server works, for who wants that
    let want = insecure(&format!("www.example:{}", server.port), NOTHING_IN_COMMON);
    assert_eq!(get("www.example", server.port, &hello()), want);
}

#[test]
fn an_alert_of_the_server_is_a_sentence_and_its_number_stays_where_none_fits() {
    for (alert, reason) in [
        (40, NOTHING_IN_COMMON),
        (47, "the server refuses the handshake (TLS alert 47)"),
        (70, "the server speaks neither TLS 1.2 nor TLS 1.3"),
        (
            71,
            "the server wants stronger encryption than this program offers",
        ),
        (80, "the server reports an error of its own"),
        (112, "the server does not know this name"),
        (120, "the server does not speak HTTP/1.1"),
    ] {
        let host = listen(move |mut stream| {
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(&[21, 3, 3, 0, 2, 2, alert]);
        });
        let got = ask("get", &format!("url https://{host}/"));
        assert_eq!(got, insecure(&host, reason), "{alert}");
    }
}

#[test]
fn a_server_without_tls_gets_no_request() {
    let received = Arc::new(Mutex::new(Vec::new()));
    let notes = received.clone();
    let host = listen(move |mut stream| {
        let mut part = [0; 4096];
        let n = stream.read(&mut part).unwrap();
        notes.lock().unwrap().extend(&part[..n]);
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\ncontent-length: 2\r\n\r\nno");
    });
    let got = ask(
        "get",
        &format!("url https://{host}/secret-path\ntoken secret-token"),
    );
    assert_eq!(got, insecure(&host, "what the server answers is not TLS"));
    let received = received.lock().unwrap();
    assert!(!received.is_empty() && !has(&received, "secret") && !has(&received, "GET"));
}

#[test]
fn a_server_that_ends_during_the_handshake_is_refused() {
    let host = listen(|mut stream| {
        let _ = stream.read(&mut [0; 4096]);
    });
    let got = ask("get", &format!("url https://{host}/"));
    assert_eq!(
        got,
        insecure(
            &host,
            "the server ended the connection during the handshake"
        )
    );
}

// ---- the certificates of this computer ----

/// `stores` maps files to what they hold; the program then runs beside them without SSL_CERT_FILE.
fn with_stores(name: &str, stores: &[(&str, Vec<u8>)], port: u16, page: &str) -> Ended {
    let place = folder().join(name);
    fs::create_dir_all(place.join("stores/folder")).unwrap();
    for (file, content) in stores {
        fs::write(place.join("stores").join(file), content).unwrap();
    }
    let mut command = Command::new("timeout");
    command.args(["-s", "KILL", "60"]).arg(program()).arg("get");
    command.current_dir(place).env_remove("SSL_CERT_FILE");
    ended(
        &mut command,
        format!("url https://www.example:{port}/{page}").as_bytes(),
    )
}

#[test]
fn certificates_are_looked_for_in_one_place_after_the_other() {
    let (server, page) = (files(usual(), &[]), hello());
    let pem = |name: &str| fs::read(folder().join(format!("{name}.pem"))).unwrap();
    for (name, stores) in [
        ("first", vec![("first.pem", pem("authority"))]),
        ("second", vec![("second.pem", pem("authority"))]),
        (
            "empty-first",
            vec![("first.pem", vec![]), ("second.pem", pem("authority"))],
        ),
        (
            "only-folder",
            vec![
                ("folder/a.pem", pem("stranger")),
                ("folder/b.pem", pem("authority")),
            ],
        ),
    ] {
        let got = with_stores(name, &stores, server.port, &page);
        assert_eq!(got, printed("hello"), "{name}");
    }
    let looked = "no certificates found on this computer, install the package ca-certificates; \
        looked in stores/first.pem, stores/second.pem, stores/folder";
    let want = insecure(&format!("www.example:{}", server.port), looked);
    assert_eq!(with_stores("none", &[], server.port, &page), want);
    let stores = [("first.pem", b"no certificate\n".to_vec())];
    assert_eq!(with_stores("useless", &stores, server.port, &page), want);
}

#[test]
fn a_chosen_file_without_certificates_is_an_error_and_nothing_else_is_read() {
    let (server, page) = (files(usual(), &[]), hello());
    fs::write(folder().join("empty.pem"), "").unwrap();
    for store in ["empty.pem", "missing.pem"] {
        let reason =
            format!("no certificates found in {store}, which the variable SSL_CERT_FILE names");
        let call = format!("url https://www.example:{}/{page}", server.port);
        let want = insecure(&format!("www.example:{}", server.port), &reason);
        assert_eq!(ask_with(store, "get", &call), want);
    }
}

#[test]
fn a_broken_certificate_makes_the_others_of_the_file_not_useless() {
    let (server, page) = (files(usual(), &[]), hello());
    let good = fs::read_to_string(folder().join("authority.pem")).unwrap();
    let other = fs::read_to_string(folder().join("stranger.pem")).unwrap();
    let lines: Vec<&str> = other.lines().collect();
    let cut = [&lines[..2], &lines[lines.len() - 1..]].concat().join("\n") + "\n";
    let not_base64 = other.replace(lines[2], "!!!!");
    let wrong_bytes = other.replace(lines[1], &"A".repeat(64));
    for (k, broken) in [cut, not_base64, wrong_bytes].iter().enumerate() {
        let store = format!("broken{k}.pem");
        fs::write(folder().join(&store), format!("{broken}{good}")).unwrap();
        let call = format!("url https://www.example:{}/{page}", server.port);
        assert_eq!(ask_with(&store, "get", &call), printed("hello"), "{k}");
    }
}

#[test]
fn without_random_numbers_there_is_no_connection() {
    let (server, page) = (files(usual(), &[]), hello());
    let mut command = Command::new("timeout");
    command.args(["-s", "KILL", "60"]).arg(program()).arg("get");
    command
        .current_dir(folder())
        .env("SSL_CERT_FILE", "authority.pem");
    let call = format!("url https://www.example:{}/{page}", server.port);
    let got = ended(command.env("TEST_NO_RANDOM", "1"), call.as_bytes());
    let reason = "this computer gives no random numbers";
    assert_eq!(
        got,
        insecure(&format!("www.example:{}", server.port), reason)
    );
}

// ---- time, ends and early answers ----

fn ends_in_time(host: &str) {
    let start = Instant::now();
    let got = ask("send", &format!("url https://{host}/\nlimit 400"));
    let error = format!("TimedOut(\"{host}\")");
    assert_eq!(
        got,
        failed(&error, &format!("{host} did not answer in time"))
    );
    let took = start.elapsed();
    assert!(
        took >= Duration::from_millis(400) && took < Duration::from_secs(10),
        "{took:?}"
    );
}

#[test]
fn a_server_that_hangs_or_trickles_in_the_handshake_ends_at_the_limit() {
    ends_in_time(&listen(|stream| {
        std::thread::sleep(Duration::from_secs(70));
        drop(stream);
    }));
    ends_in_time(&listen(|mut stream| {
        let _ = stream.write_all(&[22, 3, 3, 0x40, 0]);
        while stream.write_all(&[2]).is_ok() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }));
}

#[test]
fn a_server_that_hangs_after_the_handshake_ends_at_the_limit() {
    let server = s_server(usual(), &[]);
    ends_in_time(&format!("www.example:{}", server.port));
}

#[test]
fn an_end_without_notice_is_an_error_where_it_ends_the_answer() {
    let open = page("HTTP/1.1 200 OK\r\n\r\nall of it");
    let stated = page("HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nall of it");
    for version in ["-tls1_2", "-tls1_3"] {
        let server = files(usual(), &[version]);
        let (whole, _) = between(server.port, 0);
        assert_eq!(get("www.example", whole, &open), printed("all of it"));
        let (cut, _) = between(server.port, 1);
        let want = no_answer(
            &format!("www.example:{cut}"),
            "the connection broke before the whole answer was there",
        );
        assert_eq!(get("www.example", cut, &open), want, "{version}");
        assert_eq!(get("www.example", cut, &stated), printed("all of it"));
    }
}

#[test]
fn an_answer_that_is_cut_in_the_middle_is_an_error() {
    let body = "x".repeat(100_000);
    for head in [format!("content-length: {}\r\n", body.len()), String::new()] {
        let long = page(&format!("HTTP/1.1 200 OK\r\n{head}\r\n{body}"));
        let server = files(usual(), &[]);
        for lost in [2, 3, 5] {
            let (port, _) = between(server.port, lost);
            let want = no_answer(
                &format!("www.example:{port}"),
                "the connection broke before the whole answer was there",
            );
            assert_eq!(get("www.example", port, &long), want);
        }
    }
}

#[test]
fn an_answer_that_comes_while_the_body_is_still_sent_is_read() {
    let mut server = s_server(usual(), &[]);
    // nobody reads what the server prints, so it stops taking the body
    let answer = "HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nearly";
    let mut input = server.child.stdin.take().unwrap();
    input.write_all(answer.as_bytes()).unwrap();
    let body = "b".repeat(20_000_000);
    let call = format!(
        "url https://www.example:{}/\nmethod POST\nlimit 2000\n\n{body}",
        server.port
    );
    let got = ask("send", &call);
    drop(input);
    assert_eq!(got, printed("status 200\ncontent-length=5\nbody=early"));
}

// ---- secrets and redirects ----

#[test]
fn a_token_arrives_and_is_never_on_the_line() {
    for version in ["-tls1_2", "-tls1_3"] {
        let mut server = s_server(usual(), &[version]);
        let (port, line) = between(server.port, 0);
        let answer = "HTTP/1.1 200 OK\r\ncontent-length: 13\r\n\r\nsecret-answer";
        let mut input = server.child.stdin.take().unwrap();
        input.write_all(answer.as_bytes()).unwrap();
        let url = format!("url https://www.example:{port}/secret-path");
        let got = ask(
            "post_text",
            &format!("{url}\nx-key secret-key\n\nsecret-body"),
        );
        assert_eq!(got, printed("secret-answer"));
        let call = format!("{url}\ntoken secret-token");
        input.write_all(answer.as_bytes()).unwrap();
        assert_eq!(ask("get", &call), printed("secret-answer"));
        std::thread::sleep(Duration::from_millis(200));
        server.child.kill().unwrap();
        let mut arrived = Vec::new();
        let mut out = server.child.stdout.take().unwrap();
        out.read_to_end(&mut arrived).unwrap();
        for word in [
            "secret-path",
            "secret-key",
            "secret-body",
            "Bearer secret-token",
        ] {
            assert!(has(&arrived, word), "{word}");
        }
        let line = line.lock().unwrap();
        assert!(
            has(&line[0], "www.example"),
            "the name of the server is in clear"
        );
        assert!(!has(&line[0], "secret") && !has(&line[1], "secret"));
    }
}

#[test]
fn a_redirect_goes_up_to_https_and_never_down() {
    let asked = Arc::new(Mutex::new(0));
    let count = asked.clone();
    let server = files(usual(), &[]);
    let target = format!("https://www.example:{}/{}", server.port, hello());
    let plain = listen(move |mut stream| {
        *count.lock().unwrap() += 1;
        let _ = stream.read(&mut [0; 4096]);
        let answer =
            format!("HTTP/1.1 302 Found\r\nlocation: {target}\r\ncontent-length: 0\r\n\r\n");
        let _ = stream.write_all(answer.as_bytes());
    });
    assert_eq!(
        ask("get", &format!("url http://{plain}/")),
        printed("hello")
    );
    assert_eq!(*asked.lock().unwrap(), 1);
    let down = format!("http://{plain}/");
    let down_page = page(&format!(
        "HTTP/1.1 302 Found\r\nlocation: {down}\r\ncontent-length: 0\r\n\r\n"
    ));
    let host = format!("www.example:{}", server.port);
    let want = failed(
        &format!("Redirected(\"{host}\", \"{down}\")"),
        &format!("{host} sends the request on to {plain}, and that is not followed"),
    );
    assert_eq!(get("www.example", server.port, &down_page), want);
    assert_eq!(
        *asked.lock().unwrap(),
        1,
        "no request went to the plain server"
    );
}
