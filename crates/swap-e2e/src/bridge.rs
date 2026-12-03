//! The browser E2E bridge.
//!
//! The bridge serves the built React UI and a JSON form of the host commands.
//! It runs the same engine, database, files, clock, and Discord simulator as
//! the headless journeys. The browser injects a small `invoke` shim, so the UI
//! code runs unchanged.

#![cfg(feature = "bridge")]

use std::fs;
use std::io::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use monsquaz_swap_lib::e2e_api::{E2eDefaults, E2eHost, mission_control_json};
use serde::Deserialize;
use serde_json::{Value, json};
use swap_discord::{SetupDirectory, TwilightSetup, invite_url};
use tower_http::services::{ServeDir, ServeFile};

use crate::app::HeadlessApp;
use crate::fixtures::{invalid_module, mod_track, pack_zip};

struct Bridge {
    app: HeadlessApp,
    host: Mutex<E2eHost>,
}

#[derive(Deserialize)]
struct InvokeRequest {
    command: String,
    #[serde(default)]
    args: Value,
}

pub async fn run() -> Result<(), String> {
    let ui_dir = std::env::var("MSW_E2E_UI_DIR").unwrap_or_else(|_| "ui/dist".to_string());
    let port = std::env::var("MSW_E2E_PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(4180);
    if !PathBuf::from(&ui_dir).join("index.html").is_file() {
        return Err(format!(
            "{ui_dir}/index.html is missing. Run pnpm --dir ui build first."
        ));
    }
    let app = HeadlessApp::start().await?;
    // The bridge is a single-run test process. The host commands read these
    // two variables on every call. No other thread reads them.
    // D-082: this process-wide environment write is the crate's only
    // unsafe block; the allow stays here instead of the whole crate.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("MSW_E2E", "1");
        std::env::set_var("MSW_E2E_CLOCK", app.workspace.clock());
    }
    let defaults = E2eDefaults {
        guild_id: app.sim.guild_id().to_string(),
        guild_name: "Monsquaz Swap Test Guild".to_string(),
        announcement_id: app.sim.announcements_channel().to_string(),
        announcement_name: "announcements".to_string(),
        reveal_id: app.sim.reveal_channel().to_string(),
        reveal_name: "reveal".to_string(),
        bot_identity: "Monsquaz Test Bot".to_string(),
        bot_owner_id: "910000000000000001".to_string(),
        bot_owner_name: "Mira".to_string(),
    };
    let mut host = E2eHost::new(app.workspace.root().to_path_buf(), defaults);
    // The browser reads the bot state through host_bot_status. The bridge runs
    // the gateway, so it reports the same health that Mission control sees.
    host.set_gateway(app.gateway_health());
    let state = Arc::new(Bridge {
        app,
        host: Mutex::new(host),
    });

    let api = Router::new()
        .route("/invoke", post(invoke))
        .route("/control/participant", post(control_participant))
        .route("/control/pack", post(control_pack))
        .route("/control/clock", post(control_clock))
        .route("/control/messages", get(control_messages))
        .route("/control/dm", get(control_dm_read).post(control_dm_block))
        .route("/control/scenario", post(control_scenario))
        .route("/control/interaction", post(control_interaction))
        .route("/control/assignment", get(control_assignment))
        .route("/control/state", get(control_state))
        .route("/control/ready", get(control_ready))
        .route("/control/fallback", get(control_fallback))
        .route("/control/upload", post(control_upload))
        .route("/control/gateway", post(control_gateway))
        .route(
            "/control/writer",
            get(control_writer_status).post(control_writer),
        )
        .route("/control/backup", post(control_backup))
        .with_state(state.clone());
    let router = Router::new().nest("/api", api).fallback_service(
        ServeDir::new(&ui_dir)
            .not_found_service(ServeFile::new(PathBuf::from(&ui_dir).join("index.html"))),
    );
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|error| error.to_string())?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    println!("BRIDGE_URL=http://{address}");
    let _ = std::io::stdout().flush();
    axum::serve(listener, router)
        .await
        .map_err(|error| error.to_string())
}

async fn invoke(State(bridge): State<Arc<Bridge>>, Json(request): Json<InvokeRequest>) -> Response {
    let owner_id = {
        let host = bridge
            .host
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        host.bot_owner_id().to_string()
    };
    if let Some(result) = bot_command(&bridge.app, &owner_id, &request.command, &request.args).await
    {
        return reply(result);
    }
    let db = bridge
        .app
        .db
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut host = bridge
        .host
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // The headless app runs the bot itself and has no backup folder: the
    // writer is this computer, so no lock blocks the browser journeys.
    if request.command == "host_backup_status" {
        let now = bridge.app.now();
        return reply(Ok(json!({
            "folderName": null,
            "folderError": null,
            "lastFailure": null,
            "checkedAt": now,
            "keepTransition": swap_db::backup::DEFAULT_KEEP_TRANSITION,
            "keepDaily": swap_db::backup::DEFAULT_KEEP_DAILY,
            "backups": [],
            "writer": { "state": "own", "heartbeatAt": now, "lostLockAt": null },
        })));
    }
    if request.command == "host_mission_control" {
        return reply(mission_control_json(
            &db,
            host.settings(),
            bridge.app.gateway_health(),
            host.audio(),
        ));
    }
    // The pill reads the same gateway as mission control (MSW-236). The host
    // command has no gateway field, so the bridge reports it here.
    if request.command == "host_bot_status" {
        let status = host.dispatch(&db, &request.command, &request.args);
        return reply(status.map(|mut status| {
            if let Some(health) = bridge.app.gateway_health() {
                status["gateway"] = json!({
                    "state": health.state.as_str(),
                    "attempt": health.attempt,
                    "lastError": health.last_error,
                    "connectedAt": health.connected_at,
                    "handlerErrors": health.handler_errors,
                });
            }
            status
        }));
    }
    reply(host.dispatch(&db, &request.command, &request.args))
}

async fn bot_command(
    app: &HeadlessApp,
    owner_id: &str,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    let setup = TwilightSetup::with_proxy(app.sim.http_host());
    match command {
        "host_bot_validate" => {
            let token = args.get("token").and_then(Value::as_str)?.to_string();
            Some(match setup.validate_token(&token).await {
                Ok(identity) => Ok(json!({
                    "botId": identity.id,
                    "identity": identity.username,
                    "inviteUrl": invite_url(app.sim.application_id(), swap_discord::RECOMMENDED_PERMISSIONS),
                    // The simulator grants the member list to the test bot.
                    "membersIntent": true,
                })),
                Err(error) => Err(error.to_string()),
            })
        }
        "host_bot_guilds" => {
            let token = command_token(app, args);
            Some(match setup.guilds(&token).await {
                Ok(guilds) => Ok(Value::Array(
                    guilds
                        .into_iter()
                        .map(|guild| json!({ "id": guild.id, "name": guild.name }))
                        .collect(),
                )),
                Err(error) => Err(error.to_string()),
            })
        }
        "host_bot_channels" => {
            let token = command_token(app, args);
            let guild_id = args.get("guildId").and_then(Value::as_str)?.to_string();
            Some(match setup.channels(&token, &guild_id).await {
                Ok(channels) => Ok(Value::Array(
                    channels
                        .into_iter()
                        .map(|channel| json!({ "id": channel.id, "name": channel.name }))
                        .collect(),
                )),
                Err(error) => Err(error.to_string()),
            })
        }
        "host_bot_members" => {
            let token = bridge_token(app);
            Some(match setup.members(&token, app.sim.guild_id()).await {
                Ok(members) => Ok(Value::Array(
                    members
                        .into_iter()
                        .map(|member| json!({ "id": member.id, "name": member.name }))
                        .collect(),
                )),
                Err(error) => Err(error.to_string()),
            })
        }
        // The same lookup as the real command: a server member first, then
        // the global profile for a person who is not in the server.
        "host_bot_member" => {
            let account = args.get("account").and_then(Value::as_str).unwrap_or("");
            let Some(user_id) = swap_engine::blocks::parse_discord_user(account) else {
                return Some(Err(
                    "That is not a Discord user id, mention, or profile link.".to_string(),
                ));
            };
            let token = bridge_token(app);
            let person = |member: swap_discord::MemberSummary, pending: bool| {
                json!({
                    "id": member.id,
                    "name": member.name,
                    "username": member.username,
                    "bot": member.bot,
                    "pending": pending,
                })
            };
            Some(
                match setup.member(&token, app.sim.guild_id(), &user_id).await {
                    Ok(member) => {
                        let pending = member.pending;
                        Ok(json!({ "person": person(member, pending), "isMember": true }))
                    }
                    Err(swap_discord::SetupError::UnknownMember) => setup
                        .user(&token, &user_id)
                        .await
                        .map(|user| json!({ "person": person(user, false), "isMember": false }))
                        .map_err(|error| error.to_string()),
                    Err(error) => Err(error.to_string()),
                },
            )
        }
        "host_bot_test_dm" => {
            // The owner is the default recipient, as in the real command.
            let user_id = args
                .get("userId")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| owner_id.to_string());
            let token = bridge_token(app);
            Some(
                setup
                    .send_test_dm(&token, &user_id)
                    .await
                    .map(|id| json!({ "messageId": id, "recipient": "" }))
                    .map_err(|error| error.to_string()),
            )
        }
        _ => None,
    }
}

fn bridge_token(app: &HeadlessApp) -> String {
    app.sim.token().to_string()
}

/// The UI leaves the token empty when the saved connection already holds it.
fn command_token(app: &HeadlessApp, args: &Value) -> String {
    args.get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| bridge_token(app))
}

fn reply(result: Result<Value, String>) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(json!({ "value": value }))).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

fn value_of<T: serde::Serialize>(result: Result<T, String>) -> Result<Value, String> {
    result.and_then(|value| serde_json::to_value(value).map_err(|error| error.to_string()))
}

#[derive(Deserialize)]
struct ParticipantRequest {
    action: String,
    user: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    file_name: Option<String>,
}

async fn control_participant(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<ParticipantRequest>,
) -> Response {
    let user = match bridge.app.sim.participant(&request.user) {
        Some(user) => user,
        None => {
            return reply(Err(format!(
                "the simulator has no participant {}",
                request.user
            )));
        }
    };
    let result = match request.action.as_str() {
        "join" => bridge.app.join(user),
        "seed" => bridge.app.send_file(
            user,
            &format!("{user}-seed.mod"),
            &mod_track(
                &request.title.unwrap_or_else(|| format!("Seed for {user}")),
                0,
                0,
            ),
            "my seed",
        ),
        "claim" => bridge.app.claim(user),
        "submit" => bridge.app.send_file(
            user,
            &request
                .file_name
                .unwrap_or_else(|| format!("{user}-edit.mod")),
            &mod_track("An edit", 4, 0),
            "my edit",
        ),
        "skip" => bridge.app.skip(user),
        "pause" => bridge
            .app
            .sim
            .command(user, "pause", Default::default())
            .map(|_| ()),
        "resume" => bridge
            .app
            .sim
            .command(user, "resume", Default::default())
            .map(|_| ()),
        other => return reply(Err(format!("unknown participant action: {other}"))),
    };
    match result {
        Ok(()) => {
            let _ = bridge.app.drain().await;
            reply(Ok(json!({ "ok": true })))
        }
        Err(error) => reply(Err(error)),
    }
}

#[derive(Deserialize)]
struct ClockRequest {
    seconds: i64,
}

async fn control_clock(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<ClockRequest>,
) -> Response {
    let now = bridge.app.advance(request.seconds);
    reply(Ok(json!({ "clock": now })))
}

async fn control_pack(State(bridge): State<Arc<Bridge>>) -> Response {
    let first = mod_track("Pack one", 0, 0);
    let second = mod_track("Pack two", 4, 0);
    let bytes = pack_zip(&[("01-pack.mod", &first), ("02-pack.mod", &second)]);
    let path = bridge.app.workspace.root().join("pack.zip");
    match fs::write(&path, bytes) {
        Ok(()) => reply(Ok(json!({ "path": path }))),
        Err(error) => reply(Err(error.to_string())),
    }
}

#[derive(Deserialize)]
struct MessageQuery {
    user: String,
}

async fn control_messages(
    State(bridge): State<Arc<Bridge>>,
    Query(query): Query<MessageQuery>,
) -> Response {
    let Some(user) = bridge.app.sim.participant(&query.user) else {
        return reply(Err("unknown participant".to_string()));
    };
    reply(Ok(Value::Array(
        bridge
            .app
            .sim
            .bot_messages_for(user)
            .into_iter()
            .map(Value::String)
            .collect(),
    )))
}

#[derive(Deserialize)]
struct UserQuery {
    user: String,
}

/// One bot DM with its text and the component custom ids, for a playtest
/// that reads the copy and presses what the bot showed.
async fn control_dm_read(
    State(bridge): State<Arc<Bridge>>,
    Query(query): Query<UserQuery>,
) -> Response {
    let Some(user) = bridge.app.sim.participant(&query.user) else {
        return reply(Err("unknown participant".to_string()));
    };
    let messages: Vec<Value> = bridge
        .app
        .sim
        .messages_for(user)
        .into_iter()
        .filter(|message| {
            message
                .get("author")
                .and_then(|author| author.get("id"))
                .and_then(Value::as_str)
                == Some(bridge.app.sim.bot_user_id())
        })
        .map(|message| {
            let mut buttons = Vec::new();
            let mut selects = Vec::new();
            for row in message
                .get("components")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                for component in row
                    .get("components")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let custom_id = component
                        .get("custom_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    match component.get("type").and_then(Value::as_u64) {
                        Some(2) => buttons.push(json!({
                            "customId": custom_id,
                            "label": component.get("label").and_then(Value::as_str).unwrap_or_default(),
                        })),
                        Some(3) => selects.push(json!({
                            "customId": custom_id,
                            "options": component.get("options").cloned().unwrap_or(Value::Array(Vec::new())),
                        })),
                        _ => {}
                    }
                }
            }
            json!({
                "content": message.get("content").and_then(Value::as_str).unwrap_or_default(),
                "buttons": buttons,
                "selects": selects,
            })
        })
        .collect();
    reply(Ok(Value::Array(messages)))
}

#[derive(Deserialize)]
struct DmBlockRequest {
    user: String,
    #[serde(default = "default_blocked")]
    blocked: bool,
}

fn default_blocked() -> bool {
    true
}

/// Block or allow the bot's direct messages to one participant. The blocked
/// DM answers 50007, so the delivery worker uses the private-thread fallback.
async fn control_dm_block(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<DmBlockRequest>,
) -> Response {
    let Some(user) = bridge.app.sim.participant(&request.user) else {
        return reply(Err(format!(
            "the simulator has no participant {}",
            request.user
        )));
    };
    bridge.app.sim.block_dm(user, request.blocked);
    reply(Ok(json!({ "user": user, "blocked": request.blocked })))
}

/// The private threads that a participant can read, with the bot's posts.
async fn control_fallback(
    State(bridge): State<Arc<Bridge>>,
    Query(query): Query<UserQuery>,
) -> Response {
    let Some(user) = bridge.app.sim.participant(&query.user) else {
        return reply(Err("unknown participant".to_string()));
    };
    reply(Ok(json!(bridge.app.sim.fallback_threads_for(user))))
}

#[derive(Deserialize)]
struct ScenarioRequest {
    step: String,
}

/// Build and start the event for a participant playtest. The step is
/// `create` or `start`, so the spec can seed people between them.
async fn control_scenario(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<ScenarioRequest>,
) -> Response {
    if request.step == "create" {
        // The UI normally runs the startup sequence after the host saves the
        // bot; a playtest has no UI, so run it here.
        bridge.app.service.startup_recovery().await;
    }
    let result = match request.step.as_str() {
        "create" => (|| -> Result<Value, String> {
            let event_id = bridge.app.create_event("Participant components")?;
            let pack = pack_zip(&[("01-pack.mod", &mod_track("Pack one", 0, 0))]);
            bridge.app.upload_pack(&event_id, "pack.zip", &pack)?;
            bridge
                .app
                .open_seed_round(&event_id, bridge.app.now() + 3_600)?;
            Ok(json!({ "eventId": event_id }))
        })(),
        "start" => (|| -> Result<Value, String> {
            let event_id = swap_db::MetaRepo::get(
                bridge
                    .app
                    .db
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .conn(),
                "host.current_event",
            )
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "there is no event".to_string())?;
            bridge.app.lock_roster(&event_id)?;
            bridge.app.generate_schedule(&event_id)?;
            bridge.app.start_event(&event_id)?;
            bridge.app.open_round(&event_id, 0)?;
            Ok(json!({ "eventId": event_id }))
        })(),
        other => return reply(Err(format!("unknown scenario step: {other}"))),
    };
    match result {
        Ok(value) => {
            let _ = bridge.app.drain().await;
            reply(Ok(value))
        }
        Err(error) => reply(Err(error)),
    }
}

#[derive(Deserialize)]
struct InteractionRequest {
    kind: String,
    user: String,
    #[serde(default)]
    custom_id: Option<String>,
    #[serde(default)]
    values: Vec<String>,
    #[serde(default)]
    fields: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    name: Option<String>,
}

async fn control_interaction(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<InteractionRequest>,
) -> Response {
    let Some(user) = bridge.app.sim.participant(&request.user) else {
        return reply(Err(format!(
            "the simulator has no participant {}",
            request.user
        )));
    };
    let result = match request.kind.as_str() {
        "command" => bridge.app.sim.command(
            user,
            request.name.as_deref().unwrap_or("status"),
            Default::default(),
        ),
        "select" => {
            let Some(custom_id) = request.custom_id.as_deref() else {
                return reply(Err("the custom id is missing".to_string()));
            };
            let value = request.values.first().map(String::as_str).unwrap_or("");
            bridge.app.sim.select(user, custom_id, value)
        }
        "modal" => {
            let Some(custom_id) = request.custom_id.as_deref() else {
                return reply(Err("the custom id is missing".to_string()));
            };
            bridge
                .app
                .sim
                .modal(user, custom_id, request.fields.clone())
        }
        "button" => {
            let Some(custom_id) = request.custom_id.as_deref() else {
                return reply(Err("the custom id is missing".to_string()));
            };
            bridge.app.sim.click(user, custom_id)
        }
        other => return reply(Err(format!("unknown interaction kind: {other}"))),
    };
    match result {
        Ok(value) => {
            let _ = bridge.app.drain().await;
            reply(Ok(value))
        }
        Err(error) => reply(Err(error)),
    }
}

async fn control_assignment(
    State(bridge): State<Arc<Bridge>>,
    Query(query): Query<UserQuery>,
) -> Response {
    let db = bridge
        .app
        .db
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(event_id) = swap_db::MetaRepo::get(db.conn(), "host.current_event")
        .ok()
        .flatten()
    else {
        return reply(Err("there is no event".to_string()));
    };
    let Some(user) = bridge.app.sim.participant(&query.user) else {
        return reply(Err("unknown participant".to_string()));
    };
    let assignment = swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event_id, user)
        .map_err(|error| error.to_string());
    reply(assignment.map(|assignment| {
        json!({
            "trackCode": assignment.as_ref().map(|value| value.track_code.clone()),
            "round": assignment.as_ref().map(|value| value.round),
            "status": assignment.as_ref().map(|value| format!("{:?}", value.status)),
        })
    }))
}

async fn control_state(State(bridge): State<Arc<Bridge>>) -> Response {
    let db = bridge
        .app
        .db
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let event_id = swap_db::MetaRepo::get(db.conn(), "host.current_event")
        .ok()
        .flatten();
    let event = event_id
        .as_deref()
        .and_then(|id| swap_db::EventRepo::get(db.conn(), id).ok().flatten())
        .map(|event| {
            json!({
                "eventId": event.id,
                "name": event.name,
                "state": format!("{:?}", event.state),
            })
        });
    let participants = event_id
        .as_deref()
        .and_then(|id| swap_db::ParticipantRepo::list_for_event(db.conn(), id).ok())
        .map(|participants| participants.len())
        .unwrap_or(0);
    let tracks = event_id
        .as_deref()
        .and_then(|id| swap_db::TrackRepo::list_for_event(db.conn(), id).ok())
        .map(|tracks| tracks.len())
        .unwrap_or(0);
    reply(Ok(json!({
        "event": event,
        "participants": participants,
        "tracks": tracks,
        "clock": bridge.app.now(),
        "sim": {
            "ready": bridge.app.sim.is_ready(),
            "commands": bridge.app.sim.commands_registered(),
        },
    })))
}

async fn control_ready(State(bridge): State<Arc<Bridge>>) -> Response {
    reply(Ok(json!({
        "ok": true,
        "token": bridge.app.sim.token(),
    })))
}

#[derive(Deserialize)]
struct UploadRequest {
    user: String,
    /// `oversize` or `wrong_content`.
    kind: String,
}

/// Send a file that the event must refuse, so the refusal runs end to end.
async fn control_upload(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<UploadRequest>,
) -> Response {
    let Some(user) = bridge.app.sim.participant(&request.user) else {
        return reply(Err(format!(
            "the simulator has no participant {}",
            request.user
        )));
    };
    let (filename, bytes) = match request.kind.as_str() {
        "oversize" => (
            "too-large.mod".to_string(),
            vec![0u8; swap_files::DEFAULT_MAX_SIZE as usize + 1],
        ),
        "wrong_content" => ("not-a-module.mod".to_string(), invalid_module()),
        other => return reply(Err(format!("unknown upload kind: {other}"))),
    };
    match bridge.app.send_file(user, &filename, &bytes, "my edit") {
        Ok(()) => {
            let _ = bridge.app.drain().await;
            reply(Ok(json!({ "ok": true, "bytes": bytes.len() })))
        }
        Err(error) => reply(Err(error)),
    }
}

#[derive(Deserialize)]
struct GatewayRequest {
    online: bool,
}

/// Force the gateway offline, or let it connect again and restart the bot as
/// Reconnect bot does.
async fn control_gateway(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<GatewayRequest>,
) -> Response {
    bridge.app.sim.set_offline(!request.online);
    if request.online {
        if let Err(error) = bridge.app.reconnect_gateway().await {
            return reply(Err(error));
        }
        // The supervisor publishes "online" after the new socket is ready, so
        // the caller's next reload must not read a stale "stopped".
        for _ in 0..200 {
            if bridge
                .app
                .gateway_health()
                .is_some_and(|health| health.state.as_str() == "online")
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    } else {
        // The socket closes after the simulator refuses it; wait for the
        // supervisor to leave "online" before the caller reloads.
        for _ in 0..200 {
            if bridge
                .app
                .gateway_health()
                .is_none_or(|health| health.state.as_str() != "online")
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
    {
        let mut host = bridge
            .host
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        host.set_gateway(bridge.app.gateway_health());
    }
    reply(Ok(json!({
        "online": !bridge.app.sim.is_offline(),
        "health": bridge.app.gateway_health().map(|health| json!({
            "state": health.state.as_str(),
            "attempt": health.attempt,
            "lastError": health.last_error,
            "connectedAt": health.connected_at,
            "lastEventAt": health.last_event_at,
            "handlerErrors": health.handler_errors,
        })),
    })))
}

/// The single-writer state: the database copy, the backup folder copy, and the
/// last Discord lease the app read.
async fn control_writer_status(State(bridge): State<Arc<Bridge>>) -> Response {
    reply(value_of(bridge.app.writer_status()))
}

#[derive(Deserialize)]
struct WriterRequest {
    /// `hold` makes a second computer the writer; `takeover` takes it back.
    action: String,
    #[serde(default)]
    machine: Option<String>,
}

async fn control_writer(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<WriterRequest>,
) -> Response {
    match request.action.as_str() {
        "hold" => reply(value_of(bridge.app.hold_writer_lock(
            request.machine.as_deref().unwrap_or("second-computer"),
        ))),
        "takeover" => reply(value_of(bridge.app.take_over_writer())),
        other => reply(Err(format!("unknown writer action: {other}"))),
    }
}

#[derive(Deserialize)]
struct BackupRequest {
    /// `create` writes a manual backup; `restore` applies one by id.
    action: String,
    #[serde(default)]
    id: Option<String>,
}

async fn control_backup(
    State(bridge): State<Arc<Bridge>>,
    Json(request): Json<BackupRequest>,
) -> Response {
    match request.action.as_str() {
        "create" => reply(bridge.app.backup().map(|id| json!({ "id": id }))),
        "restore" => {
            let Some(id) = request.id else {
                return reply(Err("the backup id is missing".to_string()));
            };
            bridge.app.stop_gateway().await;
            {
                let mut host = bridge
                    .host
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                host.set_gateway(bridge.app.gateway_health());
            }
            reply(bridge.app.restore(&id).await.map(|()| json!({ "id": id })))
        }
        other => reply(Err(format!("unknown backup action: {other}"))),
    }
}
