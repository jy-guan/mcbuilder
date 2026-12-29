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

/// A running server, stopped when dropped.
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

#[test]
fn gives_the_results_that_run_prints() {
    let server = serve(example("tower"));
    let request = json!({ "kind": "run", "seed": 7, "campaign": 5, "runs": 2999 });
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

    let mut run = mcb(&["run", "--json", "--seed", "7", "--campaign", "5"]);
    let output = run
        .args(["--runs", "2999"])
        .arg(example("tower"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["policies"].as_array().unwrap().len(), 3);
    assert_eq!(job["report"], printed);
}

#[test]
fn starts_with_a_project_that_has_mistakes() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("a broken project to serve");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("game.yaml"), "version: [\n").unwrap();
    let server = serve(root);
    let project = server.send("GET", "/api/project", "");
    assert_eq!(project["errors"][0]["file"], "game.yaml");
}

#[test]
fn does_not_start_without_a_project_or_a_free_port() {
    let mut nowhere = mcb(&["serve", "--port", "0"]);
    nowhere.arg(example("nowhere"));
    assert!(failure(nowhere).contains("no game.yaml"));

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
