//! Simulations that run while requests are answered.

use std::any::Any;
use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use mcbuilder_engine::Model;
use mcbuilder_engine::report::{
    ComboSettings, CombosReport, Opened, OptionsReport, Report, Tree, TreeInfo, TreeSettings,
};
use mcbuilder_engine::runtime::{Observer, Plan, PolicyId};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// How many jobs are remembered.
const KEPT: usize = 20;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "JobKind"))]
pub(crate) enum Kind {
    /// What `mcb run` reports.
    Run,
    /// What `mcb options` reports.
    Options,
    /// What `mcb combos` reports.
    Combos,
    /// The start of the tree of `mcb tree`, whose other nodes are then opened.
    Tree,
}

/// The report of a job, as its kind has it.
#[derive(Serialize)]
#[serde(untagged)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "JobReport"))]
pub(crate) enum Made {
    Run(Report),
    Options(OptionsReport),
    Combos(CombosReport),
    Tree(TreeReport),
}

#[derive(Serialize)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
pub(crate) struct TreeReport {
    pub info: TreeInfo,
    pub root: Opened,
}

/// What a job was asked to do, with everything filled in.
#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "JobSettings"))]
pub(crate) struct Settings {
    pub kind: Kind,
    pub policies: Vec<String>,
    pub seed: u64,
    pub campaign: u64,
    /// Of each policy, in whole campaigns.
    pub runs: u64,
    /// This and the next two are only for combos.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    pub screen: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    pub top: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    pub measure: Option<String>,
    /// Only for trees.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    pub unfold: Option<Vec<String>>,
}

/// A job that is ready to start.
pub(crate) struct Work {
    pub fingerprint: String,
    pub settings: Settings,
    /// Runs over all policies.
    pub total: u64,
    /// For combos only.
    pub combos: Option<ComboSettings>,
    pub model: Arc<Model>,
    pub plan: Plan,
    pub policies: Vec<Option<PolicyId>>,
}

/// The jobs, newest first. Only the newest can be running.
#[derive(Default)]
pub(crate) struct Jobs {
    list: Mutex<List>,
    tree: Kept,
}

#[derive(Default)]
struct List {
    last_id: u64,
    jobs: VecDeque<Arc<Job>>,
}

/// The tree of the newest tree job that finished, and that job's number. No
/// other tree is kept.
type Kept = Arc<Mutex<Option<(u64, Arc<Tree>)>>>;

// Nothing that can panic is done while it is locked.
fn held(kept: &Kept) -> MutexGuard<'_, Option<(u64, Arc<Tree>)>> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Jobs {
    // Nothing that can panic is done while it is locked.
    fn lock(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a job, unless one is running.
    pub fn start(&self, work: Work) -> Option<Arc<Job>> {
        let job = {
            let mut list = self.lock();
            if list.jobs.front().is_some_and(|job| job.is_running()) {
                return None;
            }
            list.last_id += 1;
            let job = Arc::new(Job {
                id: list.last_id,
                fingerprint: work.fingerprint,
                settings: work.settings,
                total: work.total,
                started: Instant::now(),
                done: AtomicU64::new(0),
                cancelled: AtomicBool::new(false),
                end: watch::Sender::new(None),
                tree: Arc::clone(&self.tree),
            });
            list.jobs.push_front(Arc::clone(&job));
            list.jobs.truncate(KEPT);
            job
        };
        let worker = Arc::clone(&job);
        let spawned = thread::Builder::new()
            .name("job".to_string())
            .spawn(move || {
                let kind = worker.settings.kind;
                let combos = work.combos.as_ref();
                worker.work(kind, &work.model, &work.plan, &work.policies, combos)
            });
        if let Err(error) = spawned {
            let message = format!("cannot start a thread: {error}");
            job.finish(Outcome::Failed(message), None);
        }
        Some(job)
    }

    pub fn find(&self, id: u64) -> Option<Arc<Job>> {
        self.lock().jobs.iter().find(|job| job.id == id).cloned()
    }

    /// The tree of job `id`, if it is still kept.
    pub fn tree(&self, id: u64) -> Option<Arc<Tree>> {
        let tree = held(&self.tree);
        let found = tree.as_ref().filter(|(of, _)| *of == id);
        found.map(|(_, tree)| Arc::clone(tree))
    }

    pub fn all(&self) -> Vec<Arc<Job>> {
        self.lock().jobs.iter().cloned().collect()
    }
}

pub(crate) struct Job {
    id: u64,
    fingerprint: String,
    settings: Settings,
    total: u64,
    started: Instant,
    /// Runs so far.
    done: AtomicU64,
    /// Whether it has been asked to stop.
    cancelled: AtomicBool,
    /// `None` while it is running.
    end: watch::Sender<Option<End>>,
    /// Where the tree goes, of a job that makes one.
    tree: Kept,
}

struct End {
    seconds: f64,
    outcome: Outcome,
}

enum Outcome {
    Done(Box<Made>),
    Failed(String),
    Cancelled,
}

impl Observer for &Job {
    fn progress(&self, runs: u64) {
        self.done.fetch_add(runs, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// Stops what is being done for a job when it is cancelled, without counting
/// it as progress.
struct Uncounted<'a>(&'a Job);

impl Observer for Uncounted<'_> {
    fn progress(&self, _: u64) {}

    fn stopped(&self) -> bool {
        Observer::stopped(&self.0)
    }
}

/// A job as it is sent.
#[derive(Serialize)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "Job"))]
pub(crate) struct View<'a> {
    id: u64,
    fingerprint: &'a str,
    request: &'a Settings,
    #[cfg_attr(
        any(test, feature = "ts"),
        ts(type = "\"running\" | \"done\" | \"failed\" | \"cancelled\"")
    )]
    state: &'static str,
    done: u64,
    total: u64,
    seconds: f64,
    message: Option<&'a str>,
    /// Left out of lists.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    report: Option<Option<&'a Made>>,
}

impl Job {
    pub fn is_running(&self) -> bool {
        self.end.borrow().is_none()
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn kind(&self) -> Kind {
        self.settings.kind
    }

    fn work(
        &self,
        kind: Kind,
        model: &Arc<Model>,
        plan: &Plan,
        policies: &[Option<PolicyId>],
        combos: Option<&ComboSettings>,
    ) {
        let mut made_tree = None;
        // Custom modules may panic. Nothing that was being worked on is used
        // again, so it does not matter what state a panic left it in.
        let report = panic::catch_unwind(AssertUnwindSafe(|| match kind {
            Kind::Run => {
                let report = model.report_policies(plan, policies, self);
                report.map(Made::Run).map_err(|error| error.to_string())
            }
            Kind::Options => {
                let report = model.options_report(plan, policies, self);
                report.map(Made::Options).map_err(|error| error.to_string())
            }
            Kind::Combos => {
                let settings = combos.expect("set for combos");
                let report = model.combos_report(plan, policies, settings, self);
                report.map(Made::Combos).map_err(|error| error.to_string())
            }
            Kind::Tree => {
                let made = self.tree_of(model, plan, policies);
                made.map(|(tree, report)| {
                    made_tree = Some(Arc::new(tree));
                    Made::Tree(report)
                })
            }
        }));
        let outcome = match report {
            Ok(Ok(report)) => Outcome::Done(Box::new(report)),
            Ok(Err(message)) => Outcome::Failed(message),
            Err(payload) => {
                let message = panic_message(&*payload);
                Outcome::Failed(format!("the simulation panicked: {message}"))
            }
        };
        self.finish(outcome, made_tree);
    }

    /// Plays the runs of a tree and opens its start.
    fn tree_of(
        &self,
        model: &Arc<Model>,
        plan: &Plan,
        policies: &[Option<PolicyId>],
    ) -> Result<(Tree, TreeReport), String> {
        let settings = TreeSettings {
            seed: plan.seed,
            runs: NonZeroU64::new(plan.players).expect("not zero"),
            threads: plan.threads,
            unfold: self.settings.unfold.clone().unwrap_or_default(),
            ..TreeSettings::new(policies.to_vec())
        };
        let tree = model.tree(settings, self);
        let tree = tree.map_err(|error| error.to_string())?;
        let root = tree.open(&[], Uncounted(self));
        let root = root.map_err(|error| error.to_string())?;
        let info = tree.info();
        Ok((tree, TreeReport { info, root }))
    }

    /// Ends the job. A tree that it made replaces the one kept, at the same
    /// moment as it is seen to be done.
    fn finish(&self, outcome: Outcome, tree: Option<Arc<Tree>>) {
        self.end.send_modify(|end| {
            // The results of a cancelled job are lost, even if it got them all.
            let outcome = if self.cancelled.load(Ordering::Relaxed) {
                Outcome::Cancelled
            } else {
                if let (Outcome::Done(_), Some(tree)) = (&outcome, tree) {
                    *held(&self.tree) = Some((self.id, tree));
                }
                outcome
            };
            let seconds = self.started.elapsed().as_secs_f64();
            *end = Some(End { seconds, outcome });
        });
    }

    /// Stops the job if it is running, and waits until it has.
    pub async fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        let mut end = self.end.subscribe();
        // It cannot fail, since this holds the sender.
        let _ = end.wait_for(Option::is_some).await;
    }

    /// The job as it is now, in JSON.
    pub fn json(&self, with_report: bool) -> String {
        let end = self.end.borrow();
        let mut view = View {
            id: self.id,
            fingerprint: &self.fingerprint,
            request: &self.settings,
            state: "running",
            done: self.done.load(Ordering::Relaxed),
            total: self.total,
            seconds: self.started.elapsed().as_secs_f64(),
            message: None,
            report: with_report.then_some(None),
        };
        if let Some(end) = &*end {
            view.seconds = end.seconds;
            view.state = match &end.outcome {
                Outcome::Done(report) => {
                    view.report = with_report.then_some(Some(report));
                    "done"
                }
                Outcome::Failed(message) => {
                    view.message = Some(message);
                    "failed"
                }
                Outcome::Cancelled => "cancelled",
            };
        }
        serde_json::to_string(&view).expect("plain data")
    }
}

/// What a panic said, if it said it in words.
pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> &str {
    let literal = payload.downcast_ref::<&str>().copied();
    let formatted = payload.downcast_ref::<String>().map(String::as_str);
    literal.or(formatted).unwrap_or("for an unknown reason")
}
