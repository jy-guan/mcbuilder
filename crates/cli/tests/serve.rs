//! The `serve` command.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const PATIENCE: Duration = Duration::from_secs(120);

fn example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

fn mcb(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mcb"));
    command.args(arguments);
    command
}

/// An active server, which stops when dropped.
struct Server {
    child: Child,
    address: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn serve(project: PathBuf) -> Server {
    let mut command = mcb(&["serve", "--port", "0", "--threads", "3"]);
    command.arg(project).stdout(Stdio::piped());
    let mut server = Server {
        child: command.spawn().unwrap(),
        address: String::new(),
    };
    let mut line = String::new();
    let stdout = server.child.stdout.take().unwrap();
    BufReader::new(stdout).read_line(&mut line).unwrap();
    let address = line.trim().strip_prefix("Listening on http://");
    server.address = address.expect(&line).to_string();
    assert!(server.address.starts_with("127.0.0.1:"), "{line}");
    server
}

impl Server {
    fn send(&self, method: &str, path: &str, body: &str) -> Value {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
            self.address
        );
        if !body.is_empty() {
            let length = body.len();
            request += &format!("Content-Type: application/json\r\nContent-Length: {length}\r\n");
        }
        request += "\r\n";
        request += body;
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (_, body) = answer.split_once("\r\n\r\n").unwrap();
        serde_json::from_str(body).unwrap()
    }
}

fn failure(mut command: Command) -> String {
    let Output { status, stderr, .. } = command.output().unwrap();
    assert_eq!(status.code(), Some(1));
    String::from_utf8_lossy(&stderr).into_owned()
}

/// The report of a job with these settings, and what the command named by its
/// kind prints for them.
fn served_and_printed(kind: &str, runs: &str) -> (Value, Value) {
    let server = serve(example("tower"));
    let asked: u64 = runs.parse().unwrap();
    let request = json!({ "kind": kind, "seed": 7, "campaign": 5, "runs": asked });
    let started = server.send("POST", "/api/jobs", &request.to_string());
    let path = format!("/api/jobs/{}", started["id"]);
    let began = Instant::now();
    let job = loop {
        let job = server.send("GET", &path, "");
        if job["state"] != "running" {
            break job;
        }
        assert!(began.elapsed() < PATIENCE);
        thread::sleep(Duration::from_millis(10));
    };

    let mut command = mcb(&[kind, "--json", "--seed", "7", "--campaign", "5"]);
    let output = command
        .args(["--runs", runs])
        .arg(example("tower"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["policies"].as_array().unwrap().len(), 3);
    (job["report"].clone(), printed)
}

#[test]
fn gives_the_results_that_run_prints() {
    let (served, printed) = served_and_printed("run", "2999");
    assert_eq!(served, printed);
}

#[test]
fn gives_the_results_that_options_prints() {
    let (served, printed) = served_and_printed("options", "999");
    assert_eq!(served, printed);
    assert!(printed["policies"][0]["choices"][0]["tests"].as_u64() > Some(0));
}

#[test]
fn starts_with_a_project_that_has_mistakes() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("a broken project to serve");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("project.yaml"), "version: [\n").unwrap();
    let server = serve(root);
    let project = server.send("GET", "/api/project", "");
    assert_eq!(project["errors"][0]["file"], "project.yaml");
}

#[test]
fn starts_with_the_old_main_file_to_say_so() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("an old project to serve");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("game.yaml"), "version: 1\n").unwrap();
    let server = serve(root);
    let project = server.send("GET", "/api/project", "");
    assert_eq!(project["errors"][0]["file"], "game.yaml");
}

#[test]
fn does_not_start_without_a_project_or_a_free_port() {
    let mut nowhere = mcb(&["serve", "--port", "0"]);
    nowhere.arg(example("nowhere"));
    assert!(failure(nowhere).contains("no project.yaml"));

    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let mut busy = mcb(&["serve", "--port", &port]);
    busy.arg(example("tower"));
    let said = failure(busy);
    assert!(
        said.contains(&format!("cannot serve on port {port}")),
        "{said}"
    );

    let help = mcb(&["serve", "--help"]).output().unwrap();
    assert!(String::from_utf8_lossy(&help.stdout).contains("[default: 8420]"));
}
