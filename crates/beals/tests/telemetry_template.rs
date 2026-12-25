mod common;

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::process::{Command, Output};

use beals::engine::Engine;
use beals::template::builtin;
use common::Proj;

const IMPORT: &str = "scripts/telemetry-import.py";
const REPORT: &str = "scripts/telemetry-report.sql";

/// A project with the template, and telemetry files in `files/`.
fn project() -> Proj {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    p.git_init();
    // An app that has a report already keeps it.
    p.write(REPORT, "SELECT 1;\n");
    p.commit();
    let set = ["project_name=my-app", "data_folder=my-app/data"].map(String::from);
    for (name, set) in [
        ("rust", &[][..]),
        ("rust-ci", &[]),
        ("ai-coding", &[]),
        ("telemetry", &set),
    ] {
        let plan = engine.plan_apply(p.path(), name, set).unwrap();
        assert!(plan.conflicts.is_empty(), "{name}: {:?}", plan.conflicts);
        p.put(&plan);
        p.commit();
    }
    p
}

fn import(p: &Proj, viewer: &str, name: &[&str]) -> Output {
    Command::new("uv")
        .args(["run", "--no-project"])
        .arg(p.path().join(IMPORT))
        .args(["--viewer", viewer])
        .args(name)
        .env("TELEMETRY_DIR", p.path().join("files"))
        .output()
        .unwrap()
}

/// A viewer that takes whole lines and refuses others. Gives the path and body of what it took.
fn viewer(posts: usize) -> (String, std::thread::JoinHandle<Vec<(String, String)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let serve = move || {
        let mut taken = Vec::new();
        for stream in listener.incoming().take(posts) {
            let mut stream = BufReader::new(stream.unwrap());
            let (mut first, mut length) = (String::new(), 0);
            stream.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap().trim_end().to_owned();
            let status = if body.ends_with('}') {
                let path = first.split(' ').nth(1).unwrap().to_owned();
                taken.push((path, body));
                "200 OK"
            } else {
                "400 Bad Request"
            };
            let answer =
                format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.get_mut().write_all(answer.as_bytes()).unwrap();
        }
        taken.sort();
        taken
    };
    (url, std::thread::spawn(serve))
}

fn post(path: &str, body: &str) -> (String, String) {
    (path.to_owned(), body.to_owned())
}

#[test]
fn the_report_is_the_projects_own() {
    let p = project();
    assert_eq!(p.read(REPORT), "SELECT 1;\n");
    let views = p.read("scripts/telemetry.sql");
    assert!(views.contains("|| '/my-app/data')"), "{views}");
}

#[test]
fn a_days_lines_go_to_their_signal() {
    let p = project();
    for (name, text) in [
        // A killed process leaves half a line, which the next one ends.
        (
            "logs/appd-traces-2026-12-02.jsonl",
            "{\"cut\":\n{\"a\":1}\n\n",
        ),
        (
            "instances/dev/logs/app-gui-logs-2026-12-02.jsonl",
            "{\"b\":2}\n",
        ),
        ("logs/appd-metrics-2026-12-01.jsonl", "{\"old\":0}\n"),
        ("logs/appd-logs-2026-12-03.jsonl", ""),
        ("logs/appd.log.2026-12-04", "readable\n"),
    ] {
        p.write(&format!("files/{name}"), text);
    }
    let (url, served) = viewer(3);
    let out = import(&p, &url, &[]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        served.join().unwrap(),
        [
            post("/v1/logs", "{\"b\":2}"),
            post("/v1/traces", "{\"a\":1}")
        ]
    );
    let out = import(&p, &url, &["2026-11-30"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn a_run_with_a_folder_is_one_import() {
    let p = project();
    for (run, text) in [
        ("2026-12-02_14-15-17_49448", "{\"a\":1}\n"),
        ("2026-12-02_18-00-00_12", "{\"b\":2}\n"),
        // It recorded nothing.
        ("2026-12-02_19-00-00_13", ""),
    ] {
        p.write(&format!("files/{run}/metrics-2026-12-02.jsonl"), text);
    }
    for (name, body) in [
        (&[][..], "{\"b\":2}"),
        (&["2026-12-02_14-15-17_49448"], "{\"a\":1}"),
    ] {
        let (url, served) = viewer(1);
        let out = import(&p, &url, name);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(served.join().unwrap(), [post("/v1/metrics", body)]);
    }
}
