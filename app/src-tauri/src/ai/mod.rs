//! The optional AI assistant (PLAN §5.9): key handling, photo reading,
//! questions about the recipe and error explanations. Requests go out only
//! when the user starts one; the key never leaves Rust.

pub mod context;
pub mod keys;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime};
use vagflash_ai::assistant::{self, Conversation};
use vagflash_ai::photo::{self, Confidence, ImageError};
use vagflash_ai::{AiError, ApiKey, Client, ClientConfig, Finish, KeyError, Reply, explain};
use vagflash_catalog::Catalog;
use vagflash_catalog::types::{Severity, Text};

use self::context::{CarFacts, Input};
use self::keys::{KeyStore, KeyStoreError, Keychain};
use crate::catalog::CatalogState;
use crate::error::{CommandError, CommandResult};
use crate::garage::Garage;
use crate::identify::{self, DecodedTrain};
use crate::prepare::steps::GuideLanguage;
use crate::settings;

const MODEL_KEY: &str = "ai_model";
const TEXT_INTERVAL: Duration = Duration::from_millis(250);

struct Session {
    conversation: Conversation,
    /// The running request, aborted by `assistant_cancel`.
    running: Option<tauri::async_runtime::JoinHandle<()>>,
}

pub struct AiState {
    client: Client,
    keys: Arc<dyn KeyStore>,
    sessions: Mutex<HashMap<String, Session>>,
}

impl AiState {
    pub fn new(client: Client, keys: Arc<dyn KeyStore>) -> Self {
        Self {
            client,
            keys,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, Session>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn init<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let client = Client::new(ClientConfig::default()).map_err(std::io::Error::other)?;
    app.manage(AiState::new(client, Arc::new(Keychain)));
    Ok(())
}

fn state<R: Runtime>(app: &AppHandle<R>) -> CommandResult<tauri::State<'_, AiState>> {
    app.try_state::<AiState>()
        .ok_or_else(|| CommandError::new("ai_unavailable"))
}

fn catalog<R: Runtime>(app: &AppHandle<R>) -> CommandResult<Arc<Catalog>> {
    app.try_state::<CatalogState>()
        .map(|c| c.catalog())
        .ok_or_else(|| CommandError::new("catalog_unavailable"))
}

pub fn ai_error(err: &AiError) -> CommandError {
    let mut out = CommandError::new(err.code());
    match err {
        AiError::RateLimited {
            retry_after: Some(after),
        } => out = out.with("seconds", after.as_secs()),
        AiError::Server { status } | AiError::Status { status } => out = out.with("status", status),
        _ => {}
    }
    out
}

fn store_error(err: &KeyStoreError) -> CommandError {
    match err {
        KeyStoreError::Unavailable(r) => {
            CommandError::new("ai_keychain_unavailable").with("reason", r)
        }
        KeyStoreError::Failed(r) => CommandError::new("ai_keychain_failed").with("reason", r),
    }
}

fn model<R: Runtime>(app: &AppHandle<R>) -> String {
    let model: String = settings::get(app, MODEL_KEY);
    if vagflash_ai::is_known_model(&model) {
        model
    } else {
        vagflash_ai::DEFAULT_MODEL.to_owned()
    }
}

fn load_key(keys: &dyn KeyStore) -> CommandResult<ApiKey> {
    keys.get()
        .map_err(|e| store_error(&e))?
        .ok_or_else(|| CommandError::new("ai_no_key"))
}

/// What Settings shows. There is deliberately no field for the key itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct AiStatus {
    pub has_key: bool,
    /// False when the keychain could not be read.
    pub keychain_available: bool,
    pub model: String,
    pub models: Vec<String>,
}

pub fn status(keys: &dyn KeyStore, model: String) -> AiStatus {
    let (has_key, keychain_available) = match keys.get() {
        Ok(key) => (key.is_some(), true),
        Err(_) => (false, false),
    };
    AiStatus {
        has_key,
        keychain_available,
        model,
        models: vagflash_ai::MODELS
            .iter()
            .map(|m| (*m).to_owned())
            .collect(),
    }
}

pub fn save_key(keys: &dyn KeyStore, key: &str) -> CommandResult<()> {
    let key = ApiKey::new(key).map_err(|e| {
        CommandError::new(match e {
            KeyError::Empty => "ai_key_empty",
            KeyError::Malformed | KeyError::TooLong => "ai_key_malformed",
        })
    })?;
    keys.set(&key).map_err(|e| store_error(&e))
}

#[tauri::command]
#[specta::specta]
pub fn ai_status<R: Runtime>(app: AppHandle<R>) -> CommandResult<AiStatus> {
    Ok(status(state(&app)?.keys.as_ref(), model(&app)))
}

/// The key goes from the UI to the keychain once; it is never sent back.
#[tauri::command]
#[specta::specta]
pub fn ai_save_key<R: Runtime>(app: AppHandle<R>, key: String) -> CommandResult<AiStatus> {
    let ai = state(&app)?;
    save_key(ai.keys.as_ref(), &key)?;
    Ok(status(ai.keys.as_ref(), model(&app)))
}

#[tauri::command]
#[specta::specta]
pub fn ai_remove_key<R: Runtime>(app: AppHandle<R>) -> CommandResult<AiStatus> {
    let ai = state(&app)?;
    ai.keys.delete().map_err(|e| store_error(&e))?;
    Ok(status(ai.keys.as_ref(), model(&app)))
}

#[tauri::command]
#[specta::specta]
pub fn ai_set_model<R: Runtime>(app: AppHandle<R>, model: String) -> CommandResult<AiStatus> {
    if !vagflash_ai::is_known_model(&model) {
        return Err(CommandError::new("ai_unknown_model").with("model", model));
    }
    settings::set(&app, MODEL_KEY, &model)?;
    Ok(status(state(&app)?.keys.as_ref(), model))
}

/// Asks the Models API whether the key works and can use the chosen model.
/// No tokens are spent.
#[tauri::command]
#[specta::specta]
pub async fn ai_test_key<R: Runtime>(app: AppHandle<R>) -> CommandResult<()> {
    let ai = state(&app)?;
    let key = load_key(ai.keys.as_ref())?;
    ai.client
        .check_model(&key, &model(&app))
        .await
        .map_err(|e| ai_error(&e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, specta::Type)]
pub struct AiUsage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cache_read_tokens: u32,
}

fn usage(reply: &Reply) -> AiUsage {
    let n = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
    AiUsage {
        input_tokens: n(reply.usage.input_tokens + reply.usage.cache_creation_input_tokens),
        output_tokens: n(reply.usage.output_tokens),
        cache_read_tokens: n(reply.usage.cache_read_input_tokens),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum PhotoConfidence {
    High,
    Medium,
    Low,
}

/// One value read from the photo and how our own parser judged it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct PhotoField {
    /// As the model read it.
    pub read: String,
    /// Our canonical form, when our parser accepts it.
    pub value: Option<String>,
    pub error: Option<CommandError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct PhotoResult {
    pub refused: bool,
    pub train: Option<PhotoField>,
    pub train_decoded: Option<DecodedTrain>,
    pub mu_version: Option<PhotoField>,
    pub hardware_part_numbers: Vec<PhotoField>,
    pub software_part_number: Option<String>,
    pub confidence: Option<PhotoConfidence>,
    pub unreadable_reason: Option<String>,
    pub usage: AiUsage,
}

pub fn photo_result(outcome: photo::Outcome, usage: AiUsage) -> PhotoResult {
    let empty = PhotoResult {
        refused: false,
        train: None,
        train_decoded: None,
        mu_version: None,
        hardware_part_numbers: Vec::new(),
        software_part_number: None,
        confidence: None,
        unreadable_reason: None,
        usage,
    };
    let reading = match outcome {
        photo::Outcome::Refused { .. } => {
            return PhotoResult {
                refused: true,
                ..empty
            };
        }
        photo::Outcome::Read(r) => r,
    };
    let (train, train_decoded) = match reading.train {
        Some(read) => match identify::decode(&read) {
            Ok(decoded) => (
                Some(PhotoField {
                    value: Some(decoded.canonical.clone()),
                    read,
                    error: None,
                }),
                Some(decoded),
            ),
            Err(e) => (
                Some(PhotoField {
                    read,
                    value: None,
                    error: Some(e),
                }),
                None,
            ),
        },
        None => (None, None),
    };
    let field = |read: String, check: fn(String) -> CommandResult<String>| {
        let result = check(read.clone());
        PhotoField {
            read,
            value: result.as_ref().ok().cloned(),
            error: result.err(),
        }
    };
    PhotoResult {
        refused: false,
        train,
        train_decoded,
        mu_version: reading
            .mu_version
            .map(|m| field(m, identify::check_mu_version)),
        hardware_part_numbers: reading
            .hardware_part_numbers
            .into_iter()
            .map(|p| field(p, identify::check_hardware_part_number))
            .collect(),
        software_part_number: reading.software_part_number,
        confidence: Some(match reading.confidence {
            Confidence::High => PhotoConfidence::High,
            Confidence::Medium => PhotoConfidence::Medium,
            Confidence::Low => PhotoConfidence::Low,
        }),
        unreadable_reason: reading.unreadable_reason,
        usage,
    }
}

/// `data` is the cropped, downscaled image as base64. Nothing is saved:
/// the UI fills the form and the user confirms.
#[tauri::command]
#[specta::specta]
pub async fn ai_read_photo<R: Runtime>(
    app: AppHandle<R>,
    media_type: String,
    data: String,
) -> CommandResult<PhotoResult> {
    let ai = state(&app)?;
    let key = load_key(ai.keys.as_ref())?;
    let request = photo::request(&model(&app), &media_type, &data).map_err(|e| {
        CommandError::new(match e {
            ImageError::MediaType => "ai_image_type",
            ImageError::TooLarge => "ai_image_too_large",
            ImageError::Empty => "ai_image_empty",
        })
    })?;
    let reply = ai
        .client
        .create(&key, &request)
        .await
        .map_err(|e| ai_error(&e))?;
    let outcome = photo::parse(&reply).map_err(|e| ai_error(&e))?;
    Ok(photo_result(outcome, usage(&reply)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    Assistant,
    Explain,
}

/// A new conversation. `context` is exactly what is sent with every
/// question, shown to the user before the first one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct AssistantSession {
    pub id: String,
    pub kind: SessionKind,
    pub model: String,
    pub context: String,
    /// The only URLs an answer may link to.
    pub links: Vec<String>,
}

fn car_facts<R: Runtime>(
    app: &AppHandle<R>,
    car_id: Option<&str>,
) -> CommandResult<Option<CarFacts>> {
    let Some(id) = car_id else { return Ok(None) };
    let garage = app
        .try_state::<Garage>()
        .ok_or_else(|| CommandError::new("garage_read_failed"))?;
    let car = garage.get(id)?;
    Ok(Some(CarFacts {
        train: car.train,
        brand: car.brand,
        mu_version: car.mu_version,
    }))
}

fn open_session<R: Runtime>(
    app: &AppHandle<R>,
    kind: SessionKind,
    job_id: Option<String>,
    car_id: Option<String>,
    language: GuideLanguage,
    problem: Option<(Option<String>, Option<String>)>,
) -> CommandResult<AssistantSession> {
    let ai = state(app)?;
    let catalog = catalog(app)?;
    let job = job_id
        .map(|id| crate::prepare::commands::job(app, &id))
        .transpose()?;
    let car_id = car_id.or_else(|| job.as_ref().map(|j| j.car_id.clone()));
    // A car deleted since the job ran still leaves the job's train.
    let car = car_facts(app, car_id.as_deref()).unwrap_or(None);
    let built = context::build(
        &catalog.content,
        Input {
            language,
            car,
            job: job.as_ref(),
            problem,
        },
    )?;
    let model = model(app);
    let conversation = match kind {
        SessionKind::Assistant => Conversation::new(assistant::PROMPT, &model, built.json.clone()),
        SessionKind::Explain => explain::conversation(&model, built.json.clone()),
    };
    let id = uuid::Uuid::new_v4().to_string();
    ai.sessions().insert(
        id.clone(),
        Session {
            conversation,
            running: None,
        },
    );
    Ok(AssistantSession {
        id,
        kind,
        model,
        context: built.json,
        links: built.links,
    })
}

#[tauri::command]
#[specta::specta]
pub fn assistant_start<R: Runtime>(
    app: AppHandle<R>,
    job_id: Option<String>,
    car_id: Option<String>,
    language: GuideLanguage,
) -> CommandResult<AssistantSession> {
    open_session(&app, SessionKind::Assistant, job_id, car_id, language, None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AnswerFinish {
    Complete,
    Truncated,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct AssistantAnswer {
    pub text: String,
    pub finish: AnswerFinish,
    pub usage: AiUsage,
}

/// Streams the answer as text pieces, at most four a second, then returns
/// the whole answer.
#[tauri::command]
#[specta::specta]
pub async fn assistant_ask<R: Runtime>(
    app: AppHandle<R>,
    session_id: String,
    question: String,
    on_text: Channel<String>,
) -> CommandResult<AssistantAnswer> {
    let question = question.trim().to_owned();
    if question.is_empty() {
        return Err(CommandError::new("ai_empty_question"));
    }
    let ai = state(&app)?;
    let key = load_key(ai.keys.as_ref())?;
    let request = {
        let sessions = ai.sessions();
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| CommandError::new("ai_no_session"))?;
        if session
            .running
            .as_ref()
            .is_some_and(|h| !h.inner().is_finished())
        {
            return Err(CommandError::new("ai_busy"));
        }
        session.conversation.request(&question)
    };

    let client = ai.client.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let task = tauri::async_runtime::spawn(async move {
        let mut pending = String::new();
        let mut last = Instant::now();
        let result = client
            .stream(&key, &request, |piece| {
                pending.push_str(piece);
                if last.elapsed() >= TEXT_INTERVAL {
                    let _ = on_text.send(std::mem::take(&mut pending));
                    last = Instant::now();
                }
            })
            .await;
        if !pending.is_empty() {
            let _ = on_text.send(pending);
        }
        let _ = tx.send(result);
    });
    if let Some(session) = ai.sessions().get_mut(&session_id) {
        session.running = Some(task);
    }
    let result = rx.await.map_err(|_| CommandError::new("ai_cancelled"))?;
    let reply = result.map_err(|e| ai_error(&e))?;

    let finish = match reply.finish {
        Finish::Complete => AnswerFinish::Complete,
        Finish::Truncated => AnswerFinish::Truncated,
        Finish::Refused { .. } => AnswerFinish::Refused,
        Finish::Other { ref reason } => {
            return Err(CommandError::new("ai_unexpected_stop").with("reason", reason));
        }
    };
    if let Some(session) = ai.sessions().get_mut(&session_id) {
        session.conversation.record(&question, &reply);
        session.running = None;
    }
    Ok(AssistantAnswer {
        text: if finish == AnswerFinish::Refused {
            String::new()
        } else {
            reply.text()
        },
        finish,
        usage: usage(&reply),
    })
}

#[tauri::command]
#[specta::specta]
pub fn assistant_cancel<R: Runtime>(app: AppHandle<R>, session_id: String) -> CommandResult<()> {
    if let Some(session) = state(&app)?.sessions().get_mut(&session_id)
        && let Some(task) = session.running.take()
    {
        task.abort();
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn assistant_end<R: Runtime>(app: AppHandle<R>, session_id: String) -> CommandResult<()> {
    if let Some(mut session) = state(&app)?.sessions().remove(&session_id)
        && let Some(task) = session.running.take()
    {
        task.abort();
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct IssueMatch {
    pub id: String,
    pub severity: Severity,
    pub symptom: Text,
    pub cause: Text,
    pub fix: Text,
    pub sources: Vec<String>,
}

/// Catalog first: known issues that list exactly this code for the unit.
/// When there is one, the UI shows it and no request is made.
#[tauri::command]
#[specta::specta]
pub fn explain_lookup<R: Runtime>(
    app: AppHandle<R>,
    code: String,
    job_id: Option<String>,
    car_id: Option<String>,
) -> CommandResult<Vec<IssueMatch>> {
    let catalog = catalog(&app)?;
    let job = job_id
        .map(|id| crate::prepare::commands::job(&app, &id))
        .transpose()?;
    let car_id = car_id.or_else(|| job.as_ref().map(|j| j.car_id.clone()));
    let train = job.as_ref().map(|j| j.train_before.clone()).or_else(|| {
        car_facts(&app, car_id.as_deref())
            .ok()
            .flatten()
            .map(|c| c.train)
    });
    let family = train
        .and_then(|t| identify::decode(&t).ok())
        .map(|d| d.family);
    Ok(context::exact_issues(&catalog.content, &code)
        .into_iter()
        .filter(|i| {
            family.as_ref().is_none_or(|f| {
                i.applies_to.families.is_empty() || i.applies_to.families.contains(f)
            })
        })
        .map(|i| IssueMatch {
            id: i.id.clone(),
            severity: i.severity,
            symptom: i.symptom.clone(),
            cause: i.cause.clone(),
            fix: i.fix.clone(),
            sources: i.sources.iter().map(|c| c.url.clone()).collect(),
        })
        .collect())
}

/// An explanation conversation about one step and what the unit showed.
#[tauri::command]
#[specta::specta]
pub fn explain_start<R: Runtime>(
    app: AppHandle<R>,
    job_id: Option<String>,
    car_id: Option<String>,
    step_key: Option<String>,
    code: Option<String>,
    language: GuideLanguage,
) -> CommandResult<AssistantSession> {
    let code = code.filter(|c| !c.trim().is_empty());
    open_session(
        &app,
        SessionKind::Explain,
        job_id,
        car_id,
        language,
        Some((step_key, code)),
    )
}

#[cfg(test)]
mod tests;
