//! The requests of `docs/SERVER.md`, made over TCP to a server whose files are
//! held in memory.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use mcbuilder_engine::module::{ChanceCall, Input, Module, Use};
use mcbuilder_engine::report::{Search, TreeSettings, TreeStep};
use mcbuilder_engine::{Model, Registry, load};
use serde_json::{Value, json};

/// Long enough for anything here on a slow machine.
const PATIENCE: Duration = Duration::from_secs(120);

/// More runs than will ever be finished.
const ENDLESS: u64 = 1 << 50;

const PROJECT: &str = "version: 1
name: Toss
start: main
include: { state: state.yaml, graphs: main.yaml, policies: policies.yaml, metrics: metrics.yaml }
";

const TOSS: &str = "id: main
entry: a
nodes:
  a:
    type: chance
    outcomes:
      heads: { weight: 1, next: won }
      tails: { weight: 1, next: lost }
  won: { type: end, outcome: win }
  lost: { type: end, outcome: loss }
";

const PANICKING: &str = "id: main
entry: a
nodes:
  a:
    type: chance
    module: boom
    outcomes:
      heads: { next: won }
  won: { type: end, outcome: win }
";

const FAILING: &str = "id: main
entry: a
nodes:
  a: { type: end, do: [{ set: x, to: \"1 / x\" }] }
";

struct Boom;

impl Module for Boom {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, _: &mut ChanceCall) -> Result<(), String> {
        panic!("the module gave up");
    }
}

/// Makes [`Fuse`] panic.
static BLOWN: AtomicBool = AtomicBool::new(false);

struct Fuse;

impl Module for Fuse {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        assert!(!BLOWN.load(Ordering::Relaxed), "the fuse blew");
        call.weigh("heads", 1.0);
        call.weigh("tails", 1.0);
        Ok(())
    }
}

type Files = Arc<Mutex<BTreeMap<&'static str, String>>>;

struct Server {
    address: SocketAddr,
    files: Files,
}

struct Answer {
    status: u16,
    headers: String,
    body: String,
}

impl Answer {
    #[track_caller]
    fn json(&self) -> Value {
        assert!(
            self.headers.contains("content-type: application/json"),
            "{}",
            self.headers
        );
        serde_json::from_str(&self.body).unwrap()
    }
}

fn start() -> Server {
    let files: Files = Arc::default();
    for (name, content) in [
        ("project.yaml", PROJECT),
        (
            "state.yaml",
            "variables:\n  x: { type: number, start: 0 }\n",
        ),
        ("main.yaml", TOSS),
        (
            "policies.yaml",
            "one: { type: random }\ntwo: { type: random }\n",
        ),
        ("metrics.yaml", "left: { value: \"x\", at: run_end }\n"),
    ] {
        files.lock().unwrap().insert(name, content.to_string());
    }
    let mut registry = Registry::default();
    registry.register_module("boom", Boom);
    registry.register_module("fuse", Fuse);
    let held = Arc::clone(&files);
    let read = move |file: &str| {
        let files = held.lock().unwrap();
        files.get(file).cloned().ok_or("not found".to_string())
    };
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let threads = NonZeroUsize::new(2).unwrap();
        mcbuilder_server::serve(registry, read, 0, threads, |address| {
            send.send(address).unwrap();
        })
        .unwrap();
    });
    let address = receive.recv_timeout(PATIENCE).unwrap();
    Server { address, files }
}

impl Server {
    fn set(&self, file: &'static str, content: &str) {
        self.files.lock().unwrap().insert(file, content.to_string());
    }

    /// Sends exactly these headers, besides what frames the message.
    fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Answer {
        let mut request = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
        for (name, value) in headers {
            request += &format!("{name}: {value}\r\n");
        }
        if !body.is_empty() {
            request += &format!("Content-Length: {}\r\n", body.len());
        }
        request += "\r\n";
        request += body;
        let mut stream = TcpStream::connect(self.address).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (headers, body) = answer.split_once("\r\n\r\n").unwrap();
        Answer {
            status: headers.split(' ').nth(1).unwrap().parse().unwrap(),
            headers: headers.to_ascii_lowercase(),
            body: body.to_string(),
        }
    }

    fn host(&self) -> String {
        format!("127.0.0.1:{}", self.address.port())
    }

    fn get(&self, path: &str) -> Answer {
        self.send("GET", path, &[("Host", &self.host())], "")
    }

    fn delete(&self, path: &str) -> Answer {
        self.send("DELETE", path, &[("Host", &self.host())], "")
    }

    fn post(&self, body: &str) -> Answer {
        let host = self.host();
        let headers = [("Host", &*host), ("Content-Type", "application/json")];
        self.send("POST", "/api/jobs", &headers, body)
    }

    fn open(&self, id: &Value, body: &str) -> Answer {
        let host = self.host();
        let headers = [("Host", &*host), ("Content-Type", "application/json")];
        self.send("POST", &format!("/api/jobs/{id}/open"), &headers, body)
    }

    fn search(&self, id: &Value, body: &str) -> Answer {
        let host = self.host();
        let headers = [("Host", &*host), ("Content-Type", "application/json")];
        self.send("POST", &format!("/api/jobs/{id}/search"), &headers, body)
    }

    #[track_caller]
    fn started(&self, request: Value) -> Value {
        let answer = self.post(&request.to_string());
        assert_eq!(answer.status, 201, "{}", answer.body);
        answer.json()
    }

    #[track_caller]
    fn job(&self, id: &Value) -> Value {
        let answer = self.get(&format!("/api/jobs/{id}"));
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()
    }

    /// Asks after a job until `done` is true of it.
    #[track_caller]
    fn wait(&self, id: &Value, done: impl Fn(&Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let job = self.job(id);
            if done(&job) {
                return job;
            }
            assert!(began.elapsed() < PATIENCE, "{job}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[track_caller]
    fn finished(&self, request: Value) -> Value {
        let id = self.started(request)["id"].clone();
        self.wait(&id, |job| job["state"] != "running")
    }
}

/// An error of the given status, in the shape that all errors have.
#[track_caller]
fn refused(answer: &Answer, status: u16) -> Value {
    assert_eq!(answer.status, status, "{}", answer.body);
    assert!(answer.headers.contains("cache-control: no-store"));
    let error = answer.json();
    assert!(!error["message"].as_str().unwrap().is_empty());
    error
}

#[test]
fn shows_the_project_and_its_mistakes() {
    let server = start();
    let answer = server.get("/api/project");
    assert_eq!(answer.status, 200);
    assert!(answer.headers.contains("cache-control: no-store"));
    let good = answer.json();
    let fingerprint = good["fingerprint"].as_str().unwrap();
    assert_eq!(fingerprint.len(), 16);
    assert_eq!(
        good,
        json!({
            "fingerprint": fingerprint,
            "name": "Toss",
            "errors": [],
            "policies": ["one", "two"],
            "metrics": [{ "metric": "left", "at": "run_end" }],
            "combos": null,
            "graphs": [],
        })
    );
    assert_eq!(server.get("/api/project").json(), good);

    server.set("main.yaml", &TOSS.replace("next: won", "next: wom"));
    let answer = server.get("/api/project");
    assert_eq!(answer.status, 200);
    let broken = answer.json();
    assert_ne!(broken["fingerprint"], good["fingerprint"]);
    assert_eq!(broken["policies"], json!([]));
    assert_eq!(broken["metrics"], json!([]));
    let error = &broken["errors"][0];
    assert_eq!(error["file"], "main.yaml");
    assert!(error["path"].as_str().unwrap().contains("next"), "{error}");
    assert!(error["line"].is_u64(), "{error}");
    assert!(error["message"].as_str().unwrap().contains("wom"));
    let post = refused(&server.post(r#"{"kind":"run"}"#), 422);
    assert_eq!(post["errors"], broken["errors"]);

    // A file that cannot be read is a mistake too, and counts.
    server.files.lock().unwrap().remove("main.yaml");
    let missing = server.get("/api/project").json();
    assert_ne!(missing["fingerprint"], broken["fingerprint"]);
    assert_eq!(missing["errors"][0]["line"], Value::Null);

    server.set("main.yaml", TOSS);
    assert_eq!(server.get("/api/project").json(), good);
    server.set("main.yaml", &TOSS.replace("weight: 1", "weight: 2"));
    let changed = server.get("/api/project").json();
    assert_eq!(changed["errors"], json!([]));
    assert_ne!(changed["fingerprint"], good["fingerprint"]);
}

#[test]
fn runs_a_job_and_fills_in_its_request() {
    let server = start();
    let fingerprint = server.get("/api/project").json()["fingerprint"].clone();
    let job = server.started(json!({ "kind": "run" }));
    let request = json!({
        "kind": "run", "policies": ["one", "two"], "seed": 1, "campaign": 1, "runs": 100_000
    });
    assert_eq!(job["request"], request);
    assert_eq!(job["total"], 200_000);
    assert_eq!(job["fingerprint"], fingerprint);
    let job = server.wait(&job["id"], |job| job["state"] != "running");
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["done"], 200_000);
    assert_eq!(job["message"], Value::Null);
    assert!(job["seconds"].as_f64().unwrap() > 0.0);
    assert_eq!(job["report"]["project"], "Toss");
    assert_eq!(job["report"]["runs"], 100_000);
    assert_eq!(job["report"]["policies"].as_array().unwrap().len(), 2);
    // It has ended, so a cancel changes nothing.
    let answer = server.delete(&format!("/api/jobs/{}", job["id"]));
    assert_eq!((answer.status, answer.json()), (200, job));

    let rounded = server.finished(json!({
        "kind": "run", "policies": ["two"], "seed": 9_007_199_254_740_991_u64,
        "campaign": 4, "runs": 10
    }));
    assert_eq!(rounded["request"]["runs"], 12);
    assert_eq!(rounded["total"], 12);
    assert_eq!(rounded["report"]["runs"], 12);
}

const CHOOSING: &str = "id: main
entry: a
nodes:
  a:
    type: choice
    options:
      heads: { next: won }
      tails: { next: lost }
  won: { type: end, outcome: win }
  lost: { type: end, outcome: loss }
";

#[test]
fn a_job_tries_the_options_and_can_be_cancelled() {
    let server = start();
    server.set("main.yaml", CHOOSING);
    let job = server.finished(json!({ "kind": "options", "policies": ["one"] }));
    assert_eq!(job["state"], "done", "{job}");
    // Its own default, and the progress is in runs, not in trials.
    assert_eq!(job["request"]["runs"], 10_000);
    assert_eq!(
        (&job["total"], &job["done"]),
        (&10_000.into(), &10_000.into())
    );
    let report = &job["report"];
    assert_eq!(
        report["measures"],
        json!([{ "measure": "left", "of": "metric", "type": "number"}])
    );
    let choice = &report["policies"][0]["choices"][0];
    assert_eq!(
        (&choice["node"], &choice["tests"]),
        (&"main.a".into(), &10_000.into())
    );
    assert_eq!(choice["options"][1]["option"], "tails");

    let id = server.started(json!({ "kind": "options", "runs": ENDLESS }))["id"].clone();
    server.wait(&id, |job| job["done"] != 0);
    let answer = server.delete(&format!("/api/jobs/{id}"));
    assert_eq!(answer.json()["state"], "cancelled");

    // With nothing to measure it is not started.
    server.set("metrics.yaml", "{}\n");
    let error = refused(&server.post(r#"{"kind":"options"}"#), 422);
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("nothing to measure"), "{message}");
}

/// Gives the project three items, and a `combos` block.
fn with_combos(server: &Server) {
    let include = "items: items.yaml, graphs: main.yaml";
    let main = PROJECT.replace("graphs: main.yaml", include);
    server.set(
        "project.yaml",
        &format!("{main}combos: {{ into: owned }}\nsignals: {{ win: win }}\n"),
    );
    server.set(
        "state.yaml",
        "variables:\n  x: { type: number, start: 0 }\ncollections:\n  owned: {}\n",
    );
    server.set("items.yaml", "a: {}\nb: {}\nc: {}\n");
}

#[test]
fn a_job_ranks_the_combos() {
    let server = start();
    let refused_for = |request: Value, message: &str| {
        let error = refused(&server.post(&request.to_string()), 422);
        let found = error["message"].as_str().unwrap();
        assert!(found.contains(message), "{found}");
    };
    refused_for(json!({ "kind": "combos" }), "no `combos` block");

    with_combos(&server);
    let overview = server.get("/api/project").json();
    assert_eq!(
        overview["combos"],
        json!({ "measure": "win", "measures": ["win", "left"] })
    );
    refused_for(json!({ "kind": "combos", "campaign": 2 }), "only be 1");
    refused_for(
        json!({ "kind": "combos", "measure": "gold" }),
        "no measure called 'gold'",
    );
    refused_for(
        json!({ "kind": "combos", "runs": u64::MAX / 2 }),
        "too many runs",
    );

    let job = server.finished(json!({ "kind": "combos", "policies": ["one"] }));
    assert_eq!(job["state"], "done", "{job}");
    let request = json!({
        "kind": "combos", "policies": ["one"], "seed": 1, "campaign": 1, "runs": 20_000,
        "screen": 2000, "top": 10, "measure": "win"
    });
    assert_eq!(job["request"], request);
    // Three items, three pairs, with no screen: 7 runs for each requested one.
    assert_eq!(
        (&job["total"], &job["done"]),
        (&140_000.into(), &140_000.into())
    );
    let report = &job["report"];
    assert_eq!(
        (&report["screen"], &report["into"]),
        (&0.into(), &"owned".into())
    );
    assert_eq!(report["policies"][0]["pairs"].as_array().unwrap().len(), 3);

    let job = server.finished(json!({
        "kind": "combos", "runs": 100, "screen": 50, "top": 1, "measure": "left"
    }));
    assert_eq!(job["request"]["measure"], "left");
    // 50 of 7 in the screen, then 100 of 4, for each of two policies.
    assert_eq!((&job["total"], &job["done"]), (&1500.into(), &1500.into()));
    assert_eq!(job["report"]["screen"], 50);

    let id = server.started(json!({ "kind": "combos", "runs": ENDLESS / 8 }))["id"].clone();
    server.wait(&id, |job| job["done"] != 0);
    let answer = server.delete(&format!("/api/jobs/{id}"));
    assert_eq!(answer.json()["state"], "cancelled");

    // Other kinds have none of the three.
    let job = server.finished(json!({ "kind": "run", "runs": 10, "screen": 5 }));
    let keys: Vec<&String> = job["request"].as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 5, "{keys:?}");
}

#[test]
fn only_one_job_runs_and_it_can_be_cancelled() {
    let server = start();
    let endless = json!({ "kind": "run", "runs": ENDLESS }).to_string();
    let answers: Vec<Answer> = thread::scope(|scope| {
        let both = [(); 2].map(|()| scope.spawn(|| server.post(&endless)));
        both.into_iter().map(|post| post.join().unwrap()).collect()
    });
    let mut statuses: Vec<u16> = answers.iter().map(|answer| answer.status).collect();
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 409]);
    let started = answers.iter().find(|answer| answer.status == 201).unwrap();
    let id = started.json()["id"].clone();
    refused(answers.iter().find(|a| a.status == 409).unwrap(), 409);

    let job = server.wait(&id, |job| job["done"] != 0);
    assert_eq!(job["state"], "running");
    assert_eq!(job["report"], Value::Null);
    assert_eq!(job["total"], 2 * ENDLESS);
    refused(&server.post(&endless), 409);

    let began = Instant::now();
    let answer = server.delete(&format!("/api/jobs/{id}"));
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(answer.status, 200);
    let cancelled = answer.json();
    assert_eq!(cancelled["state"], "cancelled");
    assert_eq!(cancelled["report"], Value::Null);
    assert_eq!(server.job(&id), cancelled);

    let next = server.finished(json!({ "kind": "run", "runs": 10 }));
    assert_eq!(next["state"], "done");

    // Within one campaign, which is longer than will ever be finished.
    let long = server.started(json!({ "kind": "run", "campaign": ENDLESS, "runs": 1 }));
    let answer = server.delete(&format!("/api/jobs/{}", long["id"]));
    assert_eq!(answer.json()["state"], "cancelled");
}

const WITH_SUB: &str = "version: 1
name: Toss
start: main
include:
  state: state.yaml
  graphs: [main.yaml, sub.yaml]
  policies: policies.yaml
  metrics: metrics.yaml
";

const CALLING: &str = "id: main
entry: a
nodes:
  a: { type: call, graph: sub, next: { up: won, down: lost } }
  won: { type: end, outcome: win }
  lost: { type: end, outcome: loss }
";

const SUB: &str = "id: sub
entry: a
nodes:
  a:
    type: chance
    outcomes:
      heads: { weight: 1, next: up }
      tails: { weight: 1, next: down }
  up: { type: end, outcome: up }
  down: { type: end, outcome: down }
";

/// The model of the files of `server`, as the engine itself loads it.
fn direct(server: &Server) -> Arc<Model> {
    let registry = Registry::default();
    let files = server.files.lock().unwrap().clone();
    let loaded = load(&registry, |file| {
        files.get(file).cloned().ok_or("not found".to_string())
    });
    Arc::new(Model::new(&loaded.into_project().unwrap(), &registry).unwrap())
}

fn steps(path: &str) -> Value {
    let path = TreeStep::parse_path(path).unwrap();
    let step = |s: &TreeStep| {
        let mut step = json!({ "node": s.node, "way": s.way });
        if s.forced {
            step["forced"] = json!(true);
        }
        step
    };
    json!({ "path": path.iter().map(step).collect::<Vec<_>>() })
}

const FORCING: &str = "id: main
entry: a
nodes:
  a: { type: choice, options: { heads: { next: toss }, tails: { next: lost } } }
  toss:
    type: chance
    outcomes:
      up: { weight: 1, next: won }
      down: { weight: 1, next: lost }
  won: { type: end, outcome: win }
  lost: { type: end, outcome: loss }
";

#[test]
fn a_tree_opens_a_forced_path() {
    let server = start();
    server.set("main.yaml", FORCING);
    server.set(
        "policies.yaml",
        "bold: { type: weighted, scores: { main.a: { heads: \"1\", tails: \"0\" } } }\n",
    );
    let job = server.finished(json!({ "kind": "tree", "runs": 1000 }));
    assert_eq!(job["state"], "done", "{job}");
    let id = &job["id"];
    let untaken = &job["report"]["root"]["untaken"];
    assert_eq!(untaken[0]["path"][0]["way"], "tails");
    assert_eq!(untaken[0]["path"][0]["forced"], true);
    assert_eq!(untaken[0]["policies"], json!([1000]));
    assert!(untaken[0]["child"].is_null());

    let answer = server.open(id, &steps("force main.a: tails").to_string());
    assert_eq!(answer.status, 200, "{}", answer.body);
    let node = answer.json();
    assert_eq!(node["path"][0]["forced"], true);
    let what_if = &node["policies"][0]["what_if"];
    assert_eq!(
        (&what_if["runs"], &what_if["stood"]),
        (&json!(1000), &json!(1000))
    );

    for (path, message) in [
        (
            "force main.a: tail",
            "'main.a' has no way 'tail' (did you mean 'tails'?)",
        ),
        (
            "main.a: heads > force main.toss: up",
            "'main.toss' is not a choice: only the option or item of a choice can be forced",
        ),
    ] {
        let error = refused(&server.open(id, &steps(path).to_string()), 422);
        assert_eq!(error["message"], message);
    }
    for body in [
        r#"{"path":[{"node":"main.a","way":"tails","forced":1}]}"#,
        r#"{"path":[{"node":"main.a","way":"tails","force":true}]}"#,
    ] {
        refused(&server.open(id, body), 422);
    }
}

#[test]
fn a_tree_job_opens_its_start_and_then_any_node() {
    let server = start();
    server.set("project.yaml", WITH_SUB);
    server.set("main.yaml", CALLING);
    server.set("sub.yaml", SUB);
    assert_eq!(server.get("/api/project").json()["graphs"], json!(["sub"]));

    let job = server.finished(json!({ "kind": "tree" }));
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(
        job["request"],
        json!({
            "kind": "tree", "policies": ["one", "two"], "seed": 1, "campaign": 1,
            "runs": 10_000, "unfold": [],
        })
    );
    // The runs played, and not those replayed to open the start.
    assert_eq!(
        (&job["done"], &job["total"]),
        (&json!(20_000), &json!(20_000))
    );

    for unfold in [vec![], vec!["sub".to_string()]] {
        let request = json!({ "kind": "tree", "runs": 1000, "seed": 3, "unfold": unfold });
        let job = server.finished(request);
        assert_eq!(job["state"], "done", "{job}");
        let id = &job["id"];
        let model = direct(&server);
        let settings = TreeSettings {
            seed: 3,
            runs: 1000.try_into().unwrap(),
            unfold: unfold.clone(),
            ..TreeSettings::new(model.choose_policies(&[]).unwrap())
        };
        let tree = model.tree(settings, |_| {}).unwrap();
        let same = |path: &str| {
            let steps_of = TreeStep::parse_path(path).unwrap();
            let expected = tree.open(&steps_of, |_| {}).unwrap();
            serde_json::to_value(expected).unwrap()
        };
        assert_eq!(job["report"]["root"], same(""));
        assert_eq!(
            job["report"]["info"],
            serde_json::to_value(tree.info()).unwrap()
        );
        let paths = if unfold.is_empty() {
            ["", "sub.none: x", "main.a: up"]
        } else {
            ["", "sub.none: x", "sub.a: heads"]
        };
        for path in [paths[0], paths[2]] {
            let answer = server.open(id, &steps(path).to_string());
            assert_eq!(answer.status, 200, "{}", answer.body);
            assert_eq!(answer.json(), same(path), "{path}");
        }
        let graph = &job["report"]["root"]["children"][0]["chain"][0]["graph"];
        assert_eq!(graph.as_str(), unfold.is_empty().then_some("sub"));

        let error = refused(&server.open(id, &steps(paths[1]).to_string()), 422);
        assert_eq!(error["message"], "no node called 'sub.none'");
        assert!(error.get("taken").is_none());
        let first = if unfold.is_empty() {
            "main.a: up"
        } else {
            "sub.a: heads"
        };
        let wrong = format!("{first} > main.lost: loss");
        let error = refused(&server.open(id, &steps(&wrong).to_string()), 422);
        assert!(
            error["message"].as_str().unwrap().ends_with(first),
            "{error}"
        );
        assert_eq!(error["taken"][0]["node"], steps(first)["path"][0]["node"]);
        assert_eq!(error["taken"].as_array().unwrap().len(), 1);
    }

    for body in [
        "",
        "{}",
        "[]",
        r#"[[]]"#,
        r#"{"path":[],"extra":1}"#,
        r#"{"path":[{"node":"main.a"}]}"#,
        r#"{"path":[{"node":"main.a","way":"up","graph":"sub"}]}"#,
    ] {
        refused(&server.open(&json!(3), body), 422);
    }
}

#[test]
fn only_the_newest_tree_is_kept_and_only_trees_can_be_opened() {
    let server = start();
    let root = r#"{"path":[]}"#;
    for id in ["1", "x"] {
        refused(&server.open(&json!(id), root), 404);
    }
    let run = server.finished(json!({ "kind": "run", "runs": 10 }));
    let error = refused(&server.open(&run["id"], root), 422);
    assert_eq!(error["message"], "this job is not a tree");

    let old = server.finished(json!({ "kind": "tree", "runs": 10 }))["id"].clone();
    assert_eq!(server.open(&old, root).status, 200);
    // Neither a job of another kind nor a tree that was not finished replaces it.
    server.finished(json!({ "kind": "run", "runs": 10 }));
    let endless = server.started(json!({ "kind": "tree", "runs": u32::MAX }))["id"].clone();
    refused(&server.open(&endless, root), 409);
    assert_eq!(server.open(&old, root).status, 200);
    let cancelled = server.delete(&format!("/api/jobs/{endless}")).json();
    assert_eq!(cancelled["state"], "cancelled");
    let error = refused(&server.open(&endless, root), 410);
    assert_eq!(
        error["message"],
        "this tree is no longer kept; make it again"
    );
    assert_eq!(server.open(&old, root).status, 200);

    let new = server.finished(json!({ "kind": "tree", "runs": 10 }))["id"].clone();
    refused(&server.open(&old, root), 410);
    assert_eq!(server.open(&new, root).status, 200);
    // The job itself still has its report.
    assert!(server.job(&old)["report"]["root"].is_object());

    server.set("main.yaml", FAILING);
    let failed = server.finished(json!({ "kind": "tree" }));
    assert_eq!(failed["state"], "failed", "{failed}");
    refused(&server.open(&failed["id"], root), 410);
}

#[test]
fn a_tree_job_refuses_what_it_cannot_do() {
    let server = start();
    for (request, message) in [
        (
            json!({ "kind": "run", "unfold": [] }),
            "only a tree has 'unfold'",
        ),
        (
            json!({ "kind": "tree", "campaign": 2 }),
            "trees have no campaigns, so 'campaign' can only be 1",
        ),
        (
            json!({ "kind": "tree", "unfold": ["cellar"] }),
            "no graph called 'cellar'; the project has: main",
        ),
        (
            json!({ "kind": "tree", "runs": 1_u64 << 40 }),
            "there are too many runs to keep",
        ),
    ] {
        let error = refused(&server.post(&request.to_string()), 422);
        assert_eq!(error["message"], message);
    }
}

#[test]
fn a_panic_while_opening_is_answered_and_not_the_end() {
    let server = start();
    let weighed = TOSS.replace("chance\n", "chance\n    module: fuse\n");
    server.set("main.yaml", &weighed.replace("weight: 1, ", ""));
    let id = server.finished(json!({ "kind": "tree", "runs": 100 }))["id"].clone();
    BLOWN.store(true, Ordering::Relaxed);
    // The start is held from when the job opened it, so another node is asked.
    let path = steps("main.a: heads > main.won: win").to_string();
    let error = refused(&server.open(&id, &path), 500);
    assert_eq!(error["message"], "the simulation panicked: the fuse blew");
    BLOWN.store(false, Ordering::Relaxed);
    assert_eq!(server.open(&id, &path).status, 200);
}

#[test]
fn a_failed_run_is_named_with_its_policy() {
    let server = start();
    server.set("main.yaml", FAILING);
    let job = server.finished(json!({ "kind": "run", "policies": ["two"] }));
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(
        job["message"],
        "run 0 under policy 'two' failed: main.yaml: nodes.a.do[0].to: division by zero (line 4)"
    );
    assert_eq!(job["report"], Value::Null);
}

#[test]
fn a_panic_fails_the_job_and_not_the_server() {
    let server = start();
    server.set("main.yaml", PANICKING);
    for _ in 0..2 {
        let job = server.finished(json!({ "kind": "run", "runs": 5000 }));
        assert_eq!(job["state"], "failed", "{job}");
        assert_eq!(
            job["message"],
            "the simulation panicked: the module gave up"
        );
    }
    server.set("main.yaml", TOSS);
    let job = server.finished(json!({ "kind": "run", "runs": 10 }));
    assert_eq!(job["state"], "done");
}

#[test]
fn keeps_the_last_twenty_jobs() {
    let server = start();
    assert_eq!(server.get("/api/jobs").json(), json!([]));
    for _ in 0..22 {
        server.finished(json!({ "kind": "run", "runs": 1 }));
    }
    let list = server.get("/api/jobs").json();
    let jobs = list.as_array().unwrap();
    let ids: Vec<u64> = jobs.iter().map(|job| job["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, (3..=22).rev().collect::<Vec<_>>());
    assert!(jobs.iter().all(|job| job.get("report").is_none()));
    assert!(jobs.iter().all(|job| job["state"] == "done"));
    refused(&server.get("/api/jobs/2"), 404);
    assert!(server.job(&json!(3))["report"].is_object());
}

#[test]
fn refuses_other_pages() {
    let server = start();
    let host = server.host();
    let port = server.address.port();
    let local = format!("localhost:{port}");
    let own = format!("http://{host}");
    let body = r#"{"kind":"run","runs":1}"#;
    let json = ("Content-Type", "application/json; charset=utf-8");
    // Every kind of request, so that none slips through.
    let requests = [
        ("GET", "/", ""),
        ("GET", "/api/project", ""),
        ("GET", "/api/jobs", ""),
        ("POST", "/api/jobs", body),
        ("GET", "/api/jobs/1", ""),
        ("DELETE", "/api/jobs/1", ""),
        ("GET", "/nowhere", ""),
        ("PUT", "/api/project", ""),
    ];
    let wrong_port = format!("127.0.0.1:{}", port.wrapping_add(1));
    let foreign = format!("example.com:{port}");
    let other_name = format!("http://{local}");
    let secure = format!("https://{host}");
    let refusals: &[&[(&str, &str)]] = &[
        &[],
        &[("Host", &foreign)],
        &[("Host", &wrong_port)],
        &[("Host", "127.0.0.1")],
        &[("Host", &host), ("Host", &foreign)],
        &[("Host", &host), ("Origin", "http://example.com")],
        &[("Host", &host), ("Origin", "null")],
        &[("Host", &host), ("Origin", &other_name)],
        &[("Host", &host), ("Origin", &secure)],
        &[("Host", &host), ("Origin", &own), ("Origin", "null")],
    ];
    for (method, path, body) in requests {
        for headers in refusals {
            let headers = [*headers, &[json]].concat();
            refused(&server.send(method, path, &headers, body), 403);
        }
        for kind in ["text/plain", "application/x-www-form-urlencoded", ""] {
            let headers = [("Host", &*host), ("Content-Type", kind)];
            refused(&server.send(method, path, &headers, "{}"), 415);
        }
        refused(&server.send(method, path, &[("Host", &host)], "{}"), 415);
    }
    // Nothing that was refused did anything.
    assert_eq!(server.get("/api/jobs").json(), json!([]));

    for host in [&host, &local] {
        let origin = format!("http://{host}");
        let headers = [("Host", &**host), ("Origin", &*origin), json];
        let answer = server.send("GET", "/api/project", &headers, "");
        assert_eq!(answer.status, 200);
    }
    let headers = [("Host", &*host), ("Origin", &*own), json];
    let answer = server.send("POST", "/api/jobs", &headers, body);
    assert_eq!(answer.status, 201, "{}", answer.body);
}

#[test]
fn every_error_has_the_same_shape() {
    let server = start();
    for path in ["/nowhere", "/api", "/api/jobs/", "/api/project/x"] {
        refused(&server.get(path), 404);
    }
    for id in ["1", "x", "-1", "%ff", "99999999999999999999"] {
        refused(&server.get(&format!("/api/jobs/{id}")), 404);
        refused(&server.delete(&format!("/api/jobs/{id}")), 404);
    }
    refused(&server.delete("/api/project"), 405);
    refused(&server.delete("/api/jobs"), 405);
    let host = server.host();
    refused(
        &server.send("PUT", "/api/jobs/1", &[("Host", &host)], ""),
        405,
    );
    let max = u64::MAX;
    for body in [
        "",
        "{",
        "nonsense",
        "[]",
        r#"["run"]"#,
        "{}",
        r#"{"kind":"walk"}"#,
        r#"{"kind":"run","extra":1}"#,
        r#"{"kind":"run","runs":"many"}"#,
        r#"{"kind":"run","runs":1.5}"#,
        r#"{"kind":"run","runs":0}"#,
        r#"{"kind":"run","campaign":0}"#,
        r#"{"kind":"run","seed":-1}"#,
        r#"{"kind":"run","seed":9007199254740992}"#,
        r#"{"kind":"run","policies":"one"}"#,
        r#"{"kind":"run","policies":null}"#,
        r#"{"kind":"run","policies":["three"]}"#,
        r#"{"kind":"run"} {}"#,
        // Too many runs: once rounded up, and once over both policies.
        &format!(r#"{{"kind":"run","runs":{max},"campaign":2}}"#),
        &format!(r#"{{"kind":"run","runs":{max}}}"#),
    ] {
        let error = refused(&server.post(body), 422);
        assert!(error.get("errors").is_none(), "{body}");
    }
    // One byte too many, all of which is read, so the connection is not reset.
    refused(&server.post(&" ".repeat((2 << 20) + 1)), 413);
    assert_eq!(server.get("/api/jobs").json(), json!([]));
}

#[test]
fn serves_the_app_or_says_how_to_build_it() {
    let server = start();
    let page = server.get("/");
    assert_eq!(page.status, 200);
    let has = |answer: &Answer, header: &str| answer.headers.contains(header);
    assert!(has(&page, "x-content-type-options: nosniff"));
    // Hidden files are not part of the app.
    refused(&server.get("/.gitkeep"), 404);
    refused(&server.get("/assets/nothing.js"), 404);
    refused(&server.get("/../Cargo.toml"), 404);

    if !cfg!(web_app) {
        assert!(has(&page, "content-type: text/plain"));
        assert!(has(&page, "cache-control: no-store"));
        assert!(page.body.contains("not built yet"));
        refused(&server.get("/index.html"), 404);
        return;
    }
    for page in [page, server.get("/index.html")] {
        assert!(has(&page, "content-type: text/html; charset=utf-8"));
        assert!(has(&page, "cache-control: no-cache"), "{}", page.headers);
        assert!(has(&page, "content-security-policy: default-src 'self';"));
        assert!(has(&page, "frame-ancestors 'none'"));
        assert!(!page.body.contains("http://") && !page.body.contains("https://"));
        // Every file that the page names is there, and may be kept.
        let assets: Vec<&str> = page
            .body
            .split('"')
            .filter(|part| part.starts_with("/assets/"))
            .collect();
        assert!(!assets.is_empty(), "{}", page.body);
        for asset in assets {
            let host = server.host();
            let answer = server.send("HEAD", asset, &[("Host", &host)], "");
            assert_eq!(answer.status, 200, "{asset}");
            assert!(has(
                &answer,
                "cache-control: public, max-age=31536000, immutable"
            ));
            assert!(has(&answer, "x-content-type-options: nosniff"));
            refused(&server.send("POST", asset, &[("Host", &host)], ""), 405);
            refused(
                &server.send("GET", asset, &[("Host", "example.com")], ""),
                403,
            );
        }
    }
}

#[test]
fn a_tree_is_searched_by_name_or_formula() {
    let server = start();
    server.set("project.yaml", WITH_SUB);
    server.set("main.yaml", CALLING);
    server.set("sub.yaml", SUB);
    let job = server.finished(json!({ "kind": "tree", "runs": 1000, "seed": 3 }));
    let id = &job["id"];
    let model = direct(&server);
    let settings = TreeSettings {
        seed: 3,
        runs: 1000.try_into().unwrap(),
        ..TreeSettings::new(model.choose_policies(&[]).unwrap())
    };
    let tree = model.tree(settings, |_| {}).unwrap();
    for (body, search) in [
        (
            json!({ "name": "main.a" }),
            Search::Name("main.a".to_string()),
        ),
        (
            json!({ "formula": "true" }),
            Search::Formula("true".to_string()),
        ),
    ] {
        let answer = server.search(id, &body.to_string());
        assert_eq!(answer.status, 200, "{}", answer.body);
        let expected = tree.search(&search, |_| {}).unwrap();
        assert_eq!(answer.json(), serde_json::to_value(expected).unwrap());
    }

    for (body, message) in [
        (
            r#"{"name":"cellar"}"#,
            "no node, outcome, option or item is called 'cellar'",
        ),
        (r#"{"formula":"cellar"}"#, "no variable called 'cellar'"),
        (r#"{"formula":"1"}"#, "this needs true or false"),
        (r#"{}"#, "give a 'name' or a 'formula', and not both"),
        (
            r#"{"name":"a","formula":"true"}"#,
            "give a 'name' or a 'formula', and not both",
        ),
        (r#"{"name":"a","extra":1}"#, "the request cannot be read"),
        (
            r#"{"name":"main.a","in":"hand"}"#,
            "the request cannot be read",
        ),
        ("[]", "the request must be a JSON object"),
    ] {
        let error = refused(&server.search(id, body), 422);
        assert!(
            error["message"].as_str().unwrap().contains(message),
            "{error}"
        );
    }

    let body = r#"{"name":"main.a"}"#;
    refused(&server.search(&json!(99), body), 404);
    let run = server.finished(json!({ "kind": "run", "runs": 10 }));
    refused(&server.search(&run["id"], body), 422);
    server.finished(json!({ "kind": "tree", "runs": 10 }));
    refused(&server.search(id, body), 410);
}

#[test]
fn a_search_for_an_item_counts_each_collection() {
    let server = start();
    server.set(
        "project.yaml",
        "version: 1\nstart: main\ninclude: { state: state.yaml, items: items.yaml, \
         graphs: main.yaml }\n",
    );
    server.set("state.yaml", "collections:\n  hand: {}\n  pile: {}\n");
    server.set("items.yaml", "coin: {}\n");
    server.set(
        "main.yaml",
        "id: main\nentry: a\nnodes:\n  a: { type: chance, draw: { from: items, count: 1, into: hand }, \
         next: z }\n  z: { type: end }\n",
    );
    let job = server.finished(json!({ "kind": "tree", "runs": 100 }));
    let answer = server.search(&job["id"], r#"{"name":"coin"}"#);
    assert_eq!(answer.status, 200, "{}", answer.body);
    let found = answer.json();
    // Nothing goes into `pile`, so it is left out.
    assert_eq!(found["held"].as_array().unwrap().len(), 1);
    assert_eq!(found["held"][0]["collection"], "hand");
    assert_eq!(found["held"][0]["policies"][0]["runs"], 100);
    assert_eq!(found["held"][0]["paths"], found["paths"]);
}
