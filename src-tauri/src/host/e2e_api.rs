//! A JSON command surface for the browser E2E bridge.
//!
//! This module is test-only and compile-gated. It reuses the host helpers so
//! the browser journey runs the same code as the Tauri commands.

#![allow(dead_code)]
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use swap_db::{AssignmentRepo, Db};
use swap_engine::{
    EngineError, RemoveReason, accept_late_seed, add_availability, add_track_comment,
    assign_fill_in, edit_plan_assignment, extend_seed_deadline, fill_in_review, keepsakes,
    link_accounts, move_round_deadline, open_round, open_seed_round, pass_fill_in_unchanged,
    pause_event, pending_late_seeds, plan_edit_candidates, redact_track_comment, reject_late_seed,
    remove_availability, remove_event, reopen_seed_round, resume_event, reveal_with_channel,
    reveal_zip, runbook_zip, set_track_title, unlink_accounts, upload_pack,
};

use super::*;

/// The fixed values that the local Discord simulator provides.
#[derive(Debug, Clone)]
pub struct E2eDefaults {
    pub guild_id: String,
    pub guild_name: String,
    pub announcement_id: String,
    pub announcement_name: String,
    pub reveal_id: String,
    pub reveal_name: String,
    pub bot_identity: String,
    pub bot_owner_id: String,
    pub bot_owner_name: String,
}

/// Host settings and the JSON dispatcher for one bridge process.
pub struct E2eHost {
    data_dir: PathBuf,
    settings: SettingsDto,
    defaults: E2eDefaults,
    gateway: Option<swap_discord::GatewayHealth>,
    audio: crate::audio::AudioStatusDto,
}

/// The server and channel names that the browser setup sends.
#[derive(Debug, Clone)]
pub struct BotMapping<'a> {
    pub guild_id: &'a str,
    pub guild_name: &'a str,
    pub announcement_id: &'a str,
    pub announcement_name: &'a str,
    pub reveal_id: &'a str,
    pub reveal_name: &'a str,
}

impl E2eHost {
    pub fn new(data_dir: PathBuf, defaults: E2eDefaults) -> Self {
        let settings = fs::read_to_string(data_dir.join("settings.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_else(|| SettingsDto {
                token_storage: "session".to_string(),
                ..SettingsDto::default()
            });
        Self {
            data_dir,
            settings,
            defaults,
            gateway: None,
            audio: crate::audio::AudioSupport::discover().status(),
        }
    }

    pub fn audio(&self) -> crate::audio::AudioStatusDto {
        self.audio.clone()
    }

    /// Use a fixed audio state. The fixture generator sets one so the
    /// committed demo data does not depend on the build machine (D-091).
    pub fn set_audio(&mut self, audio: crate::audio::AudioStatusDto) {
        self.audio = audio;
    }

    /// Report this gateway health in mission control. The UI fixture
    /// generator uses it; the browser bridge leaves it unset.
    pub fn set_gateway(&mut self, gateway: Option<swap_discord::GatewayHealth>) {
        self.gateway = gateway;
    }

    pub fn defaults(&self) -> &E2eDefaults {
        &self.defaults
    }

    pub fn settings(&self) -> &SettingsDto {
        &self.settings
    }

    /// The default test message recipient. Empty when the owner is unknown.
    pub fn bot_owner_id(&self) -> &str {
        &self.settings.bot_owner_id
    }

    /// The preview secret lives in the same data directory as the database.
    /// The bridge has no `AppHandle`, so it loads the secret from the path.
    fn preview_secret(&self) -> Result<[u8; 32], String> {
        crate::preview::secret_in(&self.data_dir)
    }

    pub fn settings_value(&self) -> Result<Value, String> {
        serde_json::to_value(&self.settings).map_err(|error| error.to_string())
    }

    pub fn configure_bot(
        &mut self,
        mapping: BotMapping<'_>,
        session_only: bool,
    ) -> Result<(), String> {
        self.settings.bot_configured = true;
        self.settings.bot_identity = self.defaults.bot_identity.clone();
        self.settings.bot_owner_id = self.defaults.bot_owner_id.clone();
        self.settings.bot_owner_name = self.defaults.bot_owner_name.clone();
        self.settings.bot_members_intent = true;
        self.settings.token_storage = if session_only {
            "session".to_string()
        } else {
            "keychain".to_string()
        };
        self.settings.guild_id = mapping.guild_id.to_string();
        self.settings.guild_name = mapping.guild_name.to_string();
        self.settings.announcement_channel_id = mapping.announcement_id.to_string();
        self.settings.announcement_channel_name = mapping.announcement_name.to_string();
        self.settings.reveal_channel_id = mapping.reveal_id.to_string();
        self.settings.reveal_channel_name = mapping.reveal_name.to_string();
        self.persist()
    }

    pub fn clear_bot(&mut self) -> Result<(), String> {
        self.settings.bot_configured = false;
        self.settings.bot_identity.clear();
        self.settings.bot_owner_id.clear();
        self.settings.bot_owner_name.clear();
        self.settings.bot_members_intent = false;
        self.settings.token_storage = "none".to_string();
        self.settings.guild_id.clear();
        self.settings.guild_name.clear();
        self.settings.announcement_channel_id.clear();
        self.settings.announcement_channel_name.clear();
        self.settings.reveal_channel_id.clear();
        self.settings.reveal_channel_name.clear();
        self.persist()
    }

    fn persist(&self) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|error| error.to_string())?;
        let text =
            serde_json::to_string_pretty(&self.settings).map_err(|error| error.to_string())?;
        fs::write(self.data_dir.join("settings.json"), text).map_err(|error| error.to_string())
    }

    /// The browser calls one command. Unknown commands fail with a clear text.
    pub fn dispatch(&mut self, db: &Db, command: &str, args: &Value) -> Result<Value, String> {
        if let Some(result) = self.dispatch_bot(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_event_setup(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_event_lifecycle(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_event_check(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_people(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_availability(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_plan(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_seeds(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_reveal(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_fill_in(db, command, args) {
            return result;
        }
        if let Some(result) = self.dispatch_export(db, command, args) {
            return result;
        }
        Err(format!("the E2E bridge does not implement {command}"))
    }

    fn dispatch_bot(
        &mut self,
        _db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_settings" => self.settings_value(),
            "save_host_settings" => (|| -> Result<Value, String> {
                {
                    let settings: SettingsDto = serde_json::from_value(
                        args.get("settings")
                            .cloned()
                            .ok_or_else(|| "the settings are missing".to_string())?,
                    )
                    .map_err(|error| error.to_string())?;
                    self.settings = settings;
                    self.persist()?;
                    self.settings_value()
                }
            })(),
            "host_bot_status" => Ok(json!({
                "configured": self.settings.bot_configured,
                "tokenStorage": self.settings.token_storage,
                "keychainError": false,
                "gateway": self.gateway.as_ref().map(|gateway| json!({
                    "state": gateway.state.as_str(),
                    "attempt": gateway.attempt,
                    "lastError": gateway.last_error,
                    "connectedAt": gateway.connected_at,
                    "handlerErrors": gateway.handler_errors,
                })),
            })),
            "host_bot_save" => (|| -> Result<Value, String> {
                {
                    let input = args
                        .get("input")
                        .cloned()
                        .ok_or_else(|| "the bot setup input is missing".to_string())?;
                    let guild_id = string(&input, "guildId")?;
                    let guild_name = self.defaults.guild_name.clone();
                    let announcement = string(&input, "announcementChannelId")?;
                    let reveal = string(&input, "revealChannelId")?;
                    let session_only = bool_arg(&input, "allowSessionOnly").unwrap_or(true);
                    self.configure_bot(
                        BotMapping {
                            guild_id: &guild_id,
                            guild_name: &guild_name,
                            announcement_id: &announcement,
                            announcement_name: "announcements",
                            reveal_id: &reveal,
                            reveal_name: "reveal",
                        },
                        session_only,
                    )?;
                    self.settings_value()
                }
            })(),
            "host_bot_clear" => (|| -> Result<Value, String> {
                {
                    self.clear_bot()?;
                    self.settings_value()
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_event_setup(
        &mut self,
        db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_event_setup" => {
                (|| -> Result<Value, String> { to_value(setup_data(db, &self.settings.timezone)?) })(
                )
            }
            "host_mission_control" => (|| -> Result<Value, String> {
                to_value(mission_control_with_health(
                    db,
                    &self.settings,
                    self.gateway.clone(),
                    // The bridge has no writer lock. The real app reads it here.
                    None,
                    self.audio.clone(),
                )?)
            })(),
            "host_create_event" => (|| -> Result<Value, String> {
                {
                    let draft: EventDraftDto = serde_json::from_value(
                        args.get("draft")
                            .cloned()
                            .ok_or_else(|| "the event draft is missing".to_string())?,
                    )
                    .map_err(|error| error.to_string())?;
                    let secret = args.get("secret").and_then(Value::as_str);
                    to_value(create_host_event_with_secret(db, draft, secret)?)
                }
            })(),
            "host_update_event" => (|| -> Result<Value, String> {
                {
                    let draft: EventDraftDto = serde_json::from_value(
                        args.get("draft")
                            .cloned()
                            .ok_or_else(|| "the event draft is missing".to_string())?,
                    )
                    .map_err(|error| error.to_string())?;
                    to_value(update_host_event(db, draft, &self.settings.timezone)?)
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_event_lifecycle(
        &self,
        db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_start_event" => (|| -> Result<Value, String> {
                {
                    let channel = self.settings.announcement_channel_id.trim().to_string();
                    let accept_gaps = args
                        .get("acceptGaps")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    to_value(start_host_event_with_channel(
                        db,
                        if channel.is_empty() {
                            None
                        } else {
                            Some(channel.as_str())
                        },
                        accept_gaps,
                    )?)
                }
            })(),
            "host_lock_roster" => {
                (|| -> Result<Value, String> { to_value(lock_host_roster(db)?) })()
            }
            "host_open_round" => (|| -> Result<Value, String> {
                {
                    let round = u32_arg(args, "round")?;
                    let event = current(db)?;
                    let now = now_secs();
                    let outcome =
                        open_round(db, &event.id, round, now).map_err(|error| error.to_string())?;
                    Ok(json!({ "round": round, "offers": outcome.offers }))
                }
            })(),
            "host_pause_event" => (|| -> Result<Value, String> {
                {
                    let event = current(db)?;
                    let outcome = pause_event(db, &event.id, now_secs())
                        .map_err(|error| error.to_string())?;
                    let event = current(db)?;
                    Ok(json!({
                        "changed": outcome.changed,
                        "reason": outcome.reason,
                        "shiftSecs": outcome.shift_secs,
                        "event": summary(db, &event)?,
                    }))
                }
            })(),
            "host_resume_event" => (|| -> Result<Value, String> {
                {
                    let event = current(db)?;
                    let outcome = resume_event(db, &event.id, now_secs())
                        .map_err(|error| error.to_string())?;
                    let event = current(db)?;
                    Ok(json!({
                        "changed": outcome.changed,
                        "reason": outcome.reason,
                        "shiftSecs": outcome.shift_secs,
                        "event": summary(db, &event)?,
                    }))
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_event_check(
        &self,
        db: &Db,
        command: &str,
        _args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_queue_dispatch" => {
                (|| -> Result<Value, String> { to_value(dispatch_host_queue_wave(db)?) })()
            }
            "host_start_queue_event" => {
                (|| -> Result<Value, String> { to_value(start_host_queue(db)?) })()
            }
            "host_stop_queue" => (|| -> Result<Value, String> { to_value(stop_host_queue(db)?) })(),
            _ => return None,
        })
    }

    fn dispatch_people(
        &self,
        db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_people" => people_value(db),
            "host_set_participant_paused" => (|| -> Result<Value, String> {
                {
                    let user_id = string(args, "userId")?;
                    let paused = bool_arg(args, "paused")?;
                    to_value(set_participant_paused(db, &user_id, paused)?)
                }
            })(),
            "host_mark_participant_left" => (|| -> Result<Value, String> {
                {
                    let user_id = string(args, "userId")?;
                    to_value(mark_participant_left(db, &user_id)?)
                }
            })(),
            "host_restore_participant" => (|| -> Result<Value, String> {
                {
                    let user_id = string(args, "userId")?;
                    to_value(restore_participant(db, &user_id)?)
                }
            })(),
            "host_restore_removed" => (|| -> Result<Value, String> {
                {
                    let user_id = string(args, "userId")?;
                    to_value(restore_removed_participant(db, &user_id)?)
                }
            })(),
            "host_list_blocks" => (|| -> Result<Value, String> { to_value(block_list(db)?) })(),
            "host_block_person" => (|| -> Result<Value, String> {
                let request: BlockRequestDto =
                    serde_json::from_value(args.get("request").cloned().unwrap_or(Value::Null))
                        .map_err(|error| error.to_string())?;
                to_value(block_person(db, &request)?)
            })(),
            "host_unblock_person" => (|| -> Result<Value, String> {
                let user_id = string(args, "userId")?;
                let event_id = args.get("eventId").and_then(Value::as_str);
                to_value(unblock_person(db, &user_id, event_id)?)
            })(),
            "host_remove_participant" => (|| -> Result<Value, String> {
                {
                    let user_id = string(args, "userId")?;
                    let reason = RemoveReason::from_code(&string(args, "reason")?)
                        .ok_or_else(|| "Choose a reason for the removal.".to_string())?;
                    let event = current(db)?;
                    remove_event(db, &event.id, &user_id, reason, now_secs())
                        .map_err(|error| error.to_string())?;
                    people_value(db)
                }
            })(),
            "host_link_accounts" => (|| -> Result<Value, String> {
                {
                    let participant_id = string(args, "participantId")?;
                    let linked_id = string(args, "linkedId")?;
                    let event = current(db)?;
                    link_accounts(db, &event.id, &participant_id, &linked_id, now_secs())
                        .map_err(link_error)?;
                    people_value(db)
                }
            })(),
            "host_unlink_accounts" => (|| -> Result<Value, String> {
                {
                    let user_id = string(args, "userId")?;
                    let event = current(db)?;
                    unlink_accounts(db, &event.id, &user_id, now_secs()).map_err(link_error)?;
                    people_value(db)
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_availability(
        &self,
        db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_add_availability" => (|| -> Result<Value, String> {
                {
                    let participant_id = string(args, "participantId")?;
                    let starts_at = i64_arg(args, "startsAt")?;
                    let ends_at = i64_arg(args, "endsAt")?;
                    let note = optional_string(args, "note");
                    let event = current(db)?;
                    add_availability(
                        db,
                        &event.id,
                        &participant_id,
                        starts_at,
                        ends_at,
                        note.as_deref(),
                        now_secs(),
                    )
                    .map_err(|error| error.to_string())?;
                    people_value(db)
                }
            })(),
            "host_remove_availability" => (|| -> Result<Value, String> {
                {
                    let id = string(args, "id")?;
                    let event = current(db)?;
                    remove_availability(db, &event.id, &id, now_secs())
                        .map_err(|error| error.to_string())?;
                    people_value(db)
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_plan(&self, db: &Db, command: &str, args: &Value) -> Option<Result<Value, String>> {
        Some(match command {
            "host_plan" => (|| -> Result<Value, String> { to_value(plan_data(db)?) })(),
            "host_generate_plan" => {
                (|| -> Result<Value, String> { to_value(generate_host_plan(db)?) })()
            }
            "host_repair_groups" => {
                (|| -> Result<Value, String> { to_value(repair_host_groups(db)?) })()
            }
            "host_plan_edit_candidates" => (|| -> Result<Value, String> {
                {
                    let round = u32_arg(args, "round")?;
                    let track_code = string(args, "trackCode")?;
                    let event = current(db)?;
                    let candidates = plan_edit_candidates(db, &event.id, round, &track_code)
                        .map_err(|error| friendly_plan_error(db, &event.id, error))?;
                    to_value(
                        candidates
                            .into_iter()
                            .map(|candidate| PlanEditCandidateDto {
                                participant_id: candidate.participant_id,
                                participant_name: candidate.participant_name,
                                current_track: candidate.current_track,
                            })
                            .collect::<Vec<_>>(),
                    )
                }
            })(),
            "host_edit_plan_assignment" => (|| -> Result<Value, String> {
                {
                    let round = u32_arg(args, "round")?;
                    let track_code = string(args, "trackCode")?;
                    let participant_id = string(args, "participantId")?;
                    let expected_version = u32_arg(args, "expectedVersion")?;
                    let event = current(db)?;
                    edit_plan_assignment(
                        db,
                        &event.id,
                        round,
                        &track_code,
                        &participant_id,
                        expected_version,
                        now_secs(),
                    )
                    .map_err(|error| friendly_plan_error(db, &event.id, error))?;
                    to_value(plan_data(db)?)
                }
            })(),
            "host_upload_pack" => (|| -> Result<Value, String> {
                {
                    let path = string(args, "path")?;
                    let store = swap_files::BlobStore::new(self.data_dir.join("files"));
                    let event = current(db)?;
                    let source = Path::new(&path);
                    let filename = source
                        .file_name()
                        .and_then(|name| name.to_str())
                        .ok_or_else(|| "the pack file has no name".to_string())?;
                    let bytes = fs::read(source).map_err(|error| error.to_string())?;
                    let outcome = upload_pack(db, &store, &event.id, filename, &bytes, now_secs())
                        .map_err(|error| error.to_string())?;
                    Ok(json!({
                        "id": outcome.id,
                        "filename": filename,
                        "sha256": outcome.sha256,
                        "size": outcome.size,
                        "locked": false
                    }))
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_seeds(
        &self,
        db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_open_seed_round" => (|| -> Result<Value, String> {
                {
                    let deadline_at = i64_arg(args, "deadlineAt")?;
                    let channel_id = optional_string(args, "channelId");
                    let event = current(db)?;
                    open_seed_round(
                        db,
                        &event.id,
                        deadline_at,
                        channel_id.as_deref(),
                        now_secs(),
                    )
                    .map_err(|error| error.to_string())?;
                    let event = current(db)?;
                    to_value(summary(db, &event)?)
                }
            })(),
            "host_extend_seed_deadline" => (|| -> Result<Value, String> {
                {
                    let deadline_at = i64_arg(args, "deadlineAt")?;
                    let event = current(db)?;
                    extend_seed_deadline(db, &event.id, deadline_at, now_secs())
                        .map_err(|error| error.to_string())?;
                    let event = current(db)?;
                    to_value(summary(db, &event)?)
                }
            })(),
            "host_reopen_seed_round" => (|| -> Result<Value, String> {
                {
                    let deadline_at = i64_arg(args, "deadlineAt")?;
                    let event = current(db)?;
                    let outcome = reopen_seed_round(db, &event.id, deadline_at, now_secs())
                        .map_err(|error| error.to_string())?;
                    let event = current(db)?;
                    to_value(serde_json::json!({
                        "event": summary(db, &event)?,
                        "voidedPlan": outcome.voided_plan,
                    }))
                }
            })(),
            "host_pending_late_seeds" => (|| -> Result<Value, String> {
                {
                    let event = current(db)?;
                    let seeds =
                        pending_late_seeds(db, &event.id).map_err(|error| error.to_string())?;
                    to_value(
                        seeds
                            .into_iter()
                            .map(|seed| late_seed_dto(db, seed, now_secs()))
                            .collect::<Result<Vec<_>, _>>()?,
                    )
                }
            })(),
            "host_decide_late_seed" => (|| -> Result<Value, String> {
                {
                    let id = string(args, "id")?;
                    let accept = bool_arg(args, "accept")?;
                    let reason = optional_string(args, "reason");
                    let event = current(db)?;
                    if accept {
                        accept_late_seed(db, &event.id, &id, now_secs())
                            .map_err(|error| error.to_string())?;
                    } else {
                        reject_late_seed(
                            db,
                            &event.id,
                            &id,
                            reason.as_deref().unwrap_or("not a fit for this event"),
                            now_secs(),
                        )
                        .map_err(|error| error.to_string())?;
                    }
                    let event = current(db)?;
                    to_value(summary(db, &event)?)
                }
            })(),
            "host_move_round_deadline" => (|| -> Result<Value, String> {
                {
                    let round_no = u32_arg(args, "roundNo")?;
                    let deadline_at = i64_arg(args, "deadlineAt")?;
                    let reason = string(args, "reason")?;
                    let event = current(db)?;
                    move_round_deadline(db, &event.id, round_no, deadline_at, &reason, now_secs())
                        .map_err(|error| error.to_string())?;
                    let event = current(db)?;
                    to_value(summary(db, &event)?)
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_reveal(
        &mut self,
        db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_reveal" => self.reveal(db),
            "host_reveal_package" => (|| -> Result<Value, String> {
                to_value(reveal_package_dto(
                    &self.preview_secret()?,
                    db,
                    &swap_files::BlobStore::new(self.data_dir.join("files")),
                )?)
            })(),
            "host_set_track_title" => (|| -> Result<Value, String> {
                {
                    let track_code = string(args, "trackCode")?;
                    let title = string(args, "title")?;
                    let event = current(db)?;
                    set_track_title(db, &event.id, &track_code, &title, "host", now_secs())
                        .map_err(|error| error.to_string())?;
                    to_value(reveal_package_dto(
                        &self.preview_secret()?,
                        db,
                        &swap_files::BlobStore::new(self.data_dir.join("files")),
                    )?)
                }
            })(),
            "host_add_track_comment" => (|| -> Result<Value, String> {
                {
                    let track_code = string(args, "trackCode")?;
                    let participant_id = string(args, "participantId")?;
                    let kind = string(args, "kind")?;
                    let body = string(args, "body")?;
                    let event = current(db)?;
                    add_track_comment(
                        db,
                        &event.id,
                        &track_code,
                        &participant_id,
                        &kind,
                        &body,
                        now_secs(),
                    )
                    .map_err(|error| error.to_string())?;
                    to_value(reveal_package_dto(
                        &self.preview_secret()?,
                        db,
                        &swap_files::BlobStore::new(self.data_dir.join("files")),
                    )?)
                }
            })(),
            "host_redact_track_comment" => (|| -> Result<Value, String> {
                {
                    let comment_id = string(args, "commentId")?;
                    redact_track_comment(db, &comment_id, now_secs())
                        .map_err(|error| error.to_string())?;
                    to_value(reveal_package_dto(
                        &self.preview_secret()?,
                        db,
                        &swap_files::BlobStore::new(self.data_dir.join("files")),
                    )?)
                }
            })(),
            "host_export_reveal_zip" => (|| -> Result<Value, String> {
                {
                    let path = string(args, "path")?;
                    let store = swap_files::BlobStore::new(self.data_dir.join("files"));
                    let event = current(db)?;
                    let bytes =
                        reveal_zip(db, &store, &event.id).map_err(|error| error.to_string())?;
                    fs::write(&path, bytes).map_err(|error| error.to_string())?;
                    Ok(Value::String(path))
                }
            })(),
            "host_export_keepsakes" => (|| -> Result<Value, String> {
                {
                    let path = string(args, "path")?;
                    let store = swap_files::BlobStore::new(self.data_dir.join("files"));
                    let event = current(db)?;
                    let batch = keepsakes(db, &store, &event.id, now_secs())
                        .map_err(|error| error.to_string())?;
                    fs::write(&path, batch.zip).map_err(|error| error.to_string())?;
                    to_value(
                        batch
                            .folders
                            .into_iter()
                            .map(|folder| KeepsakeFolderDto {
                                folder: folder.folder,
                                user_id: folder.user_id,
                                display_name: folder.display_name,
                                tracks: folder.tracks,
                            })
                            .collect::<Vec<_>>(),
                    )
                }
            })(),
            "host_submit_for_participant" => (|| -> Result<Value, String> {
                {
                    let event_id = string(args, "eventId")?;
                    let participant_id = string(args, "participantId")?;
                    let path = string(args, "path")?;
                    let store = swap_files::BlobStore::new(self.data_dir.join("files"));
                    let preparer = swap_engine::OpenMptPreparer::discover()
                        .map_err(|error| format!("openmpt123 is not available: {error}"))?;
                    to_value(super::add_file_for_participant(
                        db,
                        &store,
                        &preparer,
                        &event_id,
                        &participant_id,
                        &path,
                        now_secs(),
                    )?)
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_fill_in(
        &self,
        db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_decide_extension" => (|| -> Result<Value, String> {
                {
                    let decision_id = string(args, "decisionId")?;
                    let approve = bool_arg(args, "approve")?;
                    let reason = string(args, "reason")?;
                    let outcome = swap_engine::decide_extension(
                        db,
                        &decision_id,
                        approve,
                        &reason,
                        now_secs(),
                    )
                    .map_err(|error| error.to_string())?;
                    Ok(Value::String(
                        match outcome.status {
                            swap_engine::ExtensionStatus::Approved => "approved",
                            swap_engine::ExtensionStatus::Refused => "refused",
                            swap_engine::ExtensionStatus::PendingHost => "pending",
                        }
                        .to_string(),
                    ))
                }
            })(),
            "host_decide_deadline" => (|| -> Result<Value, String> {
                {
                    let assignment_id = string(args, "assignmentId")?;
                    let action = string(args, "action")?;
                    let hours = i64_arg(args, "hours")?;
                    let reason = string(args, "reason")?;
                    swap_engine::decide_deadline(
                        db,
                        &assignment_id,
                        &action,
                        hours,
                        &reason,
                        now_secs(),
                    )
                    .map_err(|error| error.to_string())?;
                    Ok(Value::Null)
                }
            })(),
            "host_decide_expiry" => (|| -> Result<Value, String> {
                {
                    let decision_id = string(args, "decisionId")?;
                    let action = string(args, "action")?;
                    swap_engine::decide_expiry(db, &decision_id, &action, now_secs())
                        .map_err(|error| error.to_string())?;
                    Ok(Value::Null)
                }
            })(),
            "host_fill_in_review" => (|| -> Result<Value, String> {
                {
                    let track_code = string(args, "trackCode")?;
                    let round_no = u32_arg(args, "roundNo")?;
                    let event = current(db)?;
                    let review =
                        fill_in_review(db, &event.id, &track_code, round_no, super::now_secs())
                            .map_err(|error| error.to_string())?;
                    Ok(json!({
                        "candidates": review
                            .candidates
                            .into_iter()
                            .map(|candidate| FillInCandidateDto::read(db, &event.id, candidate))
                            .map(|candidate| json!(candidate))
                            .collect::<Vec<_>>(),
                        "ineligible": review
                            .ineligible
                            .into_iter()
                            .map(|person| json!({
                                "participantId": person.participant_id,
                                "displayName": person.display_name,
                                "seen": person.seen,
                                "cap": person.cap,
                                "edits": person.edits,
                                "reason": person.reason,
                            }))
                            .collect::<Vec<_>>(),
                        "passable": review.passable,
                    }))
                }
            })(),
            "host_pass_fill_in" => (|| -> Result<Value, String> {
                {
                    let track_code = string(args, "trackCode")?;
                    let round_no = u32_arg(args, "roundNo")?;
                    let event = current(db)?;
                    pass_fill_in_unchanged(db, &event.id, &track_code, round_no, now_secs())
                        .map_err(|error| error.to_string())?;
                    Ok(Value::Null)
                }
            })(),
            "host_assign_fill_in" => (|| -> Result<Value, String> {
                {
                    let track_code = string(args, "trackCode")?;
                    let round_no = u32_arg(args, "roundNo")?;
                    let participant_id = string(args, "participantId")?;
                    let due_at = args.get("dueAt").and_then(Value::as_i64);
                    let event = current(db)?;
                    assign_fill_in(
                        db,
                        &event.id,
                        &track_code,
                        round_no,
                        &participant_id,
                        due_at,
                        now_secs(),
                    )
                    .map_err(|error| error.to_string())?;
                    Ok(Value::Null)
                }
            })(),
            "host_start_fill_in_list" => (|| -> Result<Value, String> {
                {
                    let track_code = string(args, "trackCode")?;
                    let round_no = u32_arg(args, "roundNo")?;
                    let people: Vec<String> = args
                        .get("participantIds")
                        .and_then(Value::as_array)
                        .map(|values| {
                            values
                                .iter()
                                .filter_map(|value| value.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    let event = current(db)?;
                    let outcome = swap_engine::start_fill_in_list(
                        db,
                        &event.id,
                        &track_code,
                        round_no,
                        &people,
                        now_secs(),
                    )
                    .map_err(|error| error.to_string())?;
                    Ok(json!({ "offeredTo": outcome.offered_to, "status": outcome.status }))
                }
            })(),
            _ => return None,
        })
    }

    fn dispatch_export(
        &self,
        db: &Db,
        command: &str,
        args: &Value,
    ) -> Option<Result<Value, String>> {
        Some(match command {
            "host_handover_sheet" => (|| -> Result<Value, String> {
                {
                    let event = current(db)?;
                    to_value(super::reveal::host_handover(db, &event.id, now_secs())?)
                }
            })(),
            "host_export_handover" => (|| -> Result<Value, String> {
                {
                    let path = string(args, "path")?;
                    let format = string(args, "format")?;
                    let event = current(db)?;
                    let sheet = super::reveal::host_handover(db, &event.id, now_secs())?;
                    let text = match format.as_str() {
                        "csv" => {
                            crate::handover_export::handover_csv(&sheet.sheet, &sheet.late_cells)
                        }
                        "html" => crate::handover_export::handover_html(
                            &sheet.sheet,
                            &self.settings.timezone,
                            &sheet.late_cells,
                        ),
                        other => return Err(format!("unknown handover format: {other}")),
                    };
                    fs::write(&path, text).map_err(|error| error.to_string())?;
                    Ok(Value::Null)
                }
            })(),
            "host_export_readiness" => {
                (|| -> Result<Value, String> { to_value(export_readiness(db)?) })()
            }
            "host_export_runbook" => (|| -> Result<Value, String> {
                {
                    let path = string(args, "path")?;
                    let event = current(db)?;
                    let bytes = runbook_zip(db, &event.id, now_secs())
                        .map_err(|error| error.to_string())?;
                    fs::write(&path, bytes).map_err(|error| error.to_string())?;
                    Ok(Value::Null)
                }
            })(),
            "host_audit_log" => (|| -> Result<Value, String> {
                {
                    let limit = args
                        .get("limit")
                        .and_then(Value::as_u64)
                        .map(|limit| limit as usize)
                        .unwrap_or(AUDIT_PAGE_SIZE);
                    let before_id = args
                        .get("beforeId")
                        .or_else(|| args.get("before_id"))
                        .and_then(Value::as_i64);
                    let query = args.get("query").and_then(Value::as_str);
                    to_value(audit_page_matching(
                        db,
                        &self.settings,
                        limit,
                        before_id,
                        query,
                    )?)
                }
            })(),
            _ => return None,
        })
    }

    fn reveal(&mut self, db: &Db) -> Result<Value, String> {
        let event = current(db)?;
        let channel = self.settings.reveal_channel_id.trim();
        if channel.is_empty() {
            return Err("Map the reveal channel before you reveal the event.".to_string());
        }
        let now = now_secs();
        match reveal_with_channel(db, &event.id, Some(channel), now) {
            Ok(outcome) => to_value(RevealDto {
                published: true,
                blocked: Vec::new(),
                tracks: outcome.tracks.into_iter().map(reveal_track_dto).collect(),
            }),
            Err(EngineError::PendingAssignments { ids, .. }) => Ok(json!({
                "published": false,
                "blocked": ids.into_iter().map(|id| {
                    AssignmentRepo::get(db.conn(), &id)
                        .ok()
                        .flatten()
                        .map(|assignment| format!(
                            "Track {} · round {}",
                            assignment.track_code,
                            assignment.round + 1
                        ))
                        .unwrap_or(id)
                }).collect::<Vec<_>>(),
                "tracks": []
            })),
            Err(error) => Err(super::action_error(error)),
        }
    }
}

fn to_value(value: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

/// The current event, or the message that the bridge returns when there is
/// none. It keeps the one copy text in one place.
fn current(db: &Db) -> Result<EventRecord, String> {
    current_event(db)?.ok_or_else(|| "there is no event".to_string())
}

fn people_value(db: &Db) -> Result<Value, String> {
    to_value(people_data(db)?)
}

/// Build the mission control DTO with the live gateway health.
pub fn mission_control_json(
    db: &Db,
    settings: &SettingsDto,
    health: Option<swap_discord::GatewayHealth>,
    audio: crate::audio::AudioStatusDto,
) -> Result<Value, String> {
    to_value(mission_control_with_health(
        db, settings, health, None, audio,
    )?)
}

fn string(value: &Value, name: &str) -> Result<String, String> {
    value
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{name} is missing"))
}

fn optional_string(value: &Value, name: &str) -> Option<String> {
    value.get(name).and_then(Value::as_str).map(str::to_string)
}

fn bool_arg(value: &Value, name: &str) -> Result<bool, String> {
    value
        .get(name)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{name} is missing"))
}

fn i64_arg(value: &Value, name: &str) -> Result<i64, String> {
    value
        .get(name)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("{name} is missing"))
}

fn u32_arg(value: &Value, name: &str) -> Result<u32, String> {
    value
        .get(name)
        .and_then(Value::as_u64)
        .map(|value| value as u32)
        .ok_or_else(|| format!("{name} is missing"))
}
