//! The requests of `docs/SERVER.md`.

use std::num::NonZeroU64;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{Method, StatusCode, Uri};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use mcbuilder_engine::report::{
    ComboSettings, CombosError, OptionsError, Search, Tree, TreeError, TreeStep,
};
use mcbuilder_engine::runtime::Plan;
use mcbuilder_engine::{Error, Model};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::App;
use crate::access::guard;
use crate::app;
use crate::jobs::{Job, Kind, Settings, Work, panic_message};
use crate::project::{Metric, Project};

/// The largest whole number a browser keeps exact.
const MOST_SEED: u64 = (1 << 53) - 1;

pub(crate) fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/", get(app::root))
        .route("/api/project", get(project))
        .route("/api/jobs", get(list).post(start))
        .route("/api/jobs/{id}", get(job).delete(cancel))
        .route("/api/jobs/{id}/open", post(open))
        .route("/api/jobs/{id}/search", post(search))
        .fallback(elsewhere)
        .method_not_allowed_fallback(async || not_allowed())
        .layer(from_fn_with_state(Arc::clone(&app), guard))
        .with_state(app)
}

/// Any other address: a file of the web app, or nothing.
async fn elsewhere(method: Method, uri: Uri) -> Response {
    match app::file(uri.path()) {
        Some(file) if method == Method::GET || method == Method::HEAD => file,
        Some(_) => not_allowed().into_response(),
        None => Refused::new(StatusCode::NOT_FOUND, "there is nothing here").into_response(),
    }
}

fn not_allowed() -> Refused {
    let message = "this cannot be done here with that method";
    Refused::new(StatusCode::METHOD_NOT_ALLOWED, message)
}

/// An answer that says what is wrong.
#[derive(Serialize)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "ErrorBody"))]
pub(crate) struct Refused {
    #[serde(skip)]
    status: StatusCode,
    message: String,
    /// The mistakes of the project, if it has any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(any(test, feature = "ts"), ts(as = "Option<Vec<Error>>", optional))]
    errors: Vec<Error>,
    /// For a path that no run takes, the longest part of it that runs do.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    taken: Option<Vec<TreeStep>>,
}

impl Refused {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            errors: Vec::new(),
            taken: None,
        }
    }

    /// For a mistake in the request or the project.
    fn mistake(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, message)
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let json = serde_json::to_string(&self).expect("plain data");
        send(self.status, json)
    }
}

fn send(status: StatusCode, json: String) -> Response {
    (status, [(CONTENT_TYPE, "application/json")], json).into_response()
}

/// Loads the project away from the thread that answers requests.
async fn load(app: &Arc<App>) -> Result<Project, Refused> {
    let app = Arc::clone(app);
    let loading = tokio::task::spawn_blocking(move || Project::load(&app.registry, &app.read));
    loading.await.map_err(|error| {
        let message = match error.try_into_panic() {
            Ok(payload) => format!("loading panicked: {}", panic_message(&*payload)),
            Err(error) => format!("the project could not be loaded: {error}"),
        };
        Refused::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    })
}

#[derive(Serialize)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "ProjectOverview"))]
pub(crate) struct Overview<'a> {
    fingerprint: &'a str,
    name: Option<&'a str>,
    errors: &'a [Error],
    policies: Vec<&'a str>,
    metrics: &'a [Metric],
    /// `null` if the project has no `combos` block.
    combos: Option<Combos>,
    /// Those that a tree can unfold.
    graphs: Vec<String>,
}

/// What a job of combos can compare.
#[derive(Serialize)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "ProjectCombos"))]
pub(crate) struct Combos {
    /// The one used if a job names none.
    measure: String,
    /// Those that can be used.
    measures: Vec<String>,
}

async fn project(State(app): State<Arc<App>>) -> Result<Response, Refused> {
    let project = load(&app).await?;
    let (errors, policies) = match &project.model {
        Ok(model) => (&[][..], model.policies().collect()),
        Err(errors) => (&errors[..], Vec::new()),
    };
    let combos = project.model.as_ref().ok().and_then(|model| {
        let (measure, measures) = model.combo_measures()?;
        Some(Combos {
            measure: measure.to_string(),
            measures,
        })
    });
    let graphs = project.model.as_ref().map(Model::unfoldable);
    let overview = Overview {
        fingerprint: &project.fingerprint,
        name: project.name.as_deref(),
        errors,
        policies,
        metrics: &project.metrics,
        combos,
        graphs: graphs.unwrap_or_default(),
    };
    let json = serde_json::to_string(&overview).expect("plain data");
    Ok(send(StatusCode::OK, json))
}

/// The body of a request to start a job.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "JobRequest"))]
pub(crate) struct Asked {
    kind: Kind,
    #[serde(default)]
    #[cfg_attr(any(test, feature = "ts"), ts(as = "Option<Vec<String>>", optional))]
    policies: Vec<String>,
    #[serde(default = "seed")]
    #[cfg_attr(any(test, feature = "ts"), ts(as = "Option<u64>", optional))]
    seed: u64,
    #[serde(default = "campaign")]
    #[cfg_attr(any(test, feature = "ts"), ts(as = "Option<u64>", optional))]
    campaign: NonZeroU64,
    /// The default is that of the command that `kind` names.
    #[cfg_attr(any(test, feature = "ts"), ts(as = "Option<u64>", optional))]
    runs: Option<NonZeroU64>,
    /// This and the next two are only for combos.
    #[cfg_attr(any(test, feature = "ts"), ts(as = "Option<u64>", optional))]
    screen: Option<NonZeroU64>,
    #[cfg_attr(any(test, feature = "ts"), ts(as = "Option<u64>", optional))]
    top: Option<NonZeroU64>,
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    measure: Option<String>,
    /// Only for trees: the graphs whose steps are shown.
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    unfold: Option<Vec<String>>,
}

// The defaults of `mcb run`, `mcb options`, `mcb combos` and `mcb tree`.
fn seed() -> u64 {
    1
}

fn campaign() -> NonZeroU64 {
    NonZeroU64::MIN
}

fn runs(kind: Kind) -> NonZeroU64 {
    let runs = match kind {
        Kind::Run => 100_000,
        Kind::Options => 10_000,
        Kind::Combos => 20_000,
        Kind::Tree => 10_000,
    };
    NonZeroU64::new(runs).expect("not zero")
}

fn parse(body: &[u8]) -> Result<Asked, Refused> {
    // Without this, a list of the values in order would do as well.
    if body.trim_ascii_start().first() != Some(&b'{') {
        return Err(Refused::mistake("the request must be a JSON object"));
    }
    let asked: Asked = serde_json::from_slice(body)
        .map_err(|error| Refused::mistake(format!("the request cannot be read: {error}")))?;
    if asked.seed > MOST_SEED {
        let message = format!("'seed' must be at most {MOST_SEED}");
        return Err(Refused::mistake(message));
    }
    Ok(asked)
}

/// Loads the project and works out what a job would do.
async fn prepare(app: &Arc<App>, asked: Asked) -> Result<Work, Refused> {
    let project = load(app).await?;
    let model = project.model.map_err(|errors| Refused {
        errors,
        ..Refused::mistake("the project has mistakes")
    })?;
    let policies = model
        .choose_policies(&asked.policies)
        .map_err(Refused::mistake)?;
    // A project without policies has one, which has no name.
    let names = match &asked.policies {
        names if !names.is_empty() => names.clone(),
        _ => model.policies().map(str::to_string).collect(),
    };
    let campaign = asked.campaign;
    let tree = matches!(asked.kind, Kind::Tree);
    if asked.unfold.is_some() && !tree {
        return Err(Refused::mistake("only a tree has 'unfold'"));
    }
    if tree && campaign.get() > 1 {
        let message = "trees have no campaigns, so 'campaign' can only be 1";
        return Err(Refused::mistake(message));
    }
    if matches!(asked.kind, Kind::Options) && !model.measures_options() {
        let error = OptionsError::NothingToMeasure;
        return Err(Refused::mistake(error.to_string()));
    }
    let asked_runs = asked.runs.unwrap_or_else(|| runs(asked.kind));
    let players = asked_runs.get().div_ceil(campaign.get());
    let too_many = || Refused::mistake("there are too many runs to number");
    let runs = players.checked_mul(campaign.get()).ok_or_else(too_many)?;
    let combos = match asked.kind {
        Kind::Combos => Some(combo_settings(&model, &asked)?),
        _ => None,
    };
    // Combos play many more runs than they are asked for.
    let each = match &combos {
        Some(settings) => model
            .combos_work(runs, settings.screen.get(), settings.top.get())
            .ok_or_else(too_many)?,
        None => runs,
    };
    let unfold = tree.then(|| asked.unfold.clone().unwrap_or_default());
    if let (Some(unfold), Some(runs)) = (&unfold, NonZeroU64::new(runs)) {
        let checked = model.check_tree(runs, unfold);
        checked.map_err(|error| Refused::mistake(error.to_string()))?;
    }
    let total = each.checked_mul(policies.len() as u64);
    let total = total.ok_or_else(too_many)?;
    Ok(Work {
        fingerprint: project.fingerprint,
        settings: Settings {
            kind: asked.kind,
            policies: names,
            seed: asked.seed,
            campaign: campaign.get(),
            runs,
            screen: combos.as_ref().map(|c| c.screen.get()),
            top: combos.as_ref().map(|c| c.top.get()),
            measure: combos.as_ref().and_then(|c| c.measure.clone()),
            unfold,
        },
        total,
        combos,
        plan: Plan {
            policy: None,
            seed: asked.seed,
            players,
            campaign,
            threads: app.threads,
        },
        policies,
        model: Arc::new(model),
    })
}

/// What a job of combos is to do, with everything filled in.
fn combo_settings(model: &Model, asked: &Asked) -> Result<ComboSettings, Refused> {
    let refuse = |error: CombosError| Refused::mistake(error.to_string());
    let Some((measure, known)) = model.combo_measures() else {
        return Err(refuse(CombosError::NoBlock));
    };
    if asked.campaign.get() > 1 {
        let message = "combos have no campaigns, so 'campaign' can only be 1";
        return Err(Refused::mistake(message));
    }
    let measure = asked.measure.as_deref().unwrap_or(measure);
    if !known.iter().any(|name| name == measure) {
        return Err(refuse(CombosError::Measure {
            asked: measure.to_string(),
            known,
        }));
    }
    let whole = |asked: Option<NonZeroU64>, default| {
        asked.unwrap_or(NonZeroU64::new(default).expect("not zero"))
    };
    Ok(ComboSettings {
        screen: whole(asked.screen, 2000),
        top: whole(asked.top, 10),
        measure: Some(measure.to_string()),
    })
}

async fn start(
    State(app): State<Arc<App>>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refused> {
    let body = body.map_err(|error| Refused::new(error.status(), error.body_text()))?;
    let work = prepare(&app, parse(&body)?).await?;
    let job = app.jobs.start(work).ok_or_else(|| {
        let message = "another job is running";
        Refused::new(StatusCode::CONFLICT, message)
    })?;
    Ok(send(StatusCode::CREATED, job.json(true)))
}

async fn list(State(app): State<Arc<App>>) -> Response {
    let jobs: Vec<String> = app.jobs.all().iter().map(|job| job.json(false)).collect();
    send(StatusCode::OK, format!("[{}]", jobs.join(",")))
}

/// The job that a path names.
fn find(app: &App, id: Result<Path<String>, PathRejection>) -> Result<Arc<Job>, Refused> {
    let id = id.ok().and_then(|Path(id)| id.parse().ok());
    id.and_then(|id| app.jobs.find(id))
        .ok_or_else(|| Refused::new(StatusCode::NOT_FOUND, "there is no such job"))
}

async fn job(
    State(app): State<Arc<App>>,
    id: Result<Path<String>, PathRejection>,
) -> Result<Response, Refused> {
    Ok(send(StatusCode::OK, find(&app, id)?.json(true)))
}

async fn cancel(
    State(app): State<Arc<App>>,
    id: Result<Path<String>, PathRejection>,
) -> Result<Response, Refused> {
    let job = find(&app, id)?;
    job.cancel().await;
    Ok(send(StatusCode::OK, job.json(true)))
}

/// The body of a request to open a node.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
pub(crate) struct OpenRequest {
    /// From the start. It is empty for the start itself.
    path: Vec<PathStep>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
pub(crate) struct PathStep {
    node: String,
    way: String,
}

/// The body of a request to search a tree: a name or a formula.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
pub(crate) struct SearchRequest {
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    name: Option<String>,
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    formula: Option<String>,
    /// With `name` only: the collection that must hold the item.
    #[serde(rename = "in")]
    #[cfg_attr(any(test, feature = "ts"), ts(optional))]
    within: Option<String>,
}

/// The job and the request of a request about a tree.
fn about_tree<T: DeserializeOwned>(
    app: &App,
    id: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Result<(Arc<Job>, T), Refused> {
    let body = body.map_err(|error| Refused::new(error.status(), error.body_text()))?;
    let job = find(app, id)?;
    // Without this, a list of the values in order would do as well.
    if body.trim_ascii_start().first() != Some(&b'{') {
        return Err(Refused::mistake("the request must be a JSON object"));
    }
    let asked = serde_json::from_slice(&body)
        .map_err(|error| Refused::mistake(format!("the request cannot be read: {error}")))?;
    if !matches!(job.kind(), Kind::Tree) {
        return Err(Refused::mistake("this job is not a tree"));
    }
    if job.is_running() {
        let message = "this job is still running";
        return Err(Refused::new(StatusCode::CONFLICT, message));
    }
    Ok((job, asked))
}

/// Does `work` with the tree of a job, when its turn comes, and answers with what it gives.
async fn with_tree<T: Serialize + Send + 'static>(
    app: &App,
    job: &Job,
    work: impl FnOnce(&Tree) -> Result<T, TreeError> + Send + 'static,
) -> Result<Response, Refused> {
    let turn = Arc::clone(&app.opening).lock_owned().await;
    // The code takes it only now, so that requests in the queue do not hold on to an old tree.
    let tree = app.jobs.tree(job.id()).ok_or_else(|| {
        let message = "this tree is no longer kept; make it again";
        Refused::new(StatusCode::GONE, message)
    })?;
    let working = tokio::task::spawn_blocking(move || {
        // Held until the work is done, even if nobody waits for it.
        let _turn = turn;
        work(&tree)
    });
    let done = working.await.map_err(|error| {
        let message = match error.try_into_panic() {
            Ok(payload) => format!("the simulation panicked: {}", panic_message(&*payload)),
            Err(error) => format!("the tree could not be read: {error}"),
        };
        Refused::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    })?;
    let done = done.map_err(|error| {
        let message = error.to_string();
        match error {
            TreeError::UnknownNode(_) | TreeError::Search(_) => Refused::mistake(message),
            TreeError::Untaken { taken } => Refused {
                taken: Some(taken),
                ..Refused::mistake(message)
            },
            _ => Refused::new(StatusCode::INTERNAL_SERVER_ERROR, message),
        }
    })?;
    let json = serde_json::to_string(&done).expect("plain data");
    Ok(send(StatusCode::OK, json))
}

async fn open(
    State(app): State<Arc<App>>,
    id: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refused> {
    let (job, asked): (_, OpenRequest) = about_tree(&app, id, body)?;
    let path: Vec<TreeStep> = asked
        .path
        .into_iter()
        .map(|step| TreeStep {
            node: step.node,
            way: step.way,
            graph: None,
        })
        .collect();
    with_tree(&app, &job, move |tree| tree.open(&path, |_| {})).await
}

async fn search(
    State(app): State<Arc<App>>,
    id: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Refused> {
    let (job, asked): (_, SearchRequest) = about_tree(&app, id, body)?;
    let search = match (asked.name, asked.formula) {
        (Some(name), None) => Search::Name {
            name,
            within: asked.within,
        },
        (None, Some(formula)) if asked.within.is_none() => Search::Formula(formula),
        (None, Some(_)) => return Err(Refused::mistake("'in' goes only with 'name'")),
        _ => {
            let message = "give a 'name' or a 'formula', and not both";
            return Err(Refused::mistake(message));
        }
    };
    with_tree(&app, &job, move |tree| tree.search(&search, |_| {})).await
}
