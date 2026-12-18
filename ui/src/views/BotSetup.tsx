import { useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { BotPreview, ChannelOption, GuildOption, HostSettings, MemberOption } from "../types";
import {
  clearBotSetup,
  initialScenario,
  repairBotAccess,
  isDemoMode,
  loadBotChannels,
  loadBotGuilds,
  saveBotSetup,
  sendBotTestDm,
  validateBotToken,
} from "../data/client";
import { demoBotChannels, demoBotPreviewFor, demoGuilds } from "../data/demo";
import { PersonPicker } from "../components/PersonPicker";
import { Button, Dialog, Field } from "../components";
import { Icon } from "../icons";

type Busy = "validate" | "channels" | "save" | "clear" | "test" | null;
export type Where = "token" | "mapping" | "save" | "test" | "remove";

export type BotError = {
  where: Where;
  code: string;
  message: string;
  focusId?: string;
};

type Notice = {
  tone: "ok" | "warn";
  text: string;
  /** An action the text names. It sits inside the notice, never elsewhere. */
  action?: { label: string; onClick: () => void };
};

const PORTAL_URL = "https://discord.com/developers/applications";
/** The app asks Discord for new servers this often while the bot has none. */
const JOIN_POLL_MS = 4_000;
/** After a refused check, the wait doubles up to this. */
const JOIN_POLL_MAX_MS = 30_000;

export function BotSetupDialog({
  settings,
  lockReason,
  onClose,
  onSaved,
  replaceTokenOnOpen = false,
  mapChannelsOnOpen = false,
}: {
  settings: HostSettings;
  lockReason: "foreign" | "lost" | "free" | "unknown" | null;
  onClose: () => void;
  onSaved: (settings: HostSettings) => void;
  /** The restore check sends the host here to enter another bot's token. */
  replaceTokenOnOpen?: boolean;
  /** The channel map button opens the mapping, not the saved summary. */
  mapChannelsOnOpen?: boolean;
}) {
  const startBlocked =
    lockReason === "foreign" || lockReason === "lost" || lockReason === "unknown";
  // Only a known foreign or lost lock stops a save. An unreadable lock still
  // warns, but it must not block setup: saving stores a local keychain token,
  // and the start path claims the writer anyway.
  const saveBlocked = lockReason === "foreign" || lockReason === "lost";
  const lockHelp =
    lockReason === "foreign"
      ? "Another computer runs the bot. Close this window, then choose Check again or Take over in Backups and restore."
      : lockReason === "lost"
        ? "Another computer took over the bot. Close this window, choose Check again, then reconnect when no other computer runs the bot."
        : lockReason === "unknown"
          ? "The app could not check where the bot runs. Close this window, then choose Check again."
          : null;
  const demo = isDemoMode();
  const demoParams = new URLSearchParams(demo ? window.location.search : "");
  const demoErrorKey = demo ? demoParams.get("botError") : null;
  // The three test message states: owner default, picker open, intent off.
  const demoOwnerName = demoParams.get("botOwner") === "none" ? "" : "Robin";
  const demoError: BotError | null =
    demoErrorKey === "token"
      ? {
          where: "token",
          code: "MSW-BOT-001",
          message:
            "Discord rejected this key. Copy it again from the Bot tab in the Discord Developer Portal. Do not use the client secret.",
          focusId: "bot-token",
        }
      : demoErrorKey === "test"
        ? {
            where: "test",
            code: "MSW-BOT-006",
            message:
              "The bot and this person do not share a server. Choose a person in the server, or ask them to join the server.",
            focusId: "bot-test-user",
          }
        : demoErrorKey === "confirm"
          ? null
          : demoErrorKey === "keychain"
            ? {
                where: "save",
                code: "MSW-BOT-002",
                message: "This computer does not provide a keychain.",
              }
            : null;
  const demoToken = "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc";
  const demoChannelPick = demo
    ? new URLSearchParams(window.location.search).get("botChannels")
    : null;
  // The waiting and joined states exist only for the screenshot matrix.
  const demoWaiting = demo && demoErrorKey === "wait";
  const demoJoined = demo && demoErrorKey === "joined";
  const [token, setToken] = useState(
    demoErrorKey === "keychain" ||
      demoErrorKey === "token" ||
      demoWaiting ||
      demoJoined ||
      demoChannelPick !== null
      ? demoToken
      : "",
  );
  const [validatedToken, setValidatedToken] = useState(demoWaiting || demoJoined ? demoToken : "");
  const [preview, setPreview] = useState<BotPreview | null>(() => {
    if (demoErrorKey === "token") {
      return null;
    }
    if (demoWaiting || demoJoined) {
      return demoBotPreviewFor(initialScenario());
    }
    if (demo && (settings.botConfigured || demoErrorKey === "keychain")) {
      return demoBotPreviewFor(initialScenario());
    }
    if (settings.botConfigured && settings.botIdentity) {
      return {
        botId: settings.botId ?? "",
        identity: settings.botIdentity,
        inviteUrl: settings.botInviteUrl ?? "",
      };
    }
    return null;
  });
  const [guilds, setGuilds] = useState<GuildOption[]>(
    demoWaiting
      ? []
      : demoJoined
        ? demoGuilds.slice(0, 1)
        : demo &&
            (settings.botConfigured || demoErrorKey === "keychain") &&
            demoErrorKey !== "token"
          ? demoGuilds
          : [],
  );
  const demoChannelsForGuild = demoJoined
    ? demoBotChannels()
    : demo &&
        (settings.botConfigured || demoErrorKey === "keychain" || demoChannelPick !== null) &&
        demoErrorKey !== "token"
      ? demoBotChannels()
      : [];
  const demoPicks = channelDefaults(
    demoChannelsForGuild,
    settings.announcementChannelId,
    settings.revealChannelId,
  );
  const [channels, setChannels] = useState<ChannelOption[]>(demoChannelsForGuild);
  const [guildId, setGuildId] = useState(demoJoined ? (demoGuilds[0]?.id ?? "") : settings.guildId);
  const [announcementId, setAnnouncementId] = useState(demoPicks.announcementId);
  const [revealId, setRevealId] = useState(demoPicks.revealId);
  const [hostId, setHostId] = useState(settings.hostChannelId);
  const ownerName = demo ? demoOwnerName : (settings.botOwnerName ?? "");
  const [picking, setPicking] = useState(demo && demoParams.get("botPicker") === "1");
  const [picked, setPicked] = useState<MemberOption | null>(null);
  // A person is picked when the owner is unknown or the host asks for someone.
  const pickMember = picking || !ownerName;
  const [busy, setBusy] = useState<Busy>(null);
  const [error, setError] = useState<BotError | null>(demoError);
  const [notice, setNotice] = useState<Notice | null>(
    demoJoined ? { tone: "ok", text: `Bot joined ${demoGuilds[0]?.name ?? "a server"}.` } : null,
  );
  const [pollDelay, setPollDelay] = useState(JOIN_POLL_MS);
  const [pollTick, setPollTick] = useState(0);
  const [discordBusy, setDiscordBusy] = useState(false);
  const [visible, setVisible] = useState(() => document.visibilityState !== "hidden");
  const [sessionOnly, setSessionOnly] = useState(false);
  const [keychainBlocked, setKeychainBlocked] = useState(demoErrorKey === "keychain");
  const [inviteFailed, setInviteFailed] = useState(false);
  const [repairOpen, setRepairOpen] = useState(false);
  const [repairBusy, setRepairBusy] = useState(false);
  const [repairProblem, setRepairProblem] = useState<string | null>(null);
  const [saved, setSaved] = useState(
    settings.botConfigured && demoErrorKey !== "keychain" && demoErrorKey !== "token",
  );
  const [justSaved, setJustSaved] = useState(false);
  const [confirmClear, setConfirmClear] = useState(demoErrorKey === "confirm");
  useEffect(() => {
    if (justSaved) {
      document.getElementById("bot-test-user")?.focus();
      setJustSaved(false);
    }
  }, [justSaved]);

  // The demo capture can open the saved mapping editor on load, so the
  // screenshot shows the state the host reaches after a real save.
  const [mappingOpen, setMappingOpen] = useState(
    () =>
      mapChannelsOnOpen ||
      (demo &&
        settings.botConfigured &&
        new URLSearchParams(window.location.search).get("botMap") === "1"),
  );
  const [replaceToken, setReplaceToken] = useState(replaceTokenOnOpen);

  useEffect(() => {
    if (!error) {
      return;
    }
    const target =
      error.focusId ??
      (error.where === "save" && keychainBlocked
        ? "bot-fallback"
        : error.where === "token"
          ? "bot-token"
          : error.where === "test"
            ? "bot-test-user"
            : "bot-setup-intro");
    document.getElementById(target)?.focus({ preventScroll: false });
  }, [error, keychainBlocked]);

  const editing = !saved || token.trim().length > 0;
  const showTokenField = !saved || replaceToken;
  const showMapping = guilds.length > 0 && (!saved || mappingOpen || token.trim().length > 0);
  const canValidate = token.trim().length > 0 && busy === null;
  const canSave =
    !saveBlocked &&
    error?.where !== "token" &&
    (saved ? true : token.trim().length > 0) &&
    preview !== null &&
    guilds.length > 0 &&
    channels.length >= 1 &&
    guildId.length > 0 &&
    announcementId.length > 0 &&
    revealId.length > 0 &&
    (!keychainBlocked || sessionOnly) &&
    busy === null;
  const showSave = !saved || mappingOpen || token.trim().length > 0;
  // The explicit waiting state: a valid token, no server yet, and no other
  // path to save. The app checks for the bot on its own.
  const waitingForJoin =
    preview !== null && editing && token.trim().length > 0 && guilds.length === 0;

  useEffect(() => {
    const update = () => setVisible(document.visibilityState !== "hidden");
    document.addEventListener("visibilitychange", update);
    return () => document.removeEventListener("visibilitychange", update);
  }, []);

  useEffect(() => {
    if (!waitingForJoin || busy !== null || !visible) {
      setDiscordBusy(false);
      setPollDelay(JOIN_POLL_MS);
      return;
    }
    let live = true;
    const timer = window.setTimeout(() => {
      loadBotGuilds(token).then(
        (list) => {
          if (!live) {
            return;
          }
          void applyGuilds(list).catch((nextError) =>
            setError(describeError(nextError, "mapping")),
          );
          setPollTick((tick) => tick + 1);
        },
        (nextError) => {
          if (!live) {
            return;
          }
          const info = describeError(nextError, "mapping");
          if (info.where === "token") {
            setError(info);
            setPreview(null);
            setValidatedToken("");
            return;
          }
          setDiscordBusy(true);
          setPollDelay((delay) => Math.min(delay * 2, JOIN_POLL_MAX_MS));
          setPollTick((tick) => tick + 1);
        },
      );
    }, pollDelay);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [waitingForJoin, busy, visible, pollDelay, pollTick, token, settings.guildId]);

  const busyLabel =
    busy === "validate"
      ? "Checking the bot key."
      : busy === "channels"
        ? "Loading the server channels."
        : busy === "save"
          ? "Saving the connection."
          : busy === "clear"
            ? "Removing the connection."
            : busy === "test"
              ? "Sending the test message."
              : "";

  const saveHelp = waitingForJoin
    ? ""
    : startBlocked
      ? lockHelp
      : !saved && token.trim().length === 0
        ? "Check the bot key to save the connection."
        : token.trim().length > 0 && preview === null
          ? "Check the key before you save."
          : !guildId
            ? "Choose a server that the bot can join."
            : !announcementId || !revealId
              ? "Choose a text channel that the bot can see."
              : "";

  function keepFocusInDialog() {
    document.getElementById("bot-setup-intro")?.focus();
  }

  const guildName = guilds.find((guild) => guild.id === guildId)?.name ?? settings.guildName;
  const announcementName =
    channels.find((channel) => channel.id === announcementId)?.name ??
    settings.announcementChannelName;
  const sameChannel = announcementId.length > 0 && announcementId === revealId;
  const revealInHost = hostId.length > 0 && hostId === revealId;
  const revealName =
    channels.find((channel) => channel.id === revealId)?.name ?? settings.revealChannelName;
  const hostName = hostId
    ? (channels.find((channel) => channel.id === hostId)?.name ?? settings.hostChannelName)
    : "";

  async function fetchChannels(nextGuildId: string, keepPicks = false) {
    const list = await loadBotChannels(token, nextGuildId);
    setChannels(list);
    // A refresh on the same server keeps the host's unsaved picks when those
    // channels still exist. A different server falls back to the stored map.
    const keep = keepPicks && nextGuildId === guildId;
    const existing = (id: string) =>
      keep && list.some((channel) => channel.id === id) ? id : undefined;
    const picked = channelDefaults(
      list,
      existing(announcementId) ?? settings.announcementChannelId,
      existing(revealId) ?? settings.revealChannelId,
    );
    setAnnouncementId(picked.announcementId);
    setRevealId(picked.revealId);
    setHostId(
      keep
        ? hostId === "" || list.some((channel) => channel.id === hostId)
          ? hostId
          : ""
        : list.some((channel) => channel.id === settings.hostChannelId)
          ? settings.hostChannelId
          : "",
    );
    return list;
  }

  // One place that reacts to a fresh server list: a single server is obvious,
  // so the app selects it; more than one keeps the stored choice.
  async function applyGuilds(list: GuildOption[]) {
    setPollDelay(JOIN_POLL_MS);
    setDiscordBusy(false);
    setGuilds(list);
    if (list.length === 0) {
      return;
    }
    const next = list.find((guild) => guild.id === settings.guildId) ?? list[0];
    setGuildId(next.id);
    const found = await fetchChannels(next.id);
    setNotice(
      found.length === 0
        ? noChannelWarning(handleRefresh)
        : list.length === 1
          ? { tone: "ok", text: `Bot joined ${next.name}.` }
          : {
              tone: "ok",
              text: "Key accepted. Choose the server and the channels.",
            },
    );
  }

  async function handleCheckNow() {
    keepFocusInDialog();
    setBusy("channels");
    setDiscordBusy(false);
    try {
      await applyGuilds(await loadBotGuilds(token));
    } catch (nextError) {
      const info = describeError(nextError, "mapping");
      if (info.where === "token") {
        setError(info);
        setPreview(null);
        setValidatedToken("");
      } else {
        setDiscordBusy(true);
        setPollDelay((delay) => Math.min(delay * 2, JOIN_POLL_MAX_MS));
      }
    } finally {
      setBusy(null);
    }
  }

  async function handleCopyInvite() {
    if (!preview?.inviteUrl) {
      return;
    }
    try {
      await navigator.clipboard.writeText(preview.inviteUrl);
      setInviteFailed(false);
      setNotice({ tone: "ok", text: "Invite link copied." });
    } catch {
      setInviteFailed(true);
      setError({
        where: "mapping",
        code: "MSW-BOT-010",
        message: "The app could not copy the invite link. Select the link and copy it.",
        focusId: "bot-invite-url",
      });
    }
  }

  async function handleValidate() {
    keepFocusInDialog();
    setBusy("validate");
    setError(null);
    setNotice(null);
    let where: Where = "token";
    try {
      const nextPreview = await validateBotToken(token);
      setValidatedToken(token);
      setPreview(nextPreview);
      where = "mapping";
      const nextGuilds = await loadBotGuilds(token);
      setGuilds(nextGuilds);
      if (nextGuilds.length === 0) {
        setGuildId("");
        setChannels([]);
        setAnnouncementId("");
        setRevealId("");
        setHostId("");
        // The waiting state shows the next step and polls on its own.
        return;
      }
      const nextGuild = nextGuilds.find((guild) => guild.id === settings.guildId) ?? nextGuilds[0];
      setGuildId(nextGuild.id);
      const nextChannels = await fetchChannels(nextGuild.id);
      setNotice(
        nextChannels.length === 0
          ? noChannelWarning(handleRefresh)
          : {
              tone: "ok",
              text: "Key accepted. Choose the server and the channels.",
            },
      );
    } catch (nextError) {
      if (where === "mapping") {
        // The server select may already show the new server: never keep the
        // old server's channels beside it.
        setChannels([]);
        setAnnouncementId("");
        setRevealId("");
        setHostId("");
      }
      setError(describeError(nextError, where));
    } finally {
      setBusy(null);
    }
  }

  async function selectGuild(nextGuildId: string) {
    setGuildId(nextGuildId);
    setBusy("channels");
    setError(null);
    setNotice(null);
    try {
      const list = await fetchChannels(nextGuildId);
      if (list.length === 0) {
        setNotice(noChannelWarning(handleRefresh));
      }
    } catch (nextError) {
      setChannels([]);
      setAnnouncementId("");
      setRevealId("");
      setHostId("");
      setError(describeError(nextError, "mapping"));
    } finally {
      setBusy(null);
    }
  }

  // The backend reads the stored token, so changing the server or channels
  // never asks the host to paste it again (D-077).
  async function handleChangeMap() {
    keepFocusInDialog();
    setBusy("channels");
    setError(null);
    setNotice(null);
    try {
      const nextGuilds = await loadBotGuilds("");
      setGuilds(nextGuilds);
      if (nextGuilds.length === 0) {
        setGuildId("");
        setChannels([]);
        setAnnouncementId("");
        setRevealId("");
        setHostId("");
        setMappingOpen(true);
        setNotice({
          tone: "warn",
          text: "The bot is in no server yet. Select Invite the bot to a server, add the bot, then select Check for new servers.",
        });
        return;
      }
      const nextGuild = nextGuilds.find((guild) => guild.id === guildId) ?? nextGuilds[0];
      setGuildId(nextGuild.id);
      const list = await fetchChannels(nextGuild.id);
      setMappingOpen(true);
      if (list.length === 0) {
        setNotice(noChannelWarning(handleRefresh));
      }
      window.requestAnimationFrame(() => {
        document.getElementById("bot-guild")?.focus();
      });
    } catch (nextError) {
      const nextErrorInfo = describeError(nextError, "mapping");
      if (nextErrorInfo.where === "token") {
        // A missing stored token is the one case that needs a paste, once.
        setReplaceToken(true);
      }
      setError(nextErrorInfo);
    } finally {
      setBusy(null);
    }
  }

  // The Map channels button opens the editor itself, not the summary.
  const mappedOnOpen = useRef(false);
  useEffect(() => {
    if (!mapChannelsOnOpen || !saved || mappedOnOpen.current) {
      return;
    }
    mappedOnOpen.current = true;
    void handleChangeMap();
    // The intent is fixed when the dialog opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function handleRefresh() {
    keepFocusInDialog();
    if (!saved && !token.trim()) {
      setError({
        where: "token",
        code: "MSW-BOT-001",
        message: "Paste the bot key to refresh the server list.",
      });
      return;
    }
    setBusy("channels");
    setError(null);
    setNotice(null);
    try {
      const nextGuilds = await loadBotGuilds(token);
      setGuilds(nextGuilds);
      if (nextGuilds.length === 0) {
        setGuildId("");
        setChannels([]);
        setAnnouncementId("");
        setRevealId("");
        setHostId("");
        setNotice({
          tone: "warn",
          text: "The bot is in no server yet. Add the bot to a server.",
          action: { label: "Invite the bot to a server", onClick: () => void handleInvite() },
        });
        return;
      }
      const nextGuild = nextGuilds.find((guild) => guild.id === guildId) ?? nextGuilds[0];
      const sameGuild = nextGuild.id === guildId;
      setGuildId(nextGuild.id);
      const list = await fetchChannels(nextGuild.id, sameGuild);
      setNotice(
        list.length === 0
          ? noChannelWarning(handleRefresh)
          : { tone: "ok", text: "Server list refreshed." },
      );
    } catch (nextError) {
      setError(describeError(nextError, "mapping"));
    } finally {
      setBusy(null);
    }
  }

  async function handleSave() {
    if (saveBlocked || !canSave) {
      return;
    }
    keepFocusInDialog();
    setBusy("save");
    setError(null);
    setNotice(null);
    try {
      const nextSettings = await saveBotSetup({
        token,
        guildId,
        announcementChannelId: announcementId,
        revealChannelId: revealId,
        hostChannelId: hostId,
        allowSessionOnly: sessionOnly,
      });
      setSaved(true);
      setJustSaved(true);
      setToken("");
      setValidatedToken("");
      setMappingOpen(false);
      setReplaceToken(false);
      setNotice({
        tone: "ok",
        text:
          nextSettings.tokenStorage === "session"
            ? "Connection saved for this session only. The bot stops when you quit the app. The test message is the last step."
            : "Connection saved. The test message is the last step.",
      });
      onSaved(nextSettings);
    } catch (nextError) {
      const nextErrorInfo = describeError(nextError, "save");
      const message = nextErrorInfo.message.toLowerCase();
      if (message.includes("keychain")) {
        setKeychainBlocked(true);
      }
      if (message.includes("channel") || message.includes("server") || message.includes("invite")) {
        nextErrorInfo.where = "mapping";
      }
      setError(nextErrorInfo);
    } finally {
      setBusy(null);
    }
  }

  async function handleTestDm() {
    keepFocusInDialog();
    setBusy("test");
    setError(null);
    setNotice(null);
    try {
      await sendBotTestDm(pickMember ? (picked?.id ?? undefined) : undefined);
      const name = picked?.name || ownerName;
      setNotice({
        tone: "ok",
        text: demo
          ? `Test preview: the test message to ${name} is not sent in this build.`
          : `Test message sent to ${name}.`,
      });
    } catch (nextError) {
      setError(describeError(nextError, "test"));
    } finally {
      setBusy(null);
    }
  }

  function requestRemove() {
    keepFocusInDialog();
    setConfirmClear(true);
    // The question can sit below the fold. Bring it into view and put focus on
    // its heading, so the confirmation reads as a new question.
    window.requestAnimationFrame(() => {
      const heading = document.getElementById("bot-remove-title");
      heading?.scrollIntoView?.({ block: "start" });
      heading?.focus({ preventScroll: true });
    });
  }

  function cancelRemove() {
    setConfirmClear(false);
    window.requestAnimationFrame(() => {
      document.getElementById("bot-remove")?.focus();
    });
  }

  async function handleClear() {
    keepFocusInDialog();
    setBusy("clear");
    setError(null);
    setNotice(null);
    try {
      const nextSettings = await clearBotSetup();
      resetToCleared(nextSettings);
      setNotice({
        tone: "ok",
        text: "Connection removed. The bot stops until you connect it again. Discord messages stay on Discord.",
      });
    } catch (nextError) {
      setError(describeError(nextError, "remove"));
    } finally {
      setBusy(null);
    }
  }

  function resetToCleared(nextSettings: HostSettings) {
    setSaved(false);
    setPreview(null);
    setGuilds([]);
    setChannels([]);
    setGuildId("");
    setAnnouncementId("");
    setRevealId("");
    setHostId("");
    setToken("");
    setPicking(false);
    setPicked(null);
    setConfirmClear(false);
    setKeychainBlocked(false);
    setSessionOnly(false);
    setMappingOpen(false);
    setReplaceToken(false);
    setError(null);
    onSaved(nextSettings);
    window.requestAnimationFrame(() => {
      document.getElementById("bot-token")?.focus();
    });
  }

  async function handleInvite() {
    if (!preview?.inviteUrl) {
      return;
    }
    try {
      await openUrl(preview.inviteUrl);
      setInviteFailed(false);
      setError(null);
    } catch {
      setInviteFailed(true);
      setError({
        where: "mapping",
        code: "MSW-BOT-010",
        message: "The browser did not open. Copy the invite link into a browser.",
        focusId: "bot-invite-url",
      });
    }
  }

  async function confirmRepair() {
    setRepairBusy(true);
    setRepairProblem(null);
    try {
      const invite = await repairBotAccess();
      setRepairOpen(false);
      setPreview((current) => (current ? { ...current, inviteUrl: invite } : current));
      setNotice({
        tone: "warn",
        text: "The bot left the server. Add it again with the invite link, then choose Reconnect bot in Settings.",
        action: { label: "Add the bot again", onClick: () => void openUrl(invite) },
      });
    } catch (repairError) {
      setRepairProblem(describeError(repairError, "save").message);
    } finally {
      setRepairBusy(false);
    }
  }

  async function handlePortal() {
    try {
      await openUrl(PORTAL_URL);
    } catch {
      setError({
        where: "token",
        code: "MSW-BOT-010",
        message: "The browser did not open. Open discord.com/developers/applications in a browser.",
      });
    }
  }

  return (
    <>
      <Dialog
        title="Connect the Discord bot"
        labelledBy="bot-setup-title"
        initialFocusId={
          error?.where === "token" || replaceTokenOnOpen
            ? "bot-token"
            : saved
              ? "bot-test-user"
              : "bot-token"
        }
        onClose={confirmClear ? cancelRemove : onClose}
        footer={
          <>
            {saved && !confirmClear ? (
              <Button
                id="bot-remove"
                className="dialog__footer-start"
                variant="danger"
                icon="trash"
                describedBy="bot-remove-help"
                onClick={requestRemove}
                disabled={busy !== null}
              >
                Remove connection
              </Button>
            ) : null}
            {showSave ? (
              <>
                <Button variant="secondary" onClick={onClose}>
                  {saved && !waitingForJoin ? "Done" : "Cancel"}
                </Button>
                <Button
                  variant={waitingForJoin ? "secondary" : "primary"}
                  icon="check"
                  onClick={handleSave}
                  disabled={!canSave}
                  describedBy={saveHelp ? "bot-save-help" : undefined}
                >
                  {busy === "save"
                    ? "Saving…"
                    : sessionOnly
                      ? "Save for this session"
                      : "Save connection"}
                </Button>
              </>
            ) : (
              <Button variant="secondary" onClick={onClose}>
                Done
              </Button>
            )}
          </>
        }
      >
        <p className="dialog__copy" id="bot-setup-intro" tabIndex={-1}>
          {replaceTokenOnOpen
            ? "Enter the key for the bot account that was connected when the app made the backup. The app replaces the saved key."
            : saved
              ? "The bot key stays on this computer. You do not need to paste it again."
              : token.trim().length === 0
                ? "No bot key is stored on this computer. Paste the bot key to connect Discord."
                : "Create a bot in the Discord Developer Portal, then paste its key here."}
        </p>
        <p className="visually-hidden" role="status">
          {busyLabel}
        </p>
        {confirmClear ? (
          <section
            className="bot-remove-confirm"
            role="alertdialog"
            aria-labelledby="bot-remove-title"
            aria-describedby="bot-remove-copy"
          >
            <h3 id="bot-remove-title" tabIndex={-1}>
              Remove the bot connection?
            </h3>
            <p id="bot-remove-copy">
              The bot goes offline and stops sending event messages until you connect it again.
            </p>
            <p className="field-help">
              Discord messages stay on Discord. The stored key and the channel choices are deleted
              from this computer.
            </p>
            <div className="bot-remove-confirm__actions">
              <Button id="bot-confirm-keep" variant="secondary" onClick={cancelRemove}>
                Keep connection
              </Button>
              <Button
                id="bot-confirm-remove"
                variant="danger"
                icon="trash"
                ariaLabel="Confirm remove connection"
                onClick={handleClear}
                disabled={busy !== null}
              >
                {busy === "clear" ? "Removing…" : "Remove connection"}
              </Button>
            </div>
          </section>
        ) : null}
        {lockHelp ? (
          <div className="warning warning--warn" role="status">
            <Icon name="lock" size={18} />
            <div>
              <p>{lockHelp}</p>
            </div>
          </div>
        ) : null}
        <div className="bot-links">
          <Button variant="quiet" icon="arrow-right" onClick={handlePortal}>
            Open the Discord Developer Portal
          </Button>
          <details className="bot-guide" open>
            <summary>How to create a bot key</summary>
            <ol>
              <li>Open the Discord Developer Portal.</li>
              <li>Select New Application and give it a name.</li>
              <li>Open the Bot tab, select Reset Token, then Copy. Paste the key here.</li>
            </ol>
          </details>
        </div>

        {error?.where === "save" ? (
          error.code === "MSW-BOT-002" ? (
            <div className="warning warning--warn" role="alert" id="bot-error-save">
              <Icon name="alert" size={18} />
              <div>
                <p>
                  This computer does not provide a keychain. <code>{error.code}</code>
                </p>
                <label className="bot-fallback">
                  <input
                    id="bot-fallback"
                    type="checkbox"
                    checked={sessionOnly}
                    onChange={(event) => setSessionOnly(event.target.checked)}
                  />
                  <span>
                    <strong>Use this session only</strong>
                    <small>
                      The key is stored only until you quit the app. The bot stops then. Add the key
                      again after a restart.
                    </small>
                  </span>
                </label>
              </div>
            </div>
          ) : (
            <ErrorNote error={error} />
          )
        ) : null}

        {showTokenField ? (
          <Field
            label="Bot key (a long password you copy)"
            htmlFor="bot-token"
            helpId="bot-token-help"
            help="Discord calls this a token. Like a key to your group. Only you see it."
          >
            <div className="bot-token-row">
              <input
                id="bot-token"
                className="input"
                type="password"
                value={token}
                placeholder="Paste the bot key"
                autoComplete="off"
                spellCheck={false}
                aria-describedby={
                  error?.where === "token"
                    ? "bot-token-help bot-token-share bot-error-token"
                    : "bot-token-help bot-token-share"
                }
                aria-invalid={error?.where === "token" || undefined}
                onChange={(event) => {
                  const value = event.target.value;
                  setToken(value);
                  if (value !== validatedToken) {
                    setPreview(null);
                    setGuilds([]);
                    setChannels([]);
                    setGuildId("");
                    setAnnouncementId("");
                    setRevealId("");
                    setHostId("");
                    setNotice(null);
                    setError(null);
                  }
                }}
              />
              <Button variant="secondary" onClick={handleValidate} disabled={!canValidate}>
                {busy === "validate" ? "Checking…" : "Check key"}
              </Button>
            </div>
          </Field>
        ) : null}
        {showTokenField ? (
          <p className="field-help" id="bot-token-share">
            Never share this key with anyone.
          </p>
        ) : null}
        {error?.where === "token" ? <ErrorNote error={error} /> : null}

        {preview ? (
          <div className="bot-identity">
            <span className="connection-row__icon">
              <Icon name="bot" size={22} />
            </span>
            <div className="connection-row__copy" role="status">
              <span className="field-label">Bot identity</span>
              <span className="field-help">{preview.identity}</span>
            </div>
            {preview.inviteUrl && !waitingForJoin ? (
              <div className="bot-identity__actions">
                <Button variant="secondary" icon="arrow-right" onClick={handleInvite}>
                  Invite the bot to a server
                </Button>
                <Button
                  variant="secondary"
                  onClick={handleRefresh}
                  disabled={busy !== null || (!saved && !token.trim())}
                >
                  Check for new servers
                </Button>
                {saved ? (
                  <Button
                    variant="quiet"
                    onClick={() => {
                      setRepairProblem(null);
                      setRepairOpen(true);
                    }}
                  >
                    Repair access
                  </Button>
                ) : null}
              </div>
            ) : null}
          </div>
        ) : null}

        {preview?.inviteUrl && !waitingForJoin ? (
          <p className="field-help">
            The invite includes Manage Messages. The bot needs it to pin the status post.
          </p>
        ) : null}

        {inviteFailed && preview?.inviteUrl ? (
          <input
            id="bot-invite-url"
            className="input bot-invite-url"
            readOnly
            value={preview.inviteUrl}
            aria-label="Bot invite link"
            onFocus={(event) => event.currentTarget.select()}
          />
        ) : null}

        {waitingForJoin ? (
          <div className="bot-wait" role="group" aria-labelledby="bot-wait-title">
            <div className="bot-wait__copy">
              <h3 className="bot-wait__title" id="bot-wait-title">
                Waiting for the bot to join
              </h3>
              <p className="field-help">
                Discord does not tell the app when you add it, so the app checks every few seconds.
              </p>
              {discordBusy ? (
                <p className="bot-notice bot-notice--warn" role="status">
                  <Icon name="alert" size={16} />
                  Discord is busy. The app tries again.
                </p>
              ) : null}
            </div>
            <div className="bot-wait__actions">
              <Button variant="primary" icon="arrow-right" onClick={handleInvite}>
                Invite the bot to a server
              </Button>
              <Button variant="secondary" icon="copy" onClick={handleCopyInvite}>
                Copy invite link
              </Button>
              <Button variant="quiet" onClick={handleCheckNow} disabled={busy !== null}>
                {busy === "channels" ? "Checking…" : "Check now"}
              </Button>
            </div>
          </div>
        ) : null}

        {showMapping ? (
          <div className="bot-mapping">
            {" "}
            <Field
              label="Server"
              htmlFor="bot-guild"
              helpId="bot-guild-help"
              help="The bot must be a member of this server."
            >
              <select
                id="bot-guild"
                className="input"
                value={guildId}
                aria-describedby={
                  error?.where === "mapping" ? "bot-guild-help bot-error-mapping" : "bot-guild-help"
                }
                aria-invalid={error?.focusId === "bot-guild" || undefined}
                onChange={(event) => void selectGuild(event.target.value)}
              >
                {guilds.map((guild) => (
                  <option key={guild.id} value={guild.id}>
                    {guild.name}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Announcement channel"
              htmlFor="bot-announcement"
              helpId="bot-announcement-help"
              help="Round openings and deadlines. In a queue event: releases and deadlines."
            >
              <select
                id="bot-announcement"
                className="input"
                value={announcementId}
                aria-describedby={
                  error?.focusId === "bot-announcement"
                    ? "bot-announcement-help bot-error-mapping"
                    : sameChannel
                      ? "bot-announcement-help bot-channel-note"
                      : "bot-announcement-help"
                }
                aria-invalid={error?.focusId === "bot-announcement" || undefined}
                disabled={busy === "channels" || channels.length < 1}
                onChange={(event) => setAnnouncementId(event.target.value)}
              >
                {channels.map((channel) => (
                  <option key={channel.id} value={channel.id}>
                    #{channel.name}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Reveal channel"
              htmlFor="bot-reveal"
              helpId="bot-reveal-help"
              help="The album, credits, comments, and keepsakes."
            >
              <select
                id="bot-reveal"
                className="input"
                value={revealId}
                aria-describedby={
                  error?.focusId === "bot-announcement"
                    ? "bot-reveal-help bot-error-mapping"
                    : sameChannel
                      ? "bot-reveal-help bot-channel-note"
                      : revealInHost
                        ? "bot-reveal-help bot-reveal-host-note"
                        : "bot-reveal-help"
                }
                disabled={busy === "channels" || channels.length < 1}
                onChange={(event) => setRevealId(event.target.value)}
              >
                {channels.map((channel) => (
                  <option key={channel.id} value={channel.id}>
                    #{channel.name}
                  </option>
                ))}
              </select>
            </Field>
            {sameChannel ? (
              <p className="field-help bot-channel-note" id="bot-channel-note">
                The reveal will post in #{announcementName} too. A separate #reveal channel keeps it
                apart; you can change this later.
              </p>
            ) : null}
            {revealInHost ? (
              <p className="field-help bot-channel-note" id="bot-reveal-host-note">
                The reveal will post in the host channel, where participants cannot see it. Choose
                another reveal channel.
              </p>
            ) : null}
            <Field
              label="Host channel"
              htmlFor="bot-host"
              helpId="bot-host-help"
              help="Host channel for host alerts. Optional. When empty, alerts go to the announcement channel. The bot also keeps a short note there that says which computer runs it."
            >
              <select
                id="bot-host"
                className="input"
                value={hostId}
                aria-describedby={
                  revealInHost ? "bot-host-help bot-reveal-host-note" : "bot-host-help"
                }
                disabled={busy === "channels" || channels.length < 1}
                onChange={(event) => setHostId(event.target.value)}
              >
                <option value="">Not set (use announcements)</option>
                {channels.map((channel) => (
                  <option key={channel.id} value={channel.id}>
                    #{channel.name}
                  </option>
                ))}
              </select>
            </Field>
          </div>
        ) : null}

        {saved && !showMapping ? (
          <div className="bot-saved-map">
            <div>
              <span className="field-label">Server</span>
              <span className="field-help">{guildName || "Not selected"}</span>
            </div>
            <div>
              <span className="field-label">Announcement channel</span>
              <span className="field-help">
                {announcementName ? `#${announcementName}` : "Not selected"}
              </span>
            </div>
            <div>
              <span className="field-label">Reveal channel</span>
              <span className="field-help">{revealName ? `#${revealName}` : "Not selected"}</span>
            </div>
            <div>
              <span className="field-label">Host channel</span>
              <span className="field-help">
                {hostName ? `#${hostName}` : "Not set — alerts use the announcement channel"}
              </span>
            </div>
            <div className="bot-links">
              <Button variant="secondary" onClick={handleChangeMap} disabled={busy !== null}>
                {busy === "channels" ? "Loading channels…" : "Change server or channels"}
              </Button>
              <Button
                variant="quiet"
                onClick={() => {
                  setReplaceToken(true);
                  setError(null);
                  window.requestAnimationFrame(() => {
                    document.getElementById("bot-token")?.focus();
                  });
                }}
                disabled={busy !== null}
              >
                Paste a new key
              </Button>
            </div>
          </div>
        ) : null}

        {error?.where === "mapping" ? <ErrorNote error={error} /> : null}

        {keychainBlocked && error?.where !== "save" && (!saved || token.trim().length > 0) ? (
          <label className="bot-fallback">
            <input
              id="bot-fallback"
              type="checkbox"
              checked={sessionOnly}
              onChange={(event) => setSessionOnly(event.target.checked)}
            />
            <span>
              <strong>Use this session only</strong>
              <small>
                The key is stored only until you quit the app. The bot stops then. Add the key again
                after a restart.
              </small>
            </span>
          </label>
        ) : null}

        {saved && !editing && !mappingOpen ? (
          <div className="bot-test">
            {pickMember ? (
              <div className="field">
                <PersonPicker
                  id="bot-test-user"
                  label="Send a test direct message"
                  value={picked?.id ?? ""}
                  selected={picked}
                  onChange={setPicked}
                />
                <div className="header-actions">
                  <Button
                    variant="secondary"
                    icon="mail"
                    onClick={handleTestDm}
                    disabled={!picked || busy !== null}
                  >
                    {busy === "test" ? "Sending…" : "Send test"}
                  </Button>
                  {ownerName ? (
                    <Button
                      variant="quiet"
                      onClick={() => {
                        setPicking(false);
                        setPicked(null);
                        setError(null);
                      }}
                    >
                      Send to {ownerName}
                    </Button>
                  ) : null}
                </div>
              </div>
            ) : (
              <div className="field">
                <span className="field-label">Send a test direct message</span>
                <p className="field-help" id="bot-test-user-help">
                  {ownerName
                    ? `The test goes to you (${ownerName}), because you made the bot.`
                    : "The app does not know the bot owner. Choose a person in the server."}
                </p>
                <div className="bot-links">
                  {ownerName ? (
                    <Button
                      id="bot-test-user"
                      variant="secondary"
                      icon="mail"
                      describedBy="bot-test-user-help"
                      onClick={handleTestDm}
                      disabled={busy !== null}
                    >
                      {busy === "test" ? "Sending…" : "Send a test message (optional)"}
                    </Button>
                  ) : null}
                  <Button variant="secondary" onClick={() => setPicking(true)}>
                    Send to someone else
                  </Button>
                </div>
              </div>
            )}
            {error?.where === "test" ? <ErrorNote error={error} /> : null}
          </div>
        ) : null}

        {saved ? (
          <div className="bot-remove">
            <div>
              <span className="field-label">Remove this connection</span>
              <span className="field-help" id="bot-remove-help">
                {settings.tokenStorage === "session"
                  ? "Deletes the stored key for this session and the channel choices. "
                  : "Deletes the stored key and the channel choices. "}
                The bot goes offline and stops sending messages until you connect it again. Discord
                messages stay on Discord.
              </span>
            </div>
          </div>
        ) : null}

        {error?.where === "remove" ? <ErrorNote error={error} /> : null}

        {showSave && saveHelp ? (
          <p className="field-help" id="bot-save-help">
            {saveHelp}
          </p>
        ) : null}

        {notice ? (
          <div className={`bot-notice bot-notice--${notice.tone}`} role="status">
            <Icon name={notice.tone === "warn" ? "alert" : "check"} size={16} />
            <span>{notice.text}</span>
            {notice.action ? (
              <Button variant="secondary" onClick={notice.action.onClick} disabled={busy !== null}>
                {notice.action.label}
              </Button>
            ) : null}
          </div>
        ) : null}
        {/* The confirmation is a section of this dialog, never a second
            modal: Escape and Tab must have one owner. */}
        {repairOpen ? (
          <section className="bot-repair" aria-labelledby="bot-repair-title">
            <h3 id="bot-repair-title">Repair bot access?</h3>
            <p>
              The bot leaves the server. Then add it again with the invite link. The bot key and the
              channel choices stay.
            </p>
            {repairProblem ? (
              <p className="field-error" role="alert">
                {repairProblem}
              </p>
            ) : null}
            <div className="header-actions">
              <Button
                variant="secondary"
                onClick={() => setRepairOpen(false)}
                disabled={repairBusy}
              >
                Cancel
              </Button>
              <Button variant="danger" onClick={() => void confirmRepair()} disabled={repairBusy}>
                {repairBusy ? "Repairing…" : "Make the bot leave"}
              </Button>
            </div>
          </section>
        ) : null}
      </Dialog>
    </>
  );
}

function ErrorNote({ error }: { error: BotError }) {
  return (
    <p id={`bot-error-${error.where}`} className="field-error" role="alert" tabIndex={-1}>
      {error.message} <code>{error.code}</code>
    </p>
  );
}

function noChannelWarning(onRefresh: () => void): Notice {
  return {
    tone: "warn",
    text: "This server has no text channels that the bot can see. Create a text channel, then select Check for new servers.",
    action: { label: "Check for new servers", onClick: onRefresh },
  };
}

function channelDefaults(
  list: ChannelOption[],
  announcement: string,
  reveal: string,
): { announcementId: string; revealId: string } {
  const first = list.find((channel) => channel.id === announcement) ?? list[0];
  const second =
    list.find((channel) => channel.id === reveal) ??
    list.find((channel) => channel.id !== first?.id) ??
    first;
  return { announcementId: first?.id ?? "", revealId: second?.id ?? "" };
}

export function describeError(error: unknown, where: Where): BotError {
  const message = typeof error === "string" ? error : error instanceof Error ? error.message : "";
  const lower = message.toLowerCase();

  if (
    lower.includes("does not provide a keychain") ||
    lower.includes("keychain is not available") ||
    lower.includes("no keychain")
  ) {
    return {
      where,
      code: "MSW-BOT-002",
      message: "This computer does not provide a keychain.",
    };
  }
  if (lower.includes("keychain is locked") || lower.includes("keychain refused")) {
    return {
      where,
      code: "MSW-BOT-003",
      message: "The OS keychain is locked. Unlock it and try again.",
    };
  }
  if (lower.includes("no bot token is stored") || lower.includes("save the bot token")) {
    return {
      where: "token",
      code: "MSW-BOT-011",
      message: "No bot key is stored on this computer. Paste the bot key to connect Discord.",
    };
  }
  if (
    lower.includes("three-part") ||
    lower.includes("expected shape") ||
    lower.includes("token is empty") ||
    lower.includes("token is not valid") ||
    lower.includes("rejected the bot token")
  ) {
    return {
      where: "token",
      code: "MSW-BOT-001",
      message:
        "Discord rejected this key. Copy it again from the Bot tab in the Discord Developer Portal. Do not use the client secret.",
    };
  }
  if (lower.includes("shares no guild") || lower.includes("no mutual")) {
    if (where === "test") {
      return {
        where: "test",
        code: "MSW-BOT-006",
        message:
          "The bot and this person do not share a server. Choose a person in the server, or ask them to join the server.",
      };
    }
    return {
      where: "mapping",
      code: "MSW-BOT-004",
      message:
        "The bot is not in that server. Invite the bot to the server, then select Check for new servers.",
      focusId: "bot-guild",
    };
  }
  if (lower.includes("choose a server")) {
    return {
      where: "mapping",
      code: "MSW-BOT-004",
      message:
        "The bot is not in that server. Invite the bot to the server, then select Check for new servers.",
      focusId: "bot-guild",
    };
  }
  if (lower.includes("lacks access") || lower.includes("missing access")) {
    return {
      where: "mapping",
      code: "MSW-BOT-005",
      message:
        "Discord says the bot cannot use this server or these channels. Give the bot View Channel and Send Messages in the announcement and reveal channels. If that does not work, kick the bot and invite it again.",
      focusId: "bot-announcement",
    };
  }
  if (lower.includes("announcement channel") || lower.includes("reveal channel")) {
    return {
      where: "mapping",
      code: "MSW-BOT-005",
      message: "Choose a text channel that the bot can see.",
      focusId: "bot-announcement",
    };
  }
  if (lower.includes("does not exist") || lower.includes("unknown user")) {
    return {
      where: "test",
      code: "MSW-BOT-007",
      message: "Discord does not know this person. Choose someone else and send the test.",
    };
  }
  if (lower.includes("direct message") || lower.includes("dmclosed") || lower.includes("blocked")) {
    return {
      where: "test",
      code: "MSW-BOT-006",
      message:
        "The person blocks direct messages from server members. Ask them to allow direct messages and send the test again.",
    };
  }
  if (lower.includes("user id") || lower.includes("snowflake") || lower.includes("bot owner")) {
    return {
      where: "test",
      code: "MSW-BOT-007",
      message: "Choose a person in the server and send the test again.",
    };
  }
  if (lower.includes("rate-limited") || lower.includes("rate limited")) {
    return {
      where,
      code: "MSW-BOT-008",
      message: "Discord asked the app to slow down. Wait one minute and try again.",
    };
  }
  if (
    lower.includes("transport") ||
    lower.includes("timed out") ||
    lower.includes("did not answer")
  ) {
    return {
      where,
      code: "MSW-BOT-009",
      message: "Discord did not answer. Check the internet connection and try again.",
    };
  }
  return {
    where,
    code: "MSW-BOT-099",
    message: "The setup request failed. Check the connection and try again.",
  };
}
