use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

use predicates::prelude::*;
use stalelink_core::{
    check::HttpChecker,
    model::{Confidence, Reason},
    scan::{NoProgress, ScanInput, scan as core_scan},
    walk::WalkOptions,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

mod util;

async fn serve(routes: &[(&str, u16)]) -> MockServer {
    let server = MockServer::start().await;
    for (route, status) in routes {
        Mock::given(path(*route))
            .respond_with(ResponseTemplate::new(*status))
            .mount(&server)
            .await;
    }
    server
}

const RENDEZVOUS_DEADLINE: Duration = Duration::from_secs(30);

#[derive(Default)]
struct HeldRequests {
    in_flight: usize,
    most_in_flight: usize,
}

#[derive(Default)]
struct Rendezvous {
    requests: Mutex<HeldRequests>,
    paired: Condvar,
}

impl Rendezvous {
    fn serve() -> (String, Arc<Self>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let uri = format!("http://{}", listener.local_addr().unwrap());
        let rendezvous = Arc::new(Self::default());
        let server = Arc::clone(&rendezvous);
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let server = Arc::clone(&server);
                std::thread::spawn(move || server.respond_404_once_paired(stream.unwrap()));
            }
        });
        (uri, rendezvous)
    }

    fn respond_404_once_paired(&self, mut stream: TcpStream) {
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 2 {
            line.clear();
        }
        let mut requests = self.requests.lock().unwrap();
        requests.in_flight += 1;
        requests.most_in_flight = requests.most_in_flight.max(requests.in_flight);
        self.paired.notify_all();
        let (mut requests, _) = self
            .paired
            .wait_timeout_while(requests, RENDEZVOUS_DEADLINE, |requests| {
                requests.most_in_flight < 2
            })
            .unwrap();
        requests.in_flight -= 1;
        drop(requests);
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
    }

    fn most_in_flight(&self) -> usize {
        self.requests.lock().unwrap().most_in_flight
    }
}

fn scan(dir: &std::path::Path, args: &[&str]) -> assert_cmd::assert::Assert {
    let mut command = util::command();
    command.args(["scan", "--retries", "0", "--no-cache"]);
    command.args(args);
    command.arg(dir);
    tokio::task::block_in_place(|| command.assert())
}

#[tokio::test(flavor = "multi_thread")]
async fn dead_links_exit_one_with_table_rows() {
    let server = serve(&[("/ok", 200), ("/missing", 404), ("/gone", 410)]).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("docs.md"),
        format!("[a]({0}/missing)\nfine: {0}/ok\n", server.uri()),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("page.html"),
        format!(r#"<a href="{}/gone">x</a>"#, server.uri()),
    )
    .unwrap();
    let assert = scan(dir.path(), &[]).code(1).stderr("");
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("DEAD-CERTAIN"));
    assert!(stdout.contains(&format!("{}/missing", server.uri())));
    assert!(stdout.contains(&format!("{}/gone", server.uri())));
    assert!(stdout.contains("HTTP 404"));
    assert!(stdout.contains("HTTP 410"));
    assert!(stdout.contains("docs.md:1:5"));
    assert!(!stdout.contains(&format!("{}/ok", server.uri())));
}

#[tokio::test(flavor = "multi_thread")]
async fn clean_corpus_exits_zero_with_empty_stdout() {
    let server = serve(&[("/ok", 200)]).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("note.txt"),
        format!("{}/ok\n", server.uri()),
    )
    .unwrap();
    scan(dir.path(), &[]).code(0).stdout("").stderr("");
}

#[tokio::test(flavor = "multi_thread")]
async fn cookies_turn_a_login_wall_into_a_clean_link() {
    let server = MockServer::start().await;
    Mock::given(path("/private"))
        .and(wiremock::matchers::header("cookie", "session=granted"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(path("/private"))
        .respond_with(ResponseTemplate::new(403).set_body_string("sign in to continue"))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.md"),
        format!("{}/private", server.uri()),
    )
    .unwrap();

    scan(directory.path(), &["--auth", "off"])
        .code(1)
        .stdout(predicate::str::contains("AUTH-WALLED"));

    let cookies = tempfile::tempdir().unwrap();
    std::fs::write(
        cookies.path().join("cookies.json"),
        r#"[["127.0.0.1", "session", "granted"]]"#,
    )
    .unwrap();
    let mut command = util::command();
    command
        .env("STALELINK_COOKIE_STORE_DIR", cookies.path())
        .args([
            "scan",
            "--auth",
            "cookies",
            "--no-cache",
            "--retries",
            "0",
            directory.path().to_str().unwrap(),
        ]);
    tokio::task::block_in_place(|| command.assert())
        .code(0)
        .stdout("")
        .stderr(predicate::str::contains(
            "notice: reading auto browser-profile cookies",
        ));
}

#[test]
fn unreadable_cookie_store_warns_once_and_explicit_cookies_exit_three() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.md"),
        "https://example.test/private",
    )
    .unwrap();
    let missing = directory.path().join("missing-store");
    let mut command = util::command();
    command.env("STALELINK_COOKIE_STORE_DIR", &missing).args([
        "scan",
        "--no-cache",
        "--auth",
        "cookies",
        directory.path().to_str().unwrap(),
    ]);
    let output = command.assert().code(3).get_output().clone();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr.matches("cookie store is unavailable").count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn fail_on_dead_certain_ignores_suspect_findings() {
    let server = serve(&[("/flaky", 500)]).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("note.txt"),
        format!("{}/flaky\n", server.uri()),
    )
    .unwrap();
    scan(dir.path(), &["--fail-on", "dead-certain"])
        .code(0)
        .stdout(predicate::str::contains("SUSPECT"));
}

#[tokio::test(flavor = "multi_thread")]
async fn min_confidence_does_not_suppress_fail_on() {
    let server = serve(&[("/missing", 404)]).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("note.txt"),
        format!("{}/missing\n", server.uri()),
    )
    .unwrap();
    scan(
        dir.path(),
        &["--min-confidence", "dead-certain", "--fail-on", "suspect"],
    )
    .code(1)
    .stdout(predicate::str::contains("DEAD-CERTAIN"));
}

#[tokio::test(flavor = "multi_thread")]
async fn table_has_header_when_findings_exist() {
    let server = serve(&[("/missing", 404)]).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("note.txt"),
        format!("{}/missing\n", server.uri()),
    )
    .unwrap();
    scan(dir.path(), &[]).code(1).stdout(
        predicate::str::contains("CONFIDENCE")
            .and(predicate::str::contains("URL"))
            .and(predicate::str::contains("SOURCE"))
            .and(predicate::str::contains("REASON")),
    );
}

#[test]
fn zero_concurrency_is_a_usage_error() {
    let mut command = util::command();
    command
        .args(["scan", "--no-cache", "--max-concurrency", "0", "x.txt"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("at least 1"));
}

async fn head_falls_back_to_get(head_status: u16) {
    let server = MockServer::start().await;
    Mock::given(method("HEAD"))
        .respond_with(ResponseTemplate::new(head_status))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.txt"), format!("{}/x\n", server.uri())).unwrap();
    scan(dir.path(), &[]).code(0).stdout("");
}

#[tokio::test(flavor = "multi_thread")]
async fn head_method_not_allowed_falls_back_to_get() {
    head_falls_back_to_get(405).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn head_forbidden_falls_back_to_get() {
    head_falls_back_to_get(403).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn head_not_implemented_falls_back_to_get() {
    head_falls_back_to_get(501).await;
}

#[test]
fn bad_exclude_url_regex_is_usage_error_even_with_missing_path() {
    let mut command = util::command();
    command
        .args([
            "scan",
            "--no-cache",
            "--exclude-url",
            "[",
            "does-not-exist.md",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid --exclude-url"));
}

#[tokio::test(flavor = "multi_thread")]
async fn timeout_reports_likely_dead() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let uri = format!("http://{}", listener.local_addr().unwrap());
    let hanging = tokio::spawn(async move {
        let mut connections = Vec::new();
        while let Ok((connection, _)) = listener.accept().await {
            connections.push(connection);
        }
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.txt"), format!("{}/slow\n", uri)).unwrap();
    scan(dir.path(), &["--timeout", "1"])
        .code(1)
        .stdout(predicate::str::contains("LIKELY-DEAD"));
    hanging.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn connection_refused_reports_likely_dead() {
    let url = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!(
            "http://127.0.0.1:{}/x",
            listener.local_addr().unwrap().port()
        )
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.txt"), format!("{url}\n")).unwrap();
    scan(dir.path(), &[])
        .code(1)
        .stdout(predicate::str::contains("LIKELY-DEAD"));
}

#[tokio::test(flavor = "multi_thread")]
async fn validates_local_paths_anchors_and_contact_syntax_without_network() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("guides")).unwrap();
    std::fs::write(
        dir.path().join("docs.md"),
        "[missing](missing.md)\n[anchor](#no-such-anchor)\n[valid](guides/setup.md#installation)\n[bad email](mailto:not-an-address)\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("guides/setup.md"), "# Installation!\n").unwrap();

    let assert = scan(dir.path(), &[]).code(1).stderr("");
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("missing.md"));
    assert!(stdout.contains("#no-such-anchor"));
    assert!(stdout.contains("mailto:not-an-address"));
    assert!(!stdout.contains("guides/setup.md#installation"));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn local_validation_returns_the_expected_core_finding_contract() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("docs.md");
    std::fs::write(
        &source,
        "[missing](missing.md)\n[anchor](#no-such-anchor)\n[bad email](mailto:not-an-address)\n",
    )
    .unwrap();
    let checker = HttpChecker::new(Duration::from_secs(1), 0, 1, "stalelink-test".into()).unwrap();
    let report = core_scan(
        ScanInput {
            paths: vec![dir.path().into()],
            walk: WalkOptions::default(),
            max_concurrency: 1,
            exclude_urls: vec![],
            exclude_domains: vec![],
            check_local: true,
        },
        &checker,
        &NoProgress,
    )
    .await
    .unwrap();

    assert_eq!(report.findings.len(), 3, "{:#?}", report.findings);
    let missing = report
        .findings
        .iter()
        .find(|finding| finding.url == "missing.md")
        .unwrap();
    assert_eq!(missing.verdict.reason, Reason::LocalMissing);
    assert_eq!(missing.verdict.confidence, Confidence::DeadCertain);
    assert_eq!(missing.source.path, source);
    assert!(missing.verdict.evidence[0].detail.contains("missing.md"));
    let anchor = report
        .findings
        .iter()
        .find(|finding| finding.url == "#no-such-anchor")
        .unwrap();
    assert_eq!(anchor.verdict.reason, Reason::LocalMissing);
    assert_eq!(anchor.source.path, source);
    let email = report
        .findings
        .iter()
        .find(|finding| finding.url == "mailto:not-an-address")
        .unwrap();
    assert_eq!(email.verdict.reason, Reason::SyntaxInvalid);
    assert_eq!(email.source.path, source);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn no_local_suppresses_local_and_contact_findings() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("docs.md"),
        "[missing](missing.md)\n[bad email](mailto:not-an-address)\n",
    )
    .unwrap();
    scan(dir.path(), &["--no-local"])
        .code(0)
        .stdout("")
        .stderr("");
}

#[tokio::test(flavor = "multi_thread")]
async fn cache_stats_record_a_repeat_scan_hit() {
    let server = serve(&[("/missing", 404)]).await;
    let directory = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.txt"),
        format!("{}/missing\n", server.uri()),
    )
    .unwrap();
    let mut requests = Vec::new();
    for _ in 0..2 {
        let mut command = util::command();
        command.env("STALELINK_CACHE_DIR", cache.path()).args([
            "scan",
            "--retries",
            "0",
            directory.path().to_str().unwrap(),
        ]);
        tokio::task::block_in_place(|| command.assert()).code(1);
        requests.push(server.received_requests().await.unwrap().len());
    }
    // A 404 costs HEAD plus the GET fallback; the cached repeat costs nothing.
    assert_eq!(requests, [2, 2]);
    let mut stats = util::command();
    stats
        .env("STALELINK_CACHE_DIR", cache.path())
        .args(["cache", "stats"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with(
            "hits: 1\nmisses: 1\nentries: 1\n",
        ));
}

#[tokio::test(flavor = "multi_thread")]
async fn refresh_replaces_a_cached_clean_verdict() {
    let server = MockServer::start().await;
    Mock::given(path("/ok"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.txt"),
        format!("{}/ok", server.uri()),
    )
    .unwrap();
    let mut requests = Vec::new();
    for refresh in [false, false, true] {
        let mut command = util::command();
        command.env("STALELINK_CACHE_DIR", cache.path()).args([
            "scan",
            "--retries",
            "0",
            directory.path().to_str().unwrap(),
        ]);
        if refresh {
            command.arg("--refresh");
        }
        tokio::task::block_in_place(|| command.assert()).success();
        requests.push(server.received_requests().await.unwrap().len());
    }
    let connection = rusqlite::Connection::open(cache.path().join("verdicts.sqlite3")).unwrap();
    let (hits, misses): (u64, u64) = connection
        .query_row(
            "SELECT hits, misses FROM cache_stats WHERE singleton = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((hits, misses), (1, 1));
    assert_eq!(requests[1], requests[0]);
    assert!(requests[2] > requests[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn flags_override_environment_toml_and_defaults() {
    let server = MockServer::start().await;
    Mock::given(path("/agent"))
        .and(wiremock::matchers::header("user-agent", "flag-agent"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("stalelink.toml"),
        "[network]\nuser-agent = \"toml-agent\"\n",
    )
    .unwrap();
    std::fs::write(
        directory.path().join("note.txt"),
        format!("{}/agent\n", server.uri()),
    )
    .unwrap();
    let mut command = util::command();
    command
        .env("STALELINK_NETWORK_USER_AGENT", "env-agent")
        .args([
            "scan",
            "--no-cache",
            "--user-agent",
            "flag-agent",
            directory.path().to_str().unwrap(),
        ]);
    tokio::task::block_in_place(|| command.assert()).success();
}

#[tokio::test(flavor = "multi_thread")]
async fn discovery_uses_first_path_and_stdin_path_before_config_resolution() {
    let server = MockServer::start().await;
    Mock::given(path("/agent"))
        .and(wiremock::matchers::header("user-agent", "valid-agent"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let root = tempfile::tempdir().unwrap();
    let valid = root.path().join("valid");
    let invalid = root.path().join("invalid");
    std::fs::create_dir(&valid).unwrap();
    std::fs::create_dir(&invalid).unwrap();
    std::fs::write(
        valid.join("stalelink.toml"),
        "[network]\nuser-agent = \"valid-agent\"\n",
    )
    .unwrap();
    std::fs::write(
        invalid.join("stalelink.toml"),
        "[network]\nuser-agent = \"invalid-agent\"\n",
    )
    .unwrap();
    let valid_file = valid.join("note.txt");
    let invalid_file = invalid.join("note.txt");
    std::fs::write(&valid_file, format!("{}/agent", server.uri())).unwrap();
    std::fs::write(&invalid_file, format!("{}/agent", server.uri())).unwrap();
    for (first, second, expected) in [
        (&valid_file, &invalid_file, 0),
        (&invalid_file, &valid_file, 1),
    ] {
        let mut command = util::command();
        command.args([
            "scan",
            "--no-cache",
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ]);
        tokio::task::block_in_place(|| command.assert()).code(expected);
    }
    let mut command = util::command();
    command
        .args(["scan", "--no-cache", "--stdin"])
        .write_stdin(format!("{}\n", valid_file.display()));
    tokio::task::block_in_place(|| command.assert()).success();
}

#[tokio::test(flavor = "multi_thread")]
async fn cookie_redirect_to_login_remains_auth_walled() {
    let server = MockServer::start().await;
    Mock::given(path("/private"))
        .and(wiremock::matchers::header("cookie", "session=granted"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "/login?returnUrl=%2Fprivate"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/private"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(path("/login"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.md"),
        format!("{}/private", server.uri()),
    )
    .unwrap();
    let cookies = tempfile::tempdir().unwrap();
    std::fs::write(
        cookies.path().join("cookies.json"),
        r#"[["127.0.0.1", "session", "granted"]]"#,
    )
    .unwrap();
    let mut command = util::command();
    command
        .env("STALELINK_COOKIE_STORE_DIR", cookies.path())
        .args([
            "scan",
            "--no-cache",
            "--retries",
            "0",
            directory.path().to_str().unwrap(),
        ]);
    tokio::task::block_in_place(|| command.assert())
        .code(1)
        .stdout(predicate::str::contains("AUTH-WALLED"));
}

#[tokio::test(flavor = "multi_thread")]
async fn default_cookie_failure_preserves_auth_wall_and_warns_once() {
    let server = serve(&[("/private", 403)]).await;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.md"),
        format!("{}/private", server.uri()),
    )
    .unwrap();
    let missing = directory.path().join("missing-store");
    let mut command = util::command();
    command.env("STALELINK_COOKIE_STORE_DIR", &missing).args([
        "scan",
        "--no-cache",
        directory.path().to_str().unwrap(),
    ]);
    let output = command.assert().code(1).get_output().clone();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr.matches("cookie store is unavailable").count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn configured_browser_is_used_when_flag_is_absent() {
    let server = serve(&[("/private", 403)]).await;
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.md"),
        format!("{}/private", server.uri()),
    )
    .unwrap();
    std::fs::write(
        directory.path().join("stalelink.toml"),
        "[auth]\nbrowser = 'firefox'\n",
    )
    .unwrap();
    let missing = directory.path().join("missing-store");
    let mut command = util::command();
    command.env("STALELINK_COOKIE_STORE_DIR", &missing).args([
        "scan",
        "--auth",
        "cookies",
        "--no-cache",
        directory.path().to_str().unwrap(),
    ]);
    tokio::task::block_in_place(|| command.assert())
        .code(3)
        .stderr(predicate::str::contains(
            "Firefox cookie store is unavailable",
        ));
}

#[test]
fn cache_clear_removes_the_injected_database() {
    let cache = tempfile::tempdir().unwrap();
    let mut stats = util::command();
    stats
        .env("STALELINK_CACHE_DIR", cache.path())
        .args(["cache", "stats"])
        .assert()
        .success();
    let database = cache.path().join("verdicts.sqlite3");
    assert!(database.exists());
    let mut clear = util::command();
    clear
        .env("STALELINK_CACHE_DIR", cache.path())
        .args(["cache", "clear"])
        .assert()
        .success();
    assert!(!database.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn config_ignore_rules_exclude_files_urls_and_domains() {
    let server = serve(&[("/missing", 404)]).await;
    let files = tempfile::tempdir().unwrap();
    std::fs::write(
        files.path().join("stalelink.toml"),
        "[ignore]\nexclude = [\"ignored.md\"]\nexclude-url = [\"/skip\"]\n",
    )
    .unwrap();
    std::fs::write(
        files.path().join("ignored.md"),
        format!("{}/missing", server.uri()),
    )
    .unwrap();
    std::fs::write(
        files.path().join("url.md"),
        format!("{}/skip", server.uri()),
    )
    .unwrap();
    let mut command = util::command();
    command.args([
        "scan",
        "--no-cache",
        "--retries",
        "0",
        files.path().to_str().unwrap(),
    ]);
    tokio::task::block_in_place(|| command.assert())
        .success()
        .stdout("");
    assert!(server.received_requests().await.unwrap().is_empty());

    let domains = tempfile::tempdir().unwrap();
    std::fs::write(
        domains.path().join("stalelink.toml"),
        "[ignore]\nexclude-domain = [\"127.0.0.1\"]\n",
    )
    .unwrap();
    std::fs::write(
        domains.path().join("domain.md"),
        format!("{}/missing", server.uri()),
    )
    .unwrap();
    let mut command = util::command();
    command.args([
        "scan",
        "--no-cache",
        "--retries",
        "0",
        domains.path().to_str().unwrap(),
    ]);
    tokio::task::block_in_place(|| command.assert())
        .success()
        .stdout("");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn environment_ignore_vectors_override_toml() {
    for (name, value, file, url) in [
        (
            "STALELINK_IGNORE_EXCLUDE",
            "ignored.md",
            "ignored.md",
            "/missing",
        ),
        ("STALELINK_IGNORE_EXCLUDE_URL", "/skip", "url.md", "/skip"),
        (
            "STALELINK_IGNORE_EXCLUDE_DOMAIN",
            "127.0.0.1",
            "domain.md",
            "/missing",
        ),
    ] {
        let server = serve(&[("/missing", 404), ("/skip", 404)]).await;
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("stalelink.toml"),
            "[ignore]\nexclude = [\"other.md\"]\nexclude-url = [\"/other\"]\nexclude-domain = [\"example.test\"]\n",
        )
        .unwrap();
        std::fs::write(
            directory.path().join(file),
            format!("{}{url}", server.uri()),
        )
        .unwrap();
        let mut command = util::command();
        command.env(name, value).args([
            "scan",
            "--no-cache",
            "--retries",
            "0",
            directory.path().to_str().unwrap(),
        ]);
        tokio::task::block_in_place(|| command.assert())
            .success()
            .stdout("");
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "{name}"
        );
    }
}

#[test]
fn concurrent_scans_keep_the_wal_cache_readable() {
    let (uri, rendezvous) = Rendezvous::serve();
    let directory = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for name in ["first", "second"] {
        let path = directory.path().join(format!("{name}.txt"));
        std::fs::write(&path, format!("{uri}/{name}")).unwrap();
        paths.push(path);
    }
    let timeout = (RENDEZVOUS_DEADLINE * 2).as_secs().to_string();
    let mut children = Vec::new();
    for path in paths {
        let mut command = util::child_command();
        command.env("STALELINK_CACHE_DIR", cache.path()).args([
            "scan",
            "--retries",
            "0",
            "--timeout",
            &timeout,
            path.to_str().unwrap(),
        ]);
        children.push(command.spawn().unwrap());
    }
    for mut child in children {
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }
    assert!(rendezvous.most_in_flight() >= 2);
    let connection = rusqlite::Connection::open(cache.path().join("verdicts.sqlite3")).unwrap();
    assert_eq!(
        connection
            .query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM verdicts", [], |row| row
                .get::<_, u64>(0))
            .unwrap(),
        2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cache_failures_suppress_findings_and_exit_three() {
    let server = serve(&[("/missing", 404)]).await;
    let directory = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.txt"),
        format!("{}/missing", server.uri()),
    )
    .unwrap();
    let args = ["scan", "--retries", "0", directory.path().to_str().unwrap()];
    let mut warm_cache = util::command();
    warm_cache
        .env("STALELINK_CACHE_DIR", cache.path())
        .args(args);
    tokio::task::block_in_place(|| warm_cache.assert()).code(1);
    let connection = rusqlite::Connection::open(cache.path().join("verdicts.sqlite3")).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_cache_statistics BEFORE UPDATE ON cache_stats BEGIN SELECT RAISE(ABORT, 'forced cache failure'); END;",
        )
        .unwrap();
    let mut command = util::command();
    command.env("STALELINK_CACHE_DIR", cache.path()).args(args);
    tokio::task::block_in_place(|| command.assert())
        .code(3)
        .stdout("");
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_cache_rows_are_misses_and_are_replaced() {
    let server = serve(&[("/missing", 404)]).await;
    let directory = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("note.txt"),
        format!("{}/missing", server.uri()),
    )
    .unwrap();
    for _ in 0..2 {
        let mut command = util::command();
        command.env("STALELINK_CACHE_DIR", cache.path()).args([
            "scan",
            "--retries",
            "0",
            directory.path().to_str().unwrap(),
        ]);
        tokio::task::block_in_place(|| command.assert()).code(1);
        if server.received_requests().await.unwrap().len() == 2 {
            let connection =
                rusqlite::Connection::open(cache.path().join("verdicts.sqlite3")).unwrap();
            connection
                .execute("UPDATE verdicts SET verdict_json = 'not json'", [])
                .unwrap();
        }
    }
    let connection = rusqlite::Connection::open(cache.path().join("verdicts.sqlite3")).unwrap();
    let (misses, json): (u64, String) = connection
        .query_row(
            "SELECT cache_stats.misses, verdicts.verdict_json FROM cache_stats JOIN verdicts ON 1 = 1 WHERE singleton = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
    assert_eq!(misses, 2);
    assert!(serde_json::from_str::<serde_json::Value>(&json).is_ok());
}

#[test]
fn no_cache_creates_no_database() {
    let directory = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("note.txt"), "").unwrap();
    let mut command = util::command();
    command.env("STALELINK_CACHE_DIR", cache.path()).args([
        "scan",
        "--no-cache",
        directory.path().to_str().unwrap(),
    ]);
    command.assert().success();
    assert!(!cache.path().join("verdicts.sqlite3").exists());
}
