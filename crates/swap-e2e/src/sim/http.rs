//! Discord REST surface and the test control API.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::multipart::Multipart;
use axum::extract::{FromRequest, Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};

use super::payload::{self, SimInteraction, SimOption};
use super::state::{
    GUILD_ID, PARTICIPANTS, SimAttachment, SimChannel, SimMessage, SimShared, SimUser,
};

const MAX_BODY: usize = 25 * 1024 * 1024;
const MESSAGE_EPOCH: i64 = 1_760_000_000;

pub(crate) fn router(shared: Arc<SimShared>) -> Router {
    Router::new()
        .route("/api/v10/users/@me", get(get_me))
        .route("/api/v10/users/@me/guilds", get(get_my_guilds))
        .route("/api/v10/users/@me/channels", post(create_dm))
        .route("/api/v10/guilds/{guild_id}", get(get_guild))
        .route(
            "/api/v10/guilds/{guild_id}/channels",
            get(get_guild_channels),
        )
        .route("/api/v10/guilds/{guild_id}/members", get(get_guild_members))
        .route(
            "/api/v10/guilds/{guild_id}/members/{user_id}",
            get(get_guild_member),
        )
        .route("/api/v10/users/{user_id}", get(get_user))
        .route("/api/v10/applications/@me", get(get_application))
        .route(
            "/api/v10/applications/{application_id}/guilds/{guild_id}/commands",
            put(set_guild_commands),
        )
        .route("/api/v10/channels/{channel_id}", get(get_channel))
        .route(
            "/api/v10/guilds/{guild_id}/threads/active",
            get(list_active_threads),
        )
        .route(
            "/api/v10/channels/{channel_id}/users/@me/threads/archived/private",
            get(list_joined_archived_threads),
        )
        .route(
            "/api/v10/channels/{channel_id}/thread-members",
            get(list_thread_members),
        )
        .route(
            "/api/v10/channels/{channel_id}/messages",
            post(create_message).get(list_messages),
        )
        .route(
            "/api/v10/channels/{channel_id}/messages/{message_id}",
            patch(edit_message),
        )
        .route(
            "/api/v10/channels/{channel_id}/threads",
            post(create_thread),
        )
        .route(
            "/api/v10/channels/{channel_id}/thread-members/{user_id}",
            put(add_thread_member),
        )
        .route(
            "/api/v10/interactions/{interaction_id}/{token}/callback",
            post(interaction_callback),
        )
        .route("/cdn/{attachment_id}/{filename}", get(download_attachment))
        .route("/_control/messages", post(control_message))
        .route("/_control/messages", get(control_messages))
        .route("/_control/interactions", post(control_interaction))
        .route("/_control/reset", post(control_reset))
        .route("/_control/state", get(control_state))
        .route("/_control/ready", get(control_ready))
        .with_state(shared)
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: u64,
    message: String,
}

impl ApiError {
    fn unknown_channel() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: 10003,
            message: "Unknown Channel".to_string(),
        }
    }

    fn unknown_user() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: 10013,
            message: "Unknown User".to_string(),
        }
    }

    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: 50035,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({ "message": self.message, "code": self.code })),
        )
            .into_response()
    }
}

async fn get_me(State(shared): State<Arc<SimShared>>) -> Json<Value> {
    let state = shared.state();
    let user = state
        .users
        .get(&shared.config.bot_user_id)
        .map(payload::user_json)
        .unwrap_or(Value::Null);
    Json(user)
}

async fn get_my_guilds(State(shared): State<Arc<SimShared>>) -> Json<Value> {
    Json(json!([payload::guild_json(
        &shared.config.guild_id,
        &shared.config.guild_name
    )]))
}

async fn get_guild(
    State(shared): State<Arc<SimShared>>,
    Path(guild_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if guild_id != shared.config.guild_id {
        return Err(ApiError {
            status: StatusCode::NOT_FOUND,
            code: 10004,
            message: "Unknown Guild".to_string(),
        });
    }
    Ok(Json(payload::guild_json(
        &shared.config.guild_id,
        &shared.config.guild_name,
    )))
}

async fn get_guild_channels(
    State(shared): State<Arc<SimShared>>,
    Path(guild_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if guild_id != shared.config.guild_id {
        return Err(ApiError {
            status: StatusCode::NOT_FOUND,
            code: 10004,
            message: "Unknown Guild".to_string(),
        });
    }
    let state = shared.state();
    let channels = state
        .channels
        .values()
        .filter(|channel| channel.guild_id.as_deref() == Some(guild_id.as_str()))
        .map(payload::guild_channel_json)
        .collect::<Vec<_>>();
    Ok(Json(Value::Array(channels)))
}

async fn get_guild_members(
    State(shared): State<Arc<SimShared>>,
    Path(guild_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if guild_id != shared.config.guild_id {
        return Err(ApiError {
            status: StatusCode::NOT_FOUND,
            code: 10004,
            message: "Unknown Guild".to_string(),
        });
    }
    let state = shared.state();
    let members = state
        .users
        .values()
        .map(|user| {
            json!({
                "user": payload::user_json(user),
                "nick": null,
                "roles": [],
                "joined_at": "2025-01-01T00:00:00.000000+00:00",
                "deaf": false,
                "mute": false,
                "flags": 0,
                "pending": false
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(Value::Array(members)))
}

/// One server member, as the account check reads it. A person who is not in
/// the simulated server is Unknown Member, so the caller reads the profile.
async fn get_guild_member(
    State(shared): State<Arc<SimShared>>,
    Path((guild_id, user_id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let state = shared.state();
    let Some(user) = state
        .users
        .get(&user_id)
        .filter(|_| guild_id == shared.config.guild_id)
    else {
        return Err(ApiError {
            status: StatusCode::NOT_FOUND,
            code: 10007,
            message: "Unknown Member".to_string(),
        });
    };
    Ok(Json(json!({
        "user": payload::user_json(user),
        "nick": null,
        "roles": [],
        "joined_at": "2025-01-01T00:00:00.000000+00:00",
        "deaf": false,
        "mute": false,
        "flags": 0,
        "pending": false
    })))
}

/// Any account's public profile. Discord answers for a person outside the
/// server too, so an unknown id gets a plain profile.
async fn get_user(
    State(shared): State<Arc<SimShared>>,
    Path(user_id): Path<String>,
) -> Json<Value> {
    let state = shared.state();
    let user = state.users.get(&user_id).cloned().unwrap_or(SimUser {
        id: user_id.clone(),
        username: format!("user{user_id}"),
        bot: false,
    });
    Json(payload::user_json(&user))
}

async fn get_application(State(shared): State<Arc<SimShared>>) -> Json<Value> {
    let state = shared.state();
    let bot = state
        .users
        .get(&shared.config.bot_user_id)
        .map(payload::user_json)
        .unwrap_or(Value::Null);
    Json(payload::application_json(
        &shared.config.application_id,
        &bot,
    ))
}

#[derive(Deserialize)]
struct DmRequest {
    recipient_id: String,
}

async fn create_dm(
    State(shared): State<Arc<SimShared>>,
    Json(request): Json<DmRequest>,
) -> Result<Json<Value>, ApiError> {
    let channel = ensure_dm_channel(&shared, &request.recipient_id)?;
    let state = shared.state();
    Ok(Json(payload::dm_channel_json(&channel, &state)))
}

async fn create_message(
    State(shared): State<Arc<SimShared>>,
    Path(channel_id): Path<String>,
    request: Request,
) -> Result<Json<Value>, ApiError> {
    {
        let state = shared.state();
        let blocked = state
            .dm_by_user
            .iter()
            .any(|(user, dm)| dm == &channel_id && state.dm_blocked.contains(user));
        if blocked {
            return Err(ApiError {
                status: StatusCode::FORBIDDEN,
                code: 50007,
                message: "Cannot send messages to this user".to_string(),
            });
        }
    }
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let mut content = String::new();
    let mut components = Vec::new();
    let mut files = Vec::new();
    let mut nonce = None;
    if content_type.starts_with("multipart/form-data") {
        let mut multipart = Multipart::from_request(request, &())
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        while let Some(field) = multipart
            .next_field()
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?
        {
            let name = field.name().unwrap_or_default().to_string();
            if name == "payload_json" {
                let text = field
                    .text()
                    .await
                    .map_err(|error| ApiError::bad_request(error.to_string()))?;
                let payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                content = payload
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                components = payload_components(&payload)?;
                nonce = enforced_nonce(&payload);
            } else if name.starts_with("files[") {
                let filename = field.file_name().unwrap_or("file.bin").to_string();
                let content_type = field.content_type().map(str::to_string);
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|error| ApiError::bad_request(error.to_string()))?;
                files.push((content_type, filename, bytes.to_vec()));
            }
        }
    } else {
        let bytes = axum::body::to_bytes(request.into_body(), MAX_BODY)
            .await
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let payload: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        content = payload
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        components = payload_components(&payload)?;
        nonce = enforced_nonce(&payload);
    }

    // Discord returns the first message for a repeated enforced nonce.
    let known = nonce.as_ref().and_then(|nonce| {
        let state = shared.state();
        let id = state.nonces.get(&(channel_id.clone(), nonce.clone()))?;
        let message = state
            .messages
            .get(&channel_id)?
            .iter()
            .find(|item| &item.id == id)?;
        Some(payload::message_json(message, &state, &shared.base_url))
    });
    if let Some(known) = known {
        return Ok(Json(known));
    }
    let message = store_message(
        &shared,
        &channel_id,
        &shared.config.bot_user_id,
        content,
        files,
    )?;
    if let Some(nonce) = nonce {
        shared
            .state_mut()
            .nonces
            .insert((channel_id.clone(), nonce), message.id.clone());
    }
    if !components.is_empty() {
        let mut state = shared.state_mut();
        if let Some(stored) = state
            .messages
            .get_mut(&channel_id)
            .and_then(|messages| messages.iter_mut().find(|item| item.id == message.id))
        {
            stored.components = components;
        }
    }
    let message = shared
        .state()
        .messages
        .get(&channel_id)
        .and_then(|messages| messages.iter().find(|item| item.id == message.id))
        .cloned()
        .unwrap_or(message);
    let state = shared.state();
    Ok(Json(payload::message_json(
        &message,
        &state,
        &shared.base_url,
    )))
}

/// The nonce of a payload with `enforce_nonce: true`.
fn enforced_nonce(payload: &Value) -> Option<String> {
    if payload.get("enforce_nonce").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    match payload.get("nonce")? {
        Value::String(nonce) => Some(nonce.clone()),
        Value::Number(nonce) => Some(nonce.to_string()),
        _ => None,
    }
}

/// Read the action rows of a message payload. Discord allows five rows, at
/// most five buttons in a row, and one select in a row with at most 25
/// options. Every component carries a custom id of at most 100 characters.
fn payload_components(payload: &Value) -> Result<Vec<Value>, ApiError> {
    let Some(rows) = payload.get("components").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    if rows.len() > 5 {
        return Err(ApiError::bad_request("too many action rows"));
    }
    for row in rows {
        if row.get("type").and_then(Value::as_u64) != Some(1) {
            return Err(ApiError::bad_request(
                "a top-level component must be an action row",
            ));
        }
        let components = row
            .get("components")
            .and_then(Value::as_array)
            .ok_or_else(|| ApiError::bad_request("an action row needs components"))?;
        if components.is_empty() || components.len() > 5 {
            return Err(ApiError::bad_request(
                "an action row holds one to five components",
            ));
        }
        for component in components {
            let custom_id = component
                .get("custom_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if custom_id.is_empty() || custom_id.len() > 100 {
                return Err(ApiError::bad_request("a component needs a custom id"));
            }
            match component.get("type").and_then(Value::as_u64) {
                Some(2) => {}
                Some(3) => {
                    if components.len() != 1 {
                        return Err(ApiError::bad_request("a select takes a whole action row"));
                    }
                    let options = component
                        .get("options")
                        .and_then(Value::as_array)
                        .map(Vec::len)
                        .unwrap_or(0);
                    if options == 0 || options > 25 {
                        return Err(ApiError::bad_request(
                            "a string select holds one to 25 options",
                        ));
                    }
                }
                _ => return Err(ApiError::bad_request("an unknown component type")),
            }
        }
    }
    Ok(rows.clone())
}

/// Record an interaction callback: type 4 (a message), type 7
/// (`UPDATE_MESSAGE`), or type 9 (a modal).
async fn interaction_callback(
    State(shared): State<Arc<SimShared>>,
    Path((interaction_id, _token)): Path<(String, String)>,
    Json(payload): Json<Value>,
) -> Result<axum::http::StatusCode, ApiError> {
    let kind = payload.get("type").and_then(Value::as_u64).unwrap_or(0);
    if kind != 4 && kind != 7 && kind != 9 {
        return Err(ApiError::bad_request(
            "only callback types 4, 7 and 9 are simulated",
        ));
    }
    let data = payload.get("data").cloned().unwrap_or(Value::Null);
    if kind == 9 {
        // A modal has one label with one text input (D-086).
        let custom_id = data
            .get("custom_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if custom_id.is_empty() || custom_id.len() > 100 {
            return Err(ApiError::bad_request("a modal needs a custom id"));
        }
        shared
            .state_mut()
            .interaction_replies
            .push(super::state::SimInteractionReply {
                interaction_id,
                kind,
                content: data
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                ephemeral: false,
                button_ids: vec![custom_id.to_string()],
            });
        return Ok(axum::http::StatusCode::NO_CONTENT);
    }
    let components = payload_components(&data)?;
    let button_ids = components
        .iter()
        .filter_map(|row| row.get("components").and_then(Value::as_array))
        .flatten()
        .filter_map(|button| button.get("custom_id").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let flags = data.get("flags").and_then(Value::as_u64).unwrap_or(0);
    let content = data
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let ephemeral = flags & 64 == 64;
    if kind == 7 {
        // Edit the message that the pressed component sits on, in place.
        let target = shared
            .state()
            .interaction_messages
            .get(&interaction_id)
            .cloned();
        if let Some((channel_id, message_id)) = target {
            let mut state = shared.state_mut();
            if let Some(message) = state
                .messages
                .get_mut(&channel_id)
                .and_then(|messages| messages.iter_mut().find(|message| message.id == message_id))
            {
                message.content = content.clone();
                message.components = components.clone();
            }
        }
    }
    if kind == 4 && !ephemeral {
        // A visible answer is a new message in the same channel, such as the
        // claim cap picker after the join message.
        let target = shared
            .state()
            .interaction_messages
            .get(&interaction_id)
            .map(|(channel_id, _)| channel_id.clone());
        if let Some(channel_id) = target {
            let author = shared.config.bot_user_id.clone();
            let message =
                store_message(&shared, &channel_id, &author, content.clone(), Vec::new())?;
            let mut state = shared.state_mut();
            if let Some(stored) = state
                .messages
                .get_mut(&channel_id)
                .and_then(|messages| messages.iter_mut().find(|item| item.id == message.id))
            {
                stored.components = components;
            }
        }
    }
    shared
        .state_mut()
        .interaction_replies
        .push(super::state::SimInteractionReply {
            interaction_id,
            kind,
            content,
            ephemeral,
            button_ids,
        });
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct MessageQuery {
    after: Option<String>,
    before: Option<String>,
    limit: Option<usize>,
}

async fn list_messages(
    State(shared): State<Arc<SimShared>>,
    Path(channel_id): Path<String>,
    Query(query): Query<MessageQuery>,
) -> Result<Json<Value>, ApiError> {
    let state = shared.state();
    if !state.channels.contains_key(&channel_id) {
        return Err(ApiError::unknown_channel());
    }
    let limit = query.limit.unwrap_or(50).min(100);
    let id_of = |message: &&crate::sim::state::SimMessage| message.id.parse::<u64>().ok();
    let all = state.messages.get(&channel_id);
    let messages: Vec<Value> = match (query.after.as_deref(), query.before.as_deref()) {
        // After a cursor: the oldest messages after it, oldest first.
        (Some(after), _) => {
            let after = after.parse::<u64>().unwrap_or(0);
            all.map(|messages| {
                messages
                    .iter()
                    .filter(|message| id_of(message).is_none_or(|id| id > after))
                    .take(limit)
                    .map(|message| payload::message_json(message, &state, &shared.base_url))
                    .collect()
            })
            .unwrap_or_default()
        }
        // Like Discord: no cursor or a before cursor gives the newest
        // messages first.
        (None, before) => {
            let before = before.and_then(|value| value.parse::<u64>().ok());
            all.map(|messages| {
                messages
                    .iter()
                    .rev()
                    .filter(|message| {
                        before.is_none_or(|before| id_of(message).is_some_and(|id| id < before))
                    })
                    .take(limit)
                    .map(|message| payload::message_json(message, &state, &shared.base_url))
                    .collect()
            })
            .unwrap_or_default()
        }
    };
    Ok(Json(Value::Array(messages)))
}

async fn get_channel(
    State(shared): State<Arc<SimShared>>,
    Path(channel_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let state = shared.state();
    let channel = state
        .channels
        .get(&channel_id)
        .ok_or_else(ApiError::unknown_channel)?;
    Ok(Json(payload::guild_channel_json(channel)))
}

/// The sim never archives a thread: every thread is active.
async fn list_active_threads(
    State(shared): State<Arc<SimShared>>,
    Path(guild_id): Path<String>,
) -> Json<Value> {
    let state = shared.state();
    let threads: Vec<Value> = state
        .channels
        .values()
        .filter(|channel| channel.kind == 12 && channel.guild_id.as_deref() == Some(&guild_id))
        .map(payload::guild_channel_json)
        .collect();
    Json(serde_json::json!({ "threads": threads, "members": [] }))
}

async fn list_joined_archived_threads(
    State(shared): State<Arc<SimShared>>,
    Path(channel_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if !shared.state().channels.contains_key(&channel_id) {
        return Err(ApiError::unknown_channel());
    }
    Ok(Json(
        serde_json::json!({ "threads": [], "members": [], "has_more": false }),
    ))
}

async fn list_thread_members(
    State(shared): State<Arc<SimShared>>,
    Path(channel_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let state = shared.state();
    let channel = state
        .channels
        .get(&channel_id)
        .ok_or_else(ApiError::unknown_channel)?;
    let members: Vec<Value> = channel
        .thread_members
        .iter()
        .map(|user_id| {
            serde_json::json!({
                "id": channel.id,
                "user_id": user_id,
                "join_timestamp": "2025-10-09T08:53:20.000000+00:00",
                "flags": 0
            })
        })
        .collect();
    Ok(Json(Value::Array(members)))
}

#[derive(Deserialize)]
struct EditMessage {
    content: Option<String>,
    components: Option<Value>,
}

async fn edit_message(
    State(shared): State<Arc<SimShared>>,
    Path((channel_id, message_id)): Path<(String, String)>,
    Json(request): Json<EditMessage>,
) -> Result<Json<Value>, ApiError> {
    let mut state = shared.state_mut();
    let message = state
        .messages
        .get_mut(&channel_id)
        .and_then(|messages| messages.iter_mut().find(|message| message.id == message_id))
        .ok_or_else(ApiError::unknown_channel)?;
    if let Some(content) = request.content {
        message.content = content;
    }
    if let Some(components) = request.components {
        message.components = components.as_array().cloned().unwrap_or_default();
    }
    let message = message.clone();
    Ok(Json(payload::message_json(
        &message,
        &state,
        &shared.base_url,
    )))
}

#[derive(Deserialize)]
struct ThreadRequest {
    name: String,
    #[serde(rename = "type")]
    kind: Option<u64>,
}

async fn create_thread(
    State(shared): State<Arc<SimShared>>,
    Path(channel_id): Path<String>,
    Json(request): Json<ThreadRequest>,
) -> Result<Json<Value>, ApiError> {
    let mut state = shared.state_mut();
    let parent = state
        .channels
        .get(&channel_id)
        .cloned()
        .ok_or_else(ApiError::unknown_channel)?;
    let id = shared.new_id();
    let thread = SimChannel {
        id: id.clone(),
        name: request.name,
        kind: request.kind.unwrap_or(12),
        guild_id: parent.guild_id,
        parent_id: Some(parent.id),
        recipients: Vec::new(),
        thread_members: vec![shared.config.bot_user_id.clone()],
    };
    state.channels.insert(id, thread.clone());
    Ok(Json(payload::guild_channel_json(&thread)))
}

async fn add_thread_member(
    State(shared): State<Arc<SimShared>>,
    Path((channel_id, user_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut state = shared.state_mut();
    let channel = state
        .channels
        .get_mut(&channel_id)
        .ok_or_else(ApiError::unknown_channel)?;
    if !channel.thread_members.contains(&user_id) {
        channel.thread_members.push(user_id);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn set_guild_commands(
    State(shared): State<Arc<SimShared>>,
    Path((_application_id, guild_id)): Path<(String, String)>,
    Json(commands): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    if guild_id != shared.config.guild_id {
        return Err(ApiError {
            status: StatusCode::NOT_FOUND,
            code: 10004,
            message: "Unknown Guild".to_string(),
        });
    }
    let commands = commands.as_array().cloned().unwrap_or_default();
    shared.state_mut().commands = commands.clone();
    shared.mark_commands_registered();
    Ok(Json(Value::Array(commands)))
}

async fn download_attachment(
    State(shared): State<Arc<SimShared>>,
    Path((attachment_id, _filename)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let state = shared.state();
    let bytes = state
        .attachment_bytes
        .get(&attachment_id)
        .cloned()
        .ok_or_else(ApiError::unknown_channel)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Bytes::from((*bytes).clone()),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
pub struct InjectMessageRequest {
    pub user_id: String,
    #[serde(default)]
    pub content: String,
    pub filename: Option<String>,
    pub bytes_base64: Option<String>,
    pub content_type: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct InjectInteractionRequest {
    pub kind: String,
    pub user_id: String,
    pub guild_id: Option<String>,
    pub channel_id: Option<String>,
    pub name: Option<String>,
    #[serde(default)]
    pub options: BTreeMap<String, Value>,
    pub custom_id: Option<String>,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    /// The message that carries the component. When it is missing, the
    /// newest bot message with a matching custom id is used.
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub attachment_size_limit: Option<u64>,
}

async fn control_message(
    State(shared): State<Arc<SimShared>>,
    Json(request): Json<InjectMessageRequest>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(inject_message(&shared, request)?))
}

async fn control_messages(
    State(shared): State<Arc<SimShared>>,
    Query(query): Query<MessageQueryByUser>,
) -> Json<Value> {
    Json(Value::Array(messages_for(
        &shared,
        query.user_id.as_deref(),
    )))
}

#[derive(Deserialize)]
struct MessageQueryByUser {
    user_id: Option<String>,
}

async fn control_interaction(
    State(shared): State<Arc<SimShared>>,
    Json(request): Json<InjectInteractionRequest>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(inject_interaction(&shared, request)?))
}

async fn control_reset(State(shared): State<Arc<SimShared>>) -> Json<Value> {
    reset(&shared);
    Json(json!({ "ok": true }))
}

async fn control_state(State(shared): State<Arc<SimShared>>) -> Json<Value> {
    let state = shared.state();
    Json(json!({
        "channels": state.channels.len(),
        "messages": state.messages.values().map(Vec::len).sum::<usize>(),
        "commands": state.commands.len(),
        "ready": shared.ready.load(std::sync::atomic::Ordering::SeqCst),
        "commands_registered": shared
            .commands_registered
            .load(std::sync::atomic::Ordering::SeqCst),
    }))
}

async fn control_ready(State(shared): State<Arc<SimShared>>) -> Json<Value> {
    Json(json!({
        "ready": shared.ready.load(std::sync::atomic::Ordering::SeqCst),
        "commands_registered": shared
            .commands_registered
            .load(std::sync::atomic::Ordering::SeqCst),
    }))
}

pub(crate) fn ensure_dm_channel(
    shared: &Arc<SimShared>,
    user_id: &str,
) -> Result<SimChannel, ApiError> {
    {
        let state = shared.state();
        if !state.users.contains_key(user_id) {
            return Err(ApiError::unknown_user());
        }
        if let Some(channel) = state.dm_channel_for(user_id) {
            return Ok(channel.clone());
        }
    }
    let mut state = shared.state_mut();
    let id = shared.new_id();
    let channel = SimChannel {
        id: id.clone(),
        name: String::new(),
        kind: 1,
        guild_id: None,
        parent_id: None,
        recipients: vec![user_id.to_string()],
        thread_members: Vec::new(),
    };
    state.channels.insert(id.clone(), channel.clone());
    state.dm_by_user.insert(user_id.to_string(), id);
    Ok(channel)
}

fn store_message(
    shared: &Arc<SimShared>,
    channel_id: &str,
    author_id: &str,
    content: String,
    files: Vec<(Option<String>, String, Vec<u8>)>,
) -> Result<SimMessage, ApiError> {
    let mut state = shared.state_mut();
    if !state.channels.contains_key(channel_id) {
        return Err(ApiError::unknown_channel());
    }
    let id = shared.new_id();
    let mut attachments = Vec::new();
    for (content_type, filename, bytes) in files {
        let attachment_id = shared.new_id();
        let size = bytes.len() as u64;
        state
            .attachment_bytes
            .insert(attachment_id.clone(), Arc::new(bytes));
        attachments.push(SimAttachment {
            id: attachment_id,
            filename,
            content_type,
            size,
        });
    }
    let message = SimMessage {
        id: id.clone(),
        channel_id: channel_id.to_string(),
        author_id: author_id.to_string(),
        content,
        attachments,
        timestamp: MESSAGE_EPOCH,
        components: Vec::new(),
    };
    state
        .messages
        .entry(channel_id.to_string())
        .or_default()
        .push(message.clone());
    Ok(message)
}

/// Inject a direct message from a participant and dispatch `MESSAGE_CREATE`.
pub fn inject_message(
    shared: &Arc<SimShared>,
    request: InjectMessageRequest,
) -> Result<Value, ApiError> {
    let channel = ensure_dm_channel(shared, &request.user_id)?;
    let files = match (&request.filename, &request.bytes_base64) {
        (Some(filename), Some(bytes)) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(bytes)
                .map_err(|error| ApiError::bad_request(error.to_string()))?;
            vec![(request.content_type.clone(), filename.clone(), bytes)]
        }
        _ => Vec::new(),
    };
    let message = store_message(
        shared,
        &channel.id,
        &request.user_id,
        request.content,
        files,
    )?;
    let payload = {
        let state = shared.state();
        payload::message_create_event(&message, &state, &shared.base_url)
    };
    shared.dispatch("MESSAGE_CREATE", payload);
    Ok(json!({ "message_id": message.id, "channel_id": channel.id }))
}

/// Inject an interaction from a participant and dispatch `INTERACTION_CREATE`.
pub fn inject_interaction(
    shared: &Arc<SimShared>,
    request: InjectInteractionRequest,
) -> Result<Value, ApiError> {
    let channel_id = match request.channel_id.clone() {
        Some(channel) => channel,
        None => {
            let channel = ensure_dm_channel(shared, &request.user_id)?;
            channel.id
        }
    };
    let interaction = match request.kind.as_str() {
        "command" => SimInteraction::Command {
            name: request
                .name
                .clone()
                .ok_or_else(|| ApiError::bad_request("the command name is missing"))?,
            options: request
                .options
                .iter()
                .map(|(name, value)| SimOption {
                    name: name.clone(),
                    value: value.clone(),
                })
                .collect(),
        },
        "button" => SimInteraction::Button {
            custom_id: request
                .custom_id
                .clone()
                .ok_or_else(|| ApiError::bad_request("the custom id is missing"))?,
        },
        "select" => SimInteraction::Select {
            custom_id: request
                .custom_id
                .clone()
                .ok_or_else(|| ApiError::bad_request("the custom id is missing"))?,
            values: request.values.clone(),
        },
        "modal" => SimInteraction::Modal {
            custom_id: request
                .custom_id
                .clone()
                .ok_or_else(|| ApiError::bad_request("the custom id is missing"))?,
            fields: request
                .fields
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        },
        other => return Err(ApiError::bad_request(format!("unknown kind: {other}"))),
    };
    let kind = match request.kind.as_str() {
        "command" => 2,
        "button" | "select" => 3,
        _ => 5,
    };
    let id = shared.new_id();
    let guild_id = request.guild_id.as_deref();
    let application_id = shared.config.application_id.clone();
    let _message_id = match request.kind.as_str() {
        "button" | "select" => {
            let chosen = request.message_id.clone().or_else(|| {
                let state = shared.state();
                let custom_id = request.custom_id.as_deref()?;
                state
                    .messages
                    .get(&channel_id)
                    .and_then(|messages| {
                        messages.iter().rev().find(|message| {
                            message.components.iter().any(|row| {
                                row.get("components").and_then(Value::as_array).is_some_and(
                                    |components| {
                                        components.iter().any(|component| {
                                            component.get("custom_id").and_then(Value::as_str)
                                                == Some(custom_id)
                                        })
                                    },
                                )
                            })
                        })
                    })
                    .map(|message| message.id.clone())
            });
            if let Some(message_id) = &chosen {
                shared
                    .state_mut()
                    .interaction_messages
                    .insert(id.clone(), (channel_id.clone(), message_id.clone()));
            }
            chosen
        }
        _ => None,
    };
    let attachment_size_limit = request.attachment_size_limit.unwrap_or(25 * 1024 * 1024);
    let payload = {
        let state = shared.state();
        payload::interaction_json(
            &payload::InteractionContext {
                id: &id,
                kind,
                user_id: &request.user_id,
                guild_id,
                channel_id: &channel_id,
                application_id: &application_id,
                attachment_size_limit,
            },
            &state,
            &interaction,
        )
    };
    shared.dispatch("INTERACTION_CREATE", payload);
    Ok(json!({ "interaction_id": id, "channel_id": channel_id }))
}

/// Return the messages in the DM channel for a user, oldest first.
pub fn messages_for(shared: &Arc<SimShared>, user_id: Option<&str>) -> Vec<Value> {
    let state = shared.state();
    let channel_ids = match user_id {
        Some(user) => state
            .dm_channel_for(user)
            .map(|channel| vec![channel.id.clone()]),
        None => Some(state.messages.keys().cloned().collect()),
    };
    let Some(channel_ids) = channel_ids else {
        return Vec::new();
    };
    channel_ids
        .iter()
        .filter_map(|channel_id| state.messages.get(channel_id))
        .flatten()
        .map(|message| payload::message_json(message, &state, &shared.base_url))
        .collect()
}

pub fn reset(shared: &Arc<SimShared>) {
    let mut state = shared.state_mut();
    state.messages.clear();
    state.attachment_bytes.clear();
    state.interaction_replies.clear();
    state.interaction_messages.clear();
}

pub fn command_count(shared: &Arc<SimShared>) -> usize {
    shared.state().commands.len()
}

pub fn channel_for(shared: &Arc<SimShared>, name: &str) -> Option<String> {
    shared
        .state()
        .channels
        .values()
        .find(|channel| channel.name == name && channel.guild_id.is_some())
        .map(|channel| channel.id.clone())
}

pub fn participant_id(name: &str) -> Option<&'static str> {
    PARTICIPANTS
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, id)| *id)
}

pub fn default_guild_id() -> &'static str {
    GUILD_ID
}
