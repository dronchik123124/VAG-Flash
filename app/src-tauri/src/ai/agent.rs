//! The assistant's hands. Looking things up runs at once; anything that
//! changes the garage, creates a job or starts a download waits for the
//! user's click. Writing to a drive has no tool at all: the user presses
//! that button themselves.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::oneshot;
use vagflash_ai::agent::{Agent, MAX_PHOTOS, Outcome, Question, ToolHost, ToolOutput};
use vagflash_ai::{ToolCall, WebEvent};
use vagflash_catalog::types::{Brand, PackageKind};

use super::{AiUsage, ai_error, catalog, image_error, load_key, model, state, tools, usage_of};
use crate::error::{CommandError, CommandResult};
use crate::garage::{Car, CarInput, Garage};
use crate::prepare::commands as prepare;
use crate::prepare::plan::{Goal, RecipeView, plan_selected, recipe_view};
use crate::prepare::steps::GuideLanguage;

const TEXT_INTERVAL: Duration = Duration::from_millis(80);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AgentPage {
    Start,
    Garage,
    AddCar,
    Car,
    Prepare,
    Job,
    Library,
    Drives,
    Guides,
    Settings,
    Assistant,
}

/// Where the user is when they ask, so "this step" or "my car" mean something.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, specta::Type)]
pub struct AgentPlace {
    pub page: AgentPage,
    pub car_id: Option<String>,
    pub job_id: Option<String>,
    /// The step on screen, `procedure/part/step`.
    pub step_key: Option<String>,
    pub guide_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Running,
    Done,
    Failed,
    Declined,
}

/// What the user is asked to agree to, in full.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentAction {
    AddCar {
        car: CarInput,
    },
    UpdateCar {
        name: String,
        /// Only the fields that change.
        changes: Vec<FieldChange>,
    },
    StartJob {
        car: String,
        goals: Vec<Goal>,
        recipe: RecipeView,
    },
    StartDownload {
        car: String,
        goals: Vec<Goal>,
        recipe: RecipeView,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct FieldChange {
    pub field: String,
    pub before: Option<String>,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentEvent {
    Text {
        text: String,
    },
    /// Sent when a tool starts and again when it ends, with the same id.
    Tool {
        id: String,
        name: String,
        status: ToolStatus,
    },
    /// The tool waits for `agent_reply` with this id.
    Confirm {
        id: String,
        action: Box<AgentAction>,
    },
    Open {
        page: AgentPage,
        id: Option<String>,
        /// Start downloading the job that is opened.
        download: bool,
    },
    /// A web page the answer rests on. It has to be shown with the answer.
    Source {
        url: String,
        title: String,
    },
}

/// Text arrives in tiny pieces; they are joined so the window is not flooded.
/// Everything else goes out at once, after the text that came before it.
struct Stream {
    channel: Channel<AgentEvent>,
    pending: Mutex<(String, Instant)>,
}

impl Stream {
    fn new(channel: Channel<AgentEvent>) -> Self {
        Self {
            channel,
            pending: Mutex::new((String::new(), Instant::now())),
        }
    }

    fn pending(&self) -> MutexGuard<'_, (String, Instant)> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn text(&self, piece: &str) {
        let mut pending = self.pending();
        pending.0.push_str(piece);
        if pending.1.elapsed() >= TEXT_INTERVAL {
            self.send_text(&mut pending);
        }
    }

    fn send_text(&self, pending: &mut (String, Instant)) {
        if !pending.0.is_empty() {
            let text = std::mem::take(&mut pending.0);
            let _ = self.channel.send(AgentEvent::Text { text });
        }
        pending.1 = Instant::now();
    }

    fn event(&self, event: AgentEvent) {
        self.send_text(&mut self.pending());
        let _ = self.channel.send(event);
    }

    fn flush(&self) {
        self.send_text(&mut self.pending());
    }
}

pub(super) struct AgentSession {
    agent: Agent,
    links: Arc<Mutex<BTreeSet<String>>>,
    waiting: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    running: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl AgentSession {
    fn busy(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|h| !h.inner().is_finished())
    }

    fn stop(&mut self) {
        if let Some(task) = self.running.take() {
            task.abort();
        }
        self.waiting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

struct Host<R: Runtime> {
    app: AppHandle<R>,
    language: GuideLanguage,
    stream: Arc<Stream>,
    links: Arc<Mutex<BTreeSet<String>>>,
    waiting: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
}

/// Why a tool produced no result.
enum Stopped {
    Declined,
    Error(CommandError),
}

impl From<CommandError> for Stopped {
    fn from(e: CommandError) -> Self {
        Self::Error(e)
    }
}

type ToolResult = Result<Value, Stopped>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CarArg {
    car_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrainArg {
    train: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkinArg {
    train: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobArg {
    job_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanArg {
    car_id: String,
    goals: Vec<Goal>,
    package_ids: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowseArg {
    kind: PackageKind,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArg {
    query: String,
    car_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GuideArg {
    guide_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenArg {
    page: AgentPage,
    id: Option<String>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarFields {
    car_id: Option<String>,
    name: Option<String>,
    brand: Option<Brand>,
    model: Option<String>,
    year: Option<u16>,
    train: Option<String>,
    mu_version: Option<String>,
    hardware_part_number: Option<String>,
    hardware_version: Option<String>,
    navigation: Option<bool>,
    map_version: Option<String>,
}

fn args<T: DeserializeOwned>(input: &Value) -> Result<T, CommandError> {
    serde_json::from_value(input.clone())
        .map_err(|e| CommandError::new("agent_bad_arguments").with("reason", e))
}

fn goals(list: Vec<Goal>) -> CommandResult<Vec<Goal>> {
    if list.contains(&Goal::Activation) {
        return Err(CommandError::new("agent_no_activation"));
    }
    Ok(list)
}

/// A new car from what the assistant collected. The unit's own words decide
/// the brand when nobody named one.
pub fn new_car(fields: CarFields) -> CommandResult<CarInput> {
    let train = fields
        .train
        .ok_or_else(|| CommandError::new("garage_invalid_train").with("reason", "missing"))?;
    let decoded = crate::identify::decode(&train)?;
    let mut component_versions = std::collections::BTreeMap::new();
    if let Some(maps) = fields.map_version {
        component_versions.insert("maps".to_owned(), maps);
    }
    Ok(CarInput {
        name: fields
            .name
            .or_else(|| fields.model.clone())
            .unwrap_or_else(|| decoded.canonical.clone()),
        brand: fields.brand.or(decoded.suggested_brand),
        model: fields.model,
        year: fields.year,
        train: decoded.canonical,
        mu_version: fields.mu_version,
        hardware_part_number: fields.hardware_part_number,
        hardware_version: fields.hardware_version,
        navigation: fields.navigation,
        nav_button: None,
        component_versions,
        notes: String::new(),
    })
}

fn input_of(car: &Car) -> CarInput {
    CarInput {
        name: car.name.clone(),
        brand: car.brand,
        model: car.model.clone(),
        year: car.year,
        train: car.train.clone(),
        mu_version: car.mu_version.clone(),
        hardware_part_number: car.hardware_part_number.clone(),
        hardware_version: car.hardware_version.clone(),
        navigation: car.navigation,
        nav_button: car.nav_button,
        component_versions: car.component_versions.clone(),
        notes: car.notes.clone(),
    }
}

/// The car with the given fields replaced, and the list of what changes.
pub fn changed_car(car: &Car, fields: CarFields) -> (CarInput, Vec<FieldChange>) {
    let mut input = input_of(car);
    let mut changes = Vec::new();
    let mut note = |field: &str, before: Option<String>, after: String| {
        if before.as_deref() != Some(after.as_str()) {
            changes.push(FieldChange {
                field: field.to_owned(),
                before,
                after,
            });
        }
    };
    let id = |b: Brand| {
        serde_json::to_value(b)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    if let Some(v) = fields.name {
        note("name", Some(input.name.clone()), v.clone());
        input.name = v;
    }
    if let Some(v) = fields.brand {
        note("brand", input.brand.map(id), id(v));
        input.brand = Some(v);
    }
    if let Some(v) = fields.year {
        note("year", input.year.map(|y| y.to_string()), v.to_string());
        input.year = Some(v);
    }
    if let Some(v) = fields.train {
        note("train", Some(input.train.clone()), v.clone());
        input.train = v;
    }
    if let Some(v) = fields.navigation {
        note(
            "navigation",
            input.navigation.map(|n| n.to_string()),
            v.to_string(),
        );
        input.navigation = Some(v);
    }
    for (field, value, slot) in [
        ("model", fields.model, &mut input.model),
        ("mu_version", fields.mu_version, &mut input.mu_version),
        (
            "hardware_part_number",
            fields.hardware_part_number,
            &mut input.hardware_part_number,
        ),
        (
            "hardware_version",
            fields.hardware_version,
            &mut input.hardware_version,
        ),
    ] {
        if let Some(v) = value {
            note(field, slot.clone(), v.clone());
            *slot = Some(v);
        }
    }
    if let Some(v) = fields.map_version {
        note(
            "map_version",
            input.component_versions.get("maps").cloned(),
            v.clone(),
        );
        input.component_versions.insert("maps".to_owned(), v);
    }
    (input, changes)
}

impl<R: Runtime> Host<R> {
    fn garage(&self) -> CommandResult<tauri::State<'_, Garage>> {
        self.app
            .try_state::<Garage>()
            .ok_or_else(|| CommandError::new("garage_read_failed"))
    }

    fn expert(&self) -> bool {
        crate::settings::expert(&self.app)
    }

    /// Blocks this tool until the user answers. Cancelling the question
    /// drops the sender, which ends the wait.
    async fn confirm(&self, id: &str, action: AgentAction) -> Result<(), Stopped> {
        let (tx, rx) = oneshot::channel();
        self.waiting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_owned(), tx);
        self.stream.event(AgentEvent::Confirm {
            id: id.to_owned(),
            action: Box::new(action),
        });
        match rx.await {
            Ok(true) => Ok(()),
            _ => Err(Stopped::Declined),
        }
    }

    fn planned(&self, arg: PlanArg) -> CommandResult<(Car, Vec<Goal>, Vec<String>, RecipeView)> {
        let catalog = catalog(&self.app)?;
        let car = self.garage()?.get(&arg.car_id)?;
        let goals = goals(arg.goals)?;
        let picks = arg.package_ids.unwrap_or_default();
        let recipe = prepare::prepare_plan(
            self.app.clone(),
            car.id.clone(),
            goals.clone(),
            picks.clone(),
        )?;
        // The wizard shows firmware alone first; check the rest fits as well.
        plan_selected(&catalog.content, &car, &goals, self.expert(), &picks)
            .map(|p| recipe_view(&p, &catalog.content, &car.train))?;
        Ok((car, goals, picks, recipe))
    }

    async fn run(&self, call: &ToolCall) -> ToolResult {
        let input = &call.input;
        let language = self.language;
        let catalog = catalog(&self.app)?;
        let content = &catalog.content;
        Ok(match call.name.as_str() {
            "list_cars" => {
                let Nothing {} = args(input)?;
                self.garage()?
                    .list()?
                    .iter()
                    .map(tools::car_summary)
                    .collect()
            }
            "get_car" => {
                let arg: CarArg = args(input)?;
                let car = self.garage()?.get(&arg.car_id)?;
                tools::car_detail(content, &car, self.expert(), language)
            }
            "decode_train" => {
                let arg: TrainArg = args(input)?;
                tools::decode_train(content, &arg.train, language)?
            }
            "plan_recipe" => {
                let (_, _, _, recipe) = self.planned(args(input)?)?;
                tools::recipe(content, &recipe, language)
            }
            "list_firmware" => {
                let arg: TrainArg = args(input)?;
                tools::list_firmware(content, &arg.train, language)?
            }
            "browse_catalog" => {
                let arg: BrowseArg = args(input)?;
                tools::browse(content, arg.kind, language)
            }
            "list_skins" => {
                let arg: SkinArg = args(input)?;
                tools::skins(content, arg.train.as_deref(), language)
            }
            "search_help" => {
                let arg: SearchArg = args(input)?;
                let car = arg.car_id.map(|id| self.garage()?.get(&id)).transpose()?;
                tools::search_help(content, &arg.query, car.as_ref(), self.expert(), language)
            }
            "read_guide" => {
                let arg: GuideArg = args(input)?;
                tools::read_guide(content, &arg.guide_id, self.expert(), language)?
            }
            "list_jobs" => {
                let Nothing {} = args(input)?;
                let cars = self.garage()?.list()?;
                prepare::prepare_list(self.app.clone(), None)?
                    .iter()
                    .take(20)
                    .map(|j| tools::job_summary(j, &cars))
                    .collect()
            }
            "get_job" => {
                let arg: JobArg = args(input)?;
                let record = prepare::job(&self.app, &arg.job_id)?;
                let cars = self.garage()?.list()?;
                // A finished job can outlive the packages it was made of.
                let steps =
                    crate::prepare::steps::steps(&record, content, language).unwrap_or_default();
                tools::job_detail(content, &record.view(content), &steps, &cars, language)
            }
            "list_drives" => {
                let Nothing {} = args(input)?;
                let list = tauri::async_runtime::spawn_blocking(crate::drives::drives_list)
                    .await
                    .map_err(|e| CommandError::new("unknown").with("reason", e))??;
                tools::drives(&list)
            }
            "open_page" => {
                let arg: OpenArg = args(input)?;
                self.open(arg)?;
                json!({ "shown": true })
            }
            "add_car" => {
                let car = new_car(args(input)?)?;
                crate::garage::check(&car)?;
                self.confirm(&call.id, AgentAction::AddCar { car: car.clone() })
                    .await?;
                let saved = self.garage()?.create(car)?;
                self.open(OpenArg {
                    page: AgentPage::Garage,
                    id: None,
                })?;
                tools::car_detail(content, &saved, self.expert(), language)
            }
            "update_car" => {
                let fields: CarFields = args(input)?;
                let id = fields.car_id.clone().unwrap_or_default();
                let car = self.garage()?.get(&id)?;
                let (next, changes) = changed_car(&car, fields.clone());
                if changes.is_empty() {
                    return Ok(json!({ "changed": false }));
                }
                crate::garage::check(&next)?;
                self.confirm(
                    &call.id,
                    AgentAction::UpdateCar {
                        name: car.name.clone(),
                        changes,
                    },
                )
                .await?;
                // The car can be edited in the garage while the question is open.
                let (next, _) = changed_car(&self.garage()?.get(&id)?, fields);
                let saved = self.garage()?.update(&id, next)?;
                tools::car_detail(content, &saved, self.expert(), language)
            }
            "start_job" => {
                let (car, goals, picks, recipe) = self.planned(args(input)?)?;
                self.confirm(
                    &call.id,
                    AgentAction::StartJob {
                        car: car.name.clone(),
                        goals: goals.clone(),
                        recipe: recipe.clone(),
                    },
                )
                .await?;
                let job = prepare::prepare_start(self.app.clone(), car.id, goals, picks, recipe)?;
                self.open(OpenArg {
                    page: AgentPage::Job,
                    id: Some(job.id.clone()),
                })?;
                let mut out = tools::job_summary(&job, &self.garage()?.list()?);
                out["created_now"] = json!(true);
                out
            }
            "start_download" => {
                let arg: JobArg = args(input)?;
                // Not `prepare_get`: that one can move a journey to its next stage.
                let job = prepare::job(&self.app, &arg.job_id)?.view(content);
                if job.outcome.is_some()
                    || job.stage != crate::prepare::record::PrepareStage::Download
                {
                    return Err(CommandError::new("prepare_stage_not_ready").into());
                }
                let car = self
                    .garage()?
                    .get(&job.car_id)
                    .map(|c| c.name)
                    .unwrap_or_default();
                self.confirm(
                    &call.id,
                    AgentAction::StartDownload {
                        car,
                        goals: job.goals.clone(),
                        recipe: job.recipe.clone(),
                    },
                )
                .await?;
                self.stream.event(AgentEvent::Open {
                    page: AgentPage::Job,
                    id: Some(job.id),
                    download: true,
                });
                json!({ "started": true, "note": "The Download step shows the progress and any file the person has to get in the browser." })
            }
            other => {
                return Err(CommandError::new("agent_unknown_tool")
                    .with("name", other)
                    .into());
            }
        })
    }

    /// Ids are checked first, so the model hears about a wrong one instead of
    /// the user landing on an empty page.
    fn open(&self, arg: OpenArg) -> CommandResult<()> {
        match (arg.page, &arg.id) {
            (AgentPage::Car | AgentPage::Prepare, Some(id)) => {
                self.garage()?.get(id)?;
            }
            (AgentPage::Job, Some(id)) => {
                prepare::job(&self.app, id)?;
            }
            (AgentPage::Guides, Some(id)) => {
                tools::read_guide(
                    &catalog(&self.app)?.content,
                    id,
                    self.expert(),
                    self.language,
                )?;
            }
            (AgentPage::Car | AgentPage::Job, None) => {
                return Err(CommandError::new("agent_bad_arguments").with("reason", "id"));
            }
            _ => {}
        }
        self.stream.event(AgentEvent::Open {
            page: arg.page,
            id: arg.id,
            download: false,
        });
        Ok(())
    }
}

impl<R: Runtime> ToolHost for Host<R> {
    async fn call(&self, call: &ToolCall) -> ToolOutput {
        let status = |status| {
            self.stream.event(AgentEvent::Tool {
                id: call.id.clone(),
                name: call.name.clone(),
                status,
            });
        };
        status(ToolStatus::Running);
        match self.run(call).await {
            Ok(value) => {
                status(ToolStatus::Done);
                tools::links(
                    &value,
                    &mut self.links.lock().unwrap_or_else(|e| e.into_inner()),
                );
                ToolOutput {
                    content: value.to_string(),
                    is_error: false,
                }
            }
            Err(Stopped::Declined) => {
                status(ToolStatus::Declined);
                ToolOutput {
                    content: "The person declined. Nothing was changed.".to_owned(),
                    is_error: false,
                }
            }
            Err(Stopped::Error(e)) => {
                status(ToolStatus::Failed);
                tracing::debug!("assistant tool {}: {e}", call.name);
                ToolOutput {
                    content: json!({ "error": e.code, "details": e.params }).to_string(),
                    is_error: true,
                }
            }
        }
    }

    fn web(&self, event: WebEvent) {
        let link = |url: &str| {
            tools::links(
                &json!(url),
                &mut self.links.lock().unwrap_or_else(|e| e.into_inner()),
            );
        };
        match event {
            WebEvent::Started { id, tool } => self.stream.event(AgentEvent::Tool {
                id,
                name: tool,
                status: ToolStatus::Running,
            }),
            WebEvent::Finished {
                id,
                tool,
                pages,
                failed,
            } => {
                pages.iter().for_each(|p| link(&p.url));
                self.stream.event(AgentEvent::Tool {
                    id,
                    name: tool,
                    status: if failed {
                        ToolStatus::Failed
                    } else {
                        ToolStatus::Done
                    },
                });
            }
            WebEvent::Cited(page) => {
                link(&page.url);
                self.stream.event(AgentEvent::Source {
                    url: page.url,
                    title: page.title,
                });
            }
        }
    }
}

fn place_json<R: Runtime>(
    app: &AppHandle<R>,
    place: &AgentPlace,
    language: GuideLanguage,
) -> CommandResult<Value> {
    let catalog = catalog(app)?;
    let garage = app.try_state::<Garage>();
    let car = place
        .car_id
        .as_ref()
        .and_then(|id| garage.as_ref()?.get(id).ok());
    let cars = garage
        .as_ref()
        .and_then(|g| g.list().ok())
        .unwrap_or_default();
    let record = place
        .job_id
        .as_ref()
        .and_then(|id| prepare::job(app, id).ok());
    let step = record
        .as_ref()
        .zip(place.step_key.as_ref())
        .and_then(|(r, key)| {
            crate::prepare::steps::steps(r, &catalog.content, language)
                .ok()?
                .into_iter()
                .find(|s| &s.key == key)
        });
    let today = time::OffsetDateTime::now_utc().date();
    Ok(json!({
        "today": today.to_string(),
        "language": match language { GuideLanguage::En => "en", GuideLanguage::Uk => "uk" },
        "page": place.page,
        "cars_in_garage": cars.len(),
        "car": car.as_ref().map(tools::car_summary),
        "job": record.as_ref().map(|r| tools::job_summary(&r.view(&catalog.content), &cars)),
        "step_on_screen": step.map(|s| json!({ "key": s.key, "text": s.text })),
        "guide_on_screen": place.guide_id,
        "expert_mode": crate::settings::expert(app),
    }))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct AgentStarted {
    pub id: String,
    pub model: String,
}

/// Opens a conversation. Nothing is sent until the first question.
#[tauri::command]
#[specta::specta]
pub fn agent_start<R: Runtime>(app: AppHandle<R>) -> CommandResult<AgentStarted> {
    let ai = state(&app)?;
    let model = model(&app);
    let id = uuid::Uuid::new_v4().to_string();
    ai.agents().insert(
        id.clone(),
        AgentSession {
            agent: Agent::new(&model, tools::definitions()).with_web(),
            links: Arc::default(),
            waiting: Arc::default(),
            running: None,
        },
    );
    Ok(AgentStarted { id, model })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AgentFinish {
    Complete,
    Truncated,
    Refused,
    /// The question took too many steps.
    TooLong,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct AgentAnswer {
    pub finish: AgentFinish,
    pub usage: AiUsage,
    /// Pages the tools returned in this conversation; an answer may link only
    /// to these.
    pub links: Vec<String>,
}

/// A photo of the unit's screen, downscaled by the UI.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, specta::Type)]
pub struct AgentPhoto {
    pub media_type: String,
    /// Base64 without a data-URL prefix.
    pub data: String,
}

/// Answers one question. Text, tool activity and confirmations arrive over
/// `on_event`; the returned value closes the answer.
#[tauri::command]
#[specta::specta]
pub async fn agent_ask<R: Runtime>(
    app: AppHandle<R>,
    session_id: String,
    question: String,
    photos: Vec<AgentPhoto>,
    place: AgentPlace,
    language: GuideLanguage,
    on_event: Channel<AgentEvent>,
) -> CommandResult<AgentAnswer> {
    let question = question.trim().to_owned();
    if question.is_empty() {
        return Err(CommandError::new("ai_empty_question"));
    }
    let ai = state(&app)?;
    let key = load_key(ai.keys.as_ref())?;
    if photos.len() > MAX_PHOTOS {
        return Err(CommandError::new("ai_too_many_images").with("count", MAX_PHOTOS));
    }
    let photos = photos
        .iter()
        .map(|p| vagflash_ai::photo::attachment(&p.media_type, &p.data))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| image_error(&e))?;
    let place = place_json(&app, &place, language)?;
    let stream = Arc::new(Stream::new(on_event));
    let (tx, rx) = oneshot::channel();
    let links = {
        let mut agents = ai.agents();
        let session = agents
            .get_mut(&session_id)
            .ok_or_else(|| CommandError::new("ai_no_session"))?;
        if session.busy() {
            return Err(CommandError::new("ai_busy"));
        }
        let host = Host {
            app: app.clone(),
            language,
            stream: stream.clone(),
            links: session.links.clone(),
            waiting: session.waiting.clone(),
        };
        let (agent, client) = (session.agent.clone(), ai.client.clone());
        // The task and the lock are taken together, so a second question
        // cannot slip in between the check above and the start.
        session.running = Some(tauri::async_runtime::spawn(async move {
            let question = Question {
                state: &place,
                text: &question,
                photos,
            };
            let result = agent
                .ask(&client, &key, question, &host, |piece| stream.text(piece))
                .await;
            stream.flush();
            let _ = tx.send(result);
        }));
        session.links.clone()
    };
    let answer = rx
        .await
        .map_err(|_| CommandError::new("ai_cancelled"))?
        .map_err(|e| ai_error(&e))?;
    let links = links
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect();
    Ok(AgentAnswer {
        finish: match answer.outcome {
            Outcome::Complete => AgentFinish::Complete,
            Outcome::Truncated => AgentFinish::Truncated,
            Outcome::Refused => AgentFinish::Refused,
            Outcome::TooLong => AgentFinish::TooLong,
        },
        usage: usage_of(&answer.usage),
        links,
    })
}

/// The user's answer to a confirmation. An id that no longer waits is
/// ignored: the question was cancelled meanwhile.
#[tauri::command]
#[specta::specta]
pub fn agent_reply<R: Runtime>(
    app: AppHandle<R>,
    session_id: String,
    call_id: String,
    approved: bool,
) -> CommandResult<()> {
    let sender = state(&app)?.agents().get(&session_id).and_then(|s| {
        s.waiting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&call_id)
    });
    if let Some(sender) = sender {
        let _ = sender.send(approved);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn agent_cancel<R: Runtime>(app: AppHandle<R>, session_id: String) -> CommandResult<()> {
    if let Some(session) = state(&app)?.agents().get_mut(&session_id) {
        session.stop();
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn agent_end<R: Runtime>(app: AppHandle<R>, session_id: String) -> CommandResult<()> {
    if let Some(mut session) = state(&app)?.agents().remove(&session_id) {
        session.stop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::CatalogState;
    use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

    struct Fixture {
        host: Arc<Host<MockRuntime>>,
        events: Arc<Mutex<Vec<Value>>>,
        _app: tauri::App<MockRuntime>,
        _dir: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let mut context = mock_context(noop_assets());
        // Settings are read from the profile of this name, never the user's.
        context.config_mut().identifier = "io.github.dronchik123124.vagflash.unittest".into();
        let app = mock_builder()
            .plugin(tauri_plugin_store::Builder::new().build())
            .build(context)
            .unwrap();
        app.manage(Garage::new(dir.path()));
        app.manage(CatalogState::of(
            vagflash_catalog::compile::load(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
            )
            .content,
        ));
        prepare::manage(app.handle(), dir.path()).unwrap();
        let events: Arc<Mutex<Vec<Value>>> = Arc::default();
        let seen = events.clone();
        let channel = Channel::new(move |body| {
            if let tauri::ipc::InvokeResponseBody::Json(json) = body {
                seen.lock()
                    .unwrap()
                    .push(serde_json::from_str(&json).unwrap());
            }
            Ok(())
        });
        let host = Arc::new(Host {
            app: app.handle().clone(),
            language: GuideLanguage::Uk,
            stream: Arc::new(Stream::new(channel)),
            links: Arc::default(),
            waiting: Arc::default(),
        });
        Fixture {
            host,
            events,
            _app: app,
            _dir: dir,
        }
    }

    fn call(name: &str, input: Value) -> ToolCall {
        ToolCall {
            id: format!("call-{name}"),
            name: name.into(),
            input,
        }
    }

    fn car_args(train: &str) -> Value {
        json!({
            "name": "Touran", "brand": null, "model": null, "year": 2017, "train": train,
            "mu_version": "0624", "hardware_part_number": "3Q0035846", "hardware_version": null,
            "navigation": true, "map_version": null
        })
    }

    impl Fixture {
        /// Runs a call and answers its confirmation, if it asks for one.
        async fn run(&self, call: ToolCall, answer: bool) -> ToolOutput {
            let host = self.host.clone();
            let task = tokio::spawn(async move { host.call(&call).await });
            while !task.is_finished() {
                let waiting: Vec<_> = self.host.waiting.lock().unwrap().drain().collect();
                for (_, sender) in waiting {
                    sender.send(answer).unwrap();
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            task.await.unwrap()
        }

        fn kinds(&self) -> Vec<String> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .map(|e| {
                    let status = e["status"].as_str().unwrap_or_default();
                    format!("{} {status}", e["kind"].as_str().unwrap())
                        .trim_end()
                        .to_owned()
                })
                .collect()
        }

        fn cars(&self) -> Vec<Car> {
            self.host.garage().unwrap().list().unwrap()
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_car_is_added_only_after_the_user_agrees() {
        let f = fixture();
        let out = f
            .run(call("add_car", car_args("MST2_EU_VW_E0220D")), false)
            .await;
        assert!(!out.is_error);
        assert!(out.content.contains("declined"));
        assert!(f.cars().is_empty());
        assert_eq!(f.kinds(), ["tool running", "confirm", "tool declined"]);

        f.events.lock().unwrap().clear();
        let out = f
            .run(call("add_car", car_args("mst2_eu_vw_e0220d")), true)
            .await;
        assert!(!out.is_error, "{}", out.content);
        let cars = f.cars();
        assert_eq!(cars[0].train, "MST2_EU_VW_E0220D");
        assert_eq!(cars[0].mu_version.as_deref(), Some("MU0624"));
        assert_eq!(cars[0].brand, Some(Brand::Volkswagen));
        assert_eq!(f.kinds(), ["tool running", "confirm", "open", "tool done"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn values_the_garage_refuses_never_reach_a_confirmation() {
        let f = fixture();
        let out = f.run(call("add_car", car_args("Touran 2017")), true).await;
        assert!(out.is_error);
        assert_eq!(f.kinds(), ["tool running", "tool failed"]);
        let mut args = car_args("MST2_EU_VW_E0220D");
        args["mu_version"] = json!("abc");
        let out = f.run(call("add_car", args), true).await;
        assert!(out.content.contains("garage_invalid_mu_version"));
        assert!(f.cars().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_update_changes_only_the_named_fields() {
        let f = fixture();
        f.run(call("add_car", car_args("MST2_EU_VW_E0220D")), true)
            .await;
        let id = f.cars()[0].id.clone();
        let mut args = json!({
            "car_id": id, "name": null, "brand": null, "model": null, "year": null, "train": null,
            "mu_version": null, "hardware_part_number": null, "hardware_version": null,
            "navigation": null, "map_version": "2210"
        });
        f.events.lock().unwrap().clear();
        let out = f.run(call("update_car", args.clone()), true).await;
        assert!(!out.is_error, "{}", out.content);
        let confirm = f.events.lock().unwrap()[1].clone();
        assert_eq!(
            confirm["action"]["changes"],
            json!([{ "field": "map_version", "before": null, "after": "2210" }])
        );
        let car = &f.cars()[0];
        assert_eq!(car.component_versions["maps"], "2210");
        assert_eq!(car.year, Some(2017));

        args["map_version"] = json!(null);
        f.events.lock().unwrap().clear();
        f.run(call("update_car", args), true).await;
        assert_eq!(f.kinds(), ["tool running", "tool done"], "nothing to ask");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_job_starts_after_the_user_sees_the_recipe() {
        let f = fixture();
        f.run(call("add_car", car_args("MST2_EU_VW_E0220D")), true)
            .await;
        let id = f.cars()[0].id.clone();
        let args = json!({ "car_id": id, "goals": ["maps"], "package_ids": null });
        let planned = f.run(call("plan_recipe", args.clone()), true).await;
        assert!(planned.content.contains("published"), "{}", planned.content);

        f.events.lock().unwrap().clear();
        let out = f.run(call("start_job", args.clone()), false).await;
        assert!(out.content.contains("declined"));
        let jobs = |f: &Fixture| prepare::prepare_list(f.host.app.clone(), None).unwrap();
        assert!(jobs(&f).is_empty());

        f.events.lock().unwrap().clear();
        let out = f.run(call("start_job", args), true).await;
        assert!(!out.is_error, "{}", out.content);
        assert_eq!(jobs(&f).len(), 1);
        let events = f.events.lock().unwrap().clone();
        assert_eq!(events[1]["action"]["kind"], "start_job");
        assert_eq!(events[2]["page"], "job");
        assert_eq!(events[2]["id"], jobs(&f)[0].id);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn activation_and_firmware_without_a_route_are_refused() {
        let f = fixture();
        f.run(call("add_car", car_args("MST2_EU_VW_E0220D")), true)
            .await;
        let id = f.cars()[0].id.clone();
        for goal in ["activation", "firmware"] {
            let out = f
                .run(
                    call(
                        "start_job",
                        json!({ "car_id": id, "goals": [goal], "package_ids": null }),
                    ),
                    true,
                )
                .await;
            assert!(out.is_error, "{goal}: {}", out.content);
        }
        assert!(
            prepare::prepare_list(f.host.app.clone(), None)
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pages_open_only_for_things_that_exist() {
        let f = fixture();
        let open = |page: &str, id: Value| call("open_page", json!({ "page": page, "id": id }));
        assert!(!f.run(open("drives", json!(null)), true).await.is_error);
        assert!(f.run(open("car", json!("nope")), true).await.is_error);
        assert!(f.run(open("job", json!(null)), true).await.is_error);
        assert!(
            f.run(open("guides", json!("no/guide")), true)
                .await
                .is_error
        );
        let opened = f.kinds().into_iter().filter(|k| k == "open").count();
        assert_eq!(opened, 1);
    }

    #[test]
    fn text_goes_out_before_the_event_that_follows_it() {
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = seen.clone();
        let stream = Stream::new(Channel::new(move |body| {
            if let tauri::ipc::InvokeResponseBody::Json(json) = body {
                log.lock().unwrap().push(json);
            }
            Ok(())
        }));
        stream.text("Дивлюся ");
        stream.text("гараж.");
        stream.event(AgentEvent::Open {
            page: AgentPage::Garage,
            id: None,
            download: false,
        });
        let seen = seen.lock().unwrap();
        assert!(seen[0].contains("Дивлюся гараж."), "{seen:?}");
        assert!(seen[1].contains("open"));
    }

    /// The mock server accepts any request; only the real API shows that ours
    /// is valid. Uses the key saved in the app and the default model.
    #[tokio::test]
    #[ignore = "asks the real API with the saved key, which costs money"]
    async fn the_real_api_takes_our_requests() {
        use super::super::keys::{KeyStore, Keychain};
        let f = fixture();
        let key = Keychain.get().unwrap().expect("a saved key");
        let client = vagflash_ai::Client::new(vagflash_ai::ClientConfig::default()).unwrap();
        let agent = Agent::new(vagflash_ai::DEFAULT_MODEL, tools::definitions());
        let state = json!({ "today": "2026-12-27", "language": "uk", "page": "assistant", "cars_in_garage": 0 });
        for text in [
            "Яка остання прошивка для моєї MST2_EU_VW_E0220D?",
            "Додай її в гараж: Volkswagen Touran 2017, навігація є.",
        ] {
            let mut said = String::new();
            let question = Question {
                state: &state,
                text,
                photos: Vec::new(),
            };
            let answer = agent.ask(&client, &key, question, &*f.host, |t| said.push_str(t));
            let agree = async {
                loop {
                    let waiting: Vec<_> = f.host.waiting.lock().unwrap().drain().collect();
                    for (_, sender) in waiting {
                        sender.send(true).unwrap();
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            };
            let answer = tokio::select! { a = answer => a.unwrap(), () = agree => unreachable!() };
            println!("\n> {text}\n{said}\n{:?}", answer.usage);
            assert_eq!(answer.outcome, Outcome::Complete);
            assert!(!said.is_empty());
        }
        println!(
            "{:?}",
            f.events
                .lock()
                .unwrap()
                .iter()
                .filter(|e| e["kind"] == "tool")
                .collect::<Vec<_>>()
        );
        assert_eq!(f.host.garage().unwrap().list().unwrap().len(), 1);
    }
}
