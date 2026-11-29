import { useCallback, useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  BotPreview,
  ChannelOption,
  GuildOption,
  HostSettings,
  MemberOption,
} from "../types";
import {
  clearBotSetup,
  isDemoMode,
  loadBotChannels,
  loadBotGuilds,
  loadBotMembers,
  saveBotSetup,
  sendBotTestDm,
  validateBotToken,
} from "../data/client";
import { demoBotPreview, demoChannels, demoGuilds } from "../data/demo";
import { Button, Dialog, Field } from "../components";
import { Icon } from "../icons";

type Busy = "validate" | "channels" | "save" | "clear" | "test" | null;
type Where = "token" | "mapping" | "save" | "test" | "remove";

type BotError = {
  where: Where;
  code: string;
  message: string;
  focusId?: string;
};

type Notice = {
  tone: "ok" | "warn";
  text: string;
};

const PORTAL_URL = "https://discord.com/developers/applications";
/** The app asks Discord for new servers this often while step 3 is open. */
const POLL_MS = 4000;
/** After refused searches, the app waits at most this long. */
const MAX_POLL_MS = 60000;

/** The Bot page of one application in the Discord Developer Portal. */
export function botPageUrl(applicationId: string | undefined): string {
  return applicationId ? `${PORTAL_URL}/${applicationId}/bot` : PORTAL_URL;
}

/**
 * The password store that keeps the token. The keyring crate uses the
 * Credential Manager on Windows, the Keychain on macOS, and the Secret
 * Service on Linux.
 */
export function tokenStoreName(userAgent: string): string {
  if (/Windows/i.test(userAgent)) {
    return "Windows Credential Manager";
  }
  if (/Macintosh|Mac OS X/i.test(userAgent)) {
    return "the macOS Keychain";
  }
  return "the Linux Secret Service";
}

/** Waiting longer than this shows the admin route for the invite. */
const STILL_WAITING_MS = 60000;

/**
 * A local check before the app sends the token to Discord. It names the
 * value that people often copy by mistake.
 */
export function tokenShapeProblem(value: string): string | null {
  const token = value.trim();
  if (/^\d{17,20}$/.test(token)) {
    return "This is the Application ID, not the token. Copy the token from the Bot page, under Token.";
  }
  if (/^[0-9a-f]{64}$/i.test(token)) {
    return "This is the Public Key, not the token. Copy the token from the Bot page, under Token.";
  }
  if (/^[A-Za-z0-9_-]{32}$/.test(token)) {
    return "This looks like the Client Secret. Copy the token from the Bot page, under Token.";
  }
  const parts = token.split(".");
  if (
    token.length < 20 ||
    parts.length !== 3 ||
    parts.some((part) => part.length === 0) ||
    !/^[A-Za-z0-9._-]+$/.test(token)
  ) {
    return "This is not a bot token. On the Bot page, select Reset Token, then Copy, and paste it here.";
  }
  return null;
}

const DEMO_ERRORS: Record<string, BotError> = {
  token: {
    where: "token",
    code: "MSW-BOT-001",
    message:
      "Discord does not accept this token. It can be old or cut short. On the Bot page, select Reset Token again and paste the new token.",
    focusId: "bot-token",
  },
  secret: {
    where: "token",
    code: "MSW-BOT-001",
    message:
      "This looks like the Client Secret. Copy the token from the Bot page, under Token.",
    focusId: "bot-token",
  },
  grant: codeGrantError(),
  perm: {
    where: "mapping",
    code: "MSW-BOT-014",
    message:
      "The bot cannot post in #swap-reveal. Select the gear (Edit Channel) next to #swap-reveal → Permissions. Add Monsquaz Bot (Add members or roles, or + under Advanced permissions). Allow View Channel and Send Messages.",
    focusId: "bot-reveal",
  },
  test: {
    where: "test",
    code: "MSW-BOT-006",
    message:
      "The person blocks direct messages from server members. Ask them to allow direct messages and send the test again.",
    focusId: "bot-test-user",
  },
  keychain: {
    where: "save",
    code: "MSW-BOT-002",
    message:
      "This computer does not provide a keychain. Select Use this session only to continue.",
  },
};

function codeGrantError(): BotError {
  return {
    where: "token",
    code: "MSW-BOT-013",
    message:
      "Turn off Requires OAuth2 Code Grant on the Bot page. Discord blocks the invite while it is on. Select Save Changes in Discord, then select Check the Bot page again.",
  };
}

export function BotSetupDialog({
  settings,
  lockReason,
  onClose,
  onSaved,
  onSetUpEvent,
}: {
  settings: HostSettings;
  lockReason: "foreign" | "lost" | "free" | "unknown" | null;
  onClose: () => void;
  onSaved: (settings: HostSettings) => void;
  /** Closes the dialog and opens the event setup. */
  onSetUpEvent: () => void;
}) {
  const startBlocked =
    lockReason === "foreign" ||
    lockReason === "lost" ||
    lockReason === "unknown";
  // Only a known foreign or lost lock stops a save. An unreadable lock still
  // warns, but it must not block setup: saving stores a local keychain token,
  // and the start path claims the writer anyway.
  const saveBlocked = lockReason === "foreign" || lockReason === "lost";
  const lockHelp =
    lockReason === "foreign"
      ? "Another computer holds the bot lock. Close this window, then choose Check bot lock or Take over in Backups and restore."
      : lockReason === "lost"
        ? "Another computer took over. Close this window, choose Check bot lock, then reconnect after the lock is free."
        : lockReason === "unknown"
          ? "The app could not read the bot lock status. Close this window, then choose Check bot lock."
          : null;
  const demo = isDemoMode();
  const demoParams = new URLSearchParams(demo ? window.location.search : "");
  const demoKey = demoParams.get("botError");
  // Demo states that start before the save.
  const demoUnsaved =
    demoKey !== null &&
    [
      "token",
      "secret",
      "grant",
      "wait",
      "waitlong",
      "map",
      "private",
      "perm",
      "keychain",
    ].includes(demoKey);
  const demoToken = "aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbb.ccccccccccccccccccccccccc";
  const demoPreview: BotPreview | null =
    demoKey === "token" || demoKey === "secret"
      ? null
      : demoKey === "grant"
        ? { ...demoBotPreview, requiresCodeGrant: true }
        : demo && (settings.botConfigured || demoUnsaved)
          ? {
              ...demoBotPreview,
              membersIntent: demoParams.get("botIntent") === "on",
            }
          : null;
  const demoMapped =
    demoPreview !== null &&
    demoKey !== "grant" &&
    demoKey !== "wait" &&
    demoKey !== "waitlong";
  const demoChannelList =
    demoKey === "private"
      ? demoChannels.map((channel, index) =>
          index === 1 ? { ...channel, private: true } : channel,
        )
      : demoChannels;
  const [token, setToken] = useState(
    demoKey === "secret"
      ? "kxbsDRU5aQ1x7cR8mZ2pV4tN9wE3yH6b"
      : demoUnsaved
        ? demoToken
        : "",
  );
  const [validatedToken, setValidatedToken] = useState(
    demoUnsaved
      ? demoKey === "secret"
        ? "kxbsDRU5aQ1x7cR8mZ2pV4tN9wE3yH6b"
        : demoToken
      : "",
  );
  const latestToken = useRef(token);
  const [preview, setPreview] = useState<BotPreview | null>(demoPreview);
  const [guilds, setGuilds] = useState<GuildOption[]>(
    demoMapped ? demoGuilds : [],
  );
  const [channels, setChannels] = useState<ChannelOption[]>(
    demoMapped ? demoChannelList : [],
  );
  const [guildId, setGuildId] = useState(
    settings.guildId || (demoMapped ? demoGuilds[0].id : ""),
  );
  // The demo picks the channels only for the states that warn about them.
  const demoPicked = demoKey === "private" || demoKey === "perm";
  const [announcementId, setAnnouncementId] = useState(
    settings.announcementChannelId || (demoPicked ? demoChannels[0].id : ""),
  );
  const [revealId, setRevealId] = useState(
    settings.revealChannelId || (demoPicked ? demoChannels[1].id : ""),
  );
  const [hostId, setHostId] = useState(settings.hostChannelId);
  const [ownerName, setOwnerName] = useState(settings.botOwnerName ?? "");
  // The test goes to the bot owner unless the host picks someone else.
  const [picking, setPicking] = useState(false);
  const [members, setMembers] = useState<MemberOption[] | null>(null);
  const [memberId, setMemberId] = useState("");
  const pickMember = picking || !ownerName;
  const [busy, setBusy] = useState<Busy>(null);
  const [error, setError] = useState<BotError | null>(
    demoKey ? (DEMO_ERRORS[demoKey] ?? null) : null,
  );
  const [notice, setNotice] = useState<Notice | null>(
    demoKey === "saved"
      ? savedNotice("keychain")
      : demoKey === "map"
        ? {
            tone: "ok",
            text: "Choose the server and two channels, then select Save connection.",
          }
        : null,
  );
  const [sessionOnly, setSessionOnly] = useState(false);
  const [keychainBlocked, setKeychainBlocked] = useState(
    demoKey === "keychain",
  );
  const [linkCopied, setLinkCopied] = useState(false);
  const [stillWaiting, setStillWaiting] = useState(demoKey === "waitlong");
  // After a save in this window, the next step is the event setup.
  const [savedNow, setSavedNow] = useState(demoKey === "saved");
  const [saved, setSaved] = useState(settings.botConfigured && !demoUnsaved);
  // A saved connection can change its server or channels with the stored
  // token. The window never holds that token.
  const [changing, setChanging] = useState(false);
  // A new token replaces the saved one, for example after Reset Token.
  const [replacing, setReplacing] = useState(false);
  const [justSaved, setJustSaved] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  // The demo opens the confirm after the first render, so its portal mounts
  // above the parent dialog, as after a click.
  useEffect(() => {
    if (demoKey === "confirm") {
      setConfirmClear(true);
    }
  }, [demoKey]);
  useEffect(() => {
    if (justSaved) {
      document.getElementById("bot-set-up-event")?.focus();
      setJustSaved(false);
    }
  }, [justSaved]);

  const pasted = token.trim();
  // An absent token makes the backend use the stored one.
  const tokenArg = pasted || undefined;
  const editing = !saved || changing || replacing;
  const tokenSteps = !saved || replacing;
  const connected = preview !== null && !preview.requiresCodeGrant;
  const membersIntent = preview?.membersIntent ?? false;

  // A saved connection reads the bot settings with the stored token, so the
  // test step knows whether the member picker can work.
  const refreshSaved = useCallback(async () => {
    try {
      setPreview(await validateBotToken());
    } catch {
      // The test to the owner still works without the preview.
    }
  }, []);
  useEffect(() => {
    if (saved && !demo && preview?.applicationId === undefined) {
      void refreshSaved();
    }
    // Run once per dialog open.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const testReady = saved && !editing;
  useEffect(() => {
    if (!testReady || !pickMember || !membersIntent || members !== null) {
      return;
    }
    let live = true;
    loadBotMembers().then(
      (list) => live && setMembers(list),
      (nextError) => {
        if (live) {
          setMembers([]);
          setError(describeError(nextError, "test"));
        }
      },
    );
    return () => {
      live = false;
    };
  }, [testReady, pickMember, membersIntent, members]);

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

  const fetchChannels = useCallback(
    async (nextGuildId: string, source: string | undefined) => {
      const list = await loadBotChannels(source, nextGuildId);
      setChannels(list);
      // PICK: only a stored choice comes back. The host picks new channels.
      const announcement = list.find(
        (channel) => channel.id === settings.announcementChannelId,
      );
      const reveal = list.find(
        (channel) => channel.id === settings.revealChannelId,
      );
      setAnnouncementId(announcement?.id ?? "");
      setRevealId(reveal?.id ?? "");
      setHostId(
        list.some((channel) => channel.id === settings.hostChannelId)
          ? settings.hostChannelId
          : "",
      );
      return list;
    },
    [
      settings.announcementChannelId,
      settings.revealChannelId,
      settings.hostChannelId,
    ],
  );

  // The poll reads the latest choices through refs, not through a stale
  // closure.
  const guildIdRef = useRef(guildId);
  guildIdRef.current = guildId;
  const guildKeyRef = useRef(guilds.map((guild) => guild.id).join());
  const channelCountRef = useRef(channels.length);
  channelCountRef.current = channels.length;

  const applyGuilds = useCallback(
    async (list: GuildOption[], source: string | undefined) => {
      const key = list.map((guild) => guild.id).join();
      const changed = key !== guildKeyRef.current;
      guildKeyRef.current = key;
      if (changed) {
        setGuilds(list);
      }
      if (list.length === 0) {
        setGuildId("");
        setChannels([]);
        setAnnouncementId("");
        setRevealId("");
        setHostId("");
        return;
      }
      const current = list.find((guild) => guild.id === guildIdRef.current);
      if (current && !changed && channelCountRef.current >= 2) {
        return;
      }
      const next =
        current ??
        list.find((guild) => guild.id === settings.guildId) ??
        list[0];
      setGuildId(next.id);
      guildIdRef.current = next.id;
      const found = await fetchChannels(next.id, source);
      setNotice(
        found.length < 2
          ? channelWarning(found.length)
          : list.length === 1
            ? {
                tone: "ok",
                text: `The bot is in ${next.name}. Choose two channels, then select Save connection.`,
              }
            : {
                tone: "ok",
                text: "Choose the server and two channels, then select Save connection.",
              },
      );
    },
    [fetchChannels, settings.guildId],
  );

  const handleValidate = useCallback(
    async (value: string | undefined) => {
      setBusy("validate");
      setError(null);
      setNotice(null);
      let where: Where = "token";
      try {
        const nextPreview = await validateBotToken(value);
        if (value !== undefined && latestToken.current.trim() !== value) {
          return;
        }
        setValidatedToken(value ?? "");
        setPreview(nextPreview);
        if (nextPreview.requiresCodeGrant) {
          setError(codeGrantError());
          return;
        }
        where = "mapping";
        await applyGuilds(await loadBotGuilds(value), value);
      } catch (nextError) {
        setError(describeError(nextError, where));
      } finally {
        setBusy(null);
      }
    },
    [applyGuilds],
  );

  // Step 2 checks the token by itself: on paste, or after typing stops.
  useEffect(() => {
    latestToken.current = token;
    if (!pasted || pasted === validatedToken) {
      return;
    }
    const timer = window.setTimeout(() => {
      const problem = tokenShapeProblem(pasted);
      if (problem) {
        setError({
          where: "token",
          code: "MSW-BOT-001",
          message: problem,
          focusId: "bot-token",
        });
        return;
      }
      void handleValidate(pasted);
    }, 300);
    return () => window.clearTimeout(timer);
  }, [token, pasted, validatedToken, handleValidate]);

  // Step 3 waits for the bot to join a server. No Refresh click. The search
  // stops when a server is found, and waits longer after a refused search.
  const [pollDelay, setPollDelay] = useState(POLL_MS);
  const [pollRound, setPollRound] = useState(0);
  const [discordBusy, setDiscordBusy] = useState(false);
  const polling =
    connected && editing && busy === null && !demo && guilds.length === 0;
  useEffect(() => {
    if (!polling) {
      setDiscordBusy(false);
      setPollDelay(POLL_MS);
      return;
    }
    let live = true;
    const timer = window.setTimeout(() => {
      loadBotGuilds(tokenArg).then(
        (list) => {
          if (!live) {
            return;
          }
          setDiscordBusy(false);
          setPollDelay(POLL_MS);
          setPollRound((round) => round + 1);
          void applyGuilds(list, tokenArg).catch(() => undefined);
        },
        () => {
          if (!live) {
            return;
          }
          setDiscordBusy(true);
          setPollDelay((delay) => Math.min(delay * 2, MAX_POLL_MS));
          setPollRound((round) => round + 1);
        },
      );
    }, pollDelay);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [polling, pollDelay, pollRound, tokenArg, applyGuilds]);

  // After a minute without a server, show the admin route.
  const waiting = connected && editing && guilds.length === 0;
  useEffect(() => {
    if (!waiting) {
      setStillWaiting(false);
      return;
    }
    if (demo) {
      return;
    }
    const timer = window.setTimeout(
      () => setStillWaiting(true),
      STILL_WAITING_MS,
    );
    return () => window.clearTimeout(timer);
  }, [waiting, demo]);

  const canSave =
    !saveBlocked &&
    error?.where !== "token" &&
    (pasted.length > 0 || changing) &&
    (connected || changing) &&
    guilds.length > 0 &&
    channels.length >= 2 &&
    guildId.length > 0 &&
    announcementId.length > 0 &&
    revealId.length > 0 &&
    announcementId !== revealId &&
    (!keychainBlocked || sessionOnly) &&
    busy === null;

  const busyLabel =
    busy === "validate"
      ? "Checking the bot token."
      : busy === "channels"
        ? "Loading the server channels."
        : busy === "save"
          ? "Saving the connection and checking the channel permissions."
          : busy === "clear"
            ? "Removing the connection."
            : busy === "test"
              ? "Sending the test message."
              : "";

  const saveHelp = startBlocked
    ? lockHelp
    : !changing && pasted.length === 0
      ? "Paste the bot token in step 2."
      : !connected && !changing
        ? "Fix the token problem in step 2."
        : guilds.length === 0
          ? "Add the bot to a server in step 3."
          : !announcementId || !revealId
            ? "Choose two text channels that the bot can see."
            : announcementId === revealId
              ? "Choose two different channels for announcements and the reveal."
              : "";

  function keepFocusInDialog() {
    document.getElementById("bot-setup-intro")?.focus();
  }

  const guildName =
    guilds.find((guild) => guild.id === guildId)?.name ?? settings.guildName;
  const announcementName =
    channels.find((channel) => channel.id === announcementId)?.name ??
    settings.announcementChannelName;
  const revealName =
    channels.find((channel) => channel.id === revealId)?.name ??
    settings.revealChannelName;
  const hostName = hostId
    ? (channels.find((channel) => channel.id === hostId)?.name ??
      settings.hostChannelName)
    : "";

  async function selectGuild(nextGuildId: string) {
    setGuildId(nextGuildId);
    setBusy("channels");
    setError(null);
    setNotice(null);
    try {
      const list = await fetchChannels(nextGuildId, tokenArg);
      if (list.length < 2) {
        setNotice(channelWarning(list.length));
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

  async function startChange() {
    setChanging(true);
    setError(null);
    setNotice(null);
    setBusy("channels");
    try {
      if (!preview?.applicationId) {
        setPreview(await validateBotToken());
      }
      await applyGuilds(await loadBotGuilds(), undefined);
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
        token: pasted,
        guildId,
        announcementChannelId: announcementId,
        revealChannelId: revealId,
        hostChannelId: hostId,
        allowSessionOnly: sessionOnly,
      });
      setSaved(true);
      setSavedNow(true);
      setChanging(false);
      setReplacing(false);
      setJustSaved(true);
      setOwnerName(nextSettings.botOwnerName ?? "");
      setToken("");
      setValidatedToken("");
      setNotice(savedNotice(nextSettings.tokenStorage));
      onSaved(nextSettings);
    } catch (nextError) {
      const nextErrorInfo = describeError(nextError, "save");
      const message = nextErrorInfo.message.toLowerCase();
      if (message.includes("keychain")) {
        setKeychainBlocked(true);
      }
      if (
        message.includes("channel") ||
        message.includes("server") ||
        message.includes("invite")
      ) {
        nextErrorInfo.where = "mapping";
      }
      if (nextErrorInfo.code === "MSW-BOT-014") {
        nextErrorInfo.focusId = nextErrorInfo.message.startsWith(
          `The bot cannot post in #${revealName}.`,
        )
          ? "bot-reveal"
          : "bot-announcement";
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
      const result = await sendBotTestDm(pickMember ? memberId : undefined);
      const name =
        result.recipient ||
        members?.find((member) => member.id === memberId)?.name ||
        ownerName;
      setNotice(
        demo
          ? {
              tone: "ok",
              text: "Test preview: this build does not send a message.",
            }
          : { tone: "ok", text: `Test message sent to ${name}.` },
      );
    } catch (nextError) {
      setError(describeError(nextError, "test"));
    } finally {
      setBusy(null);
    }
  }

  function requestRemove() {
    keepFocusInDialog();
    setConfirmClear(true);
    window.requestAnimationFrame(() => {
      document.getElementById("bot-confirm-remove")?.focus();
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
    setChanging(false);
    setReplacing(false);
    setPreview(null);
    setGuilds([]);
    guildKeyRef.current = "";
    setChannels([]);
    setGuildId("");
    setAnnouncementId("");
    setRevealId("");
    setHostId("");
    setToken("");
    setValidatedToken("");
    setOwnerName("");
    setPicking(false);
    setMembers(null);
    setMemberId("");
    setConfirmClear(false);
    setKeychainBlocked(false);
    setSessionOnly(false);
    setError(null);
    onSaved(nextSettings);
    window.requestAnimationFrame(() => {
      document.getElementById("bot-token")?.focus();
    });
  }

  async function openLink(url: string, where: Where, focusId?: string) {
    try {
      await openUrl(url);
      return true;
    } catch {
      setError({
        where,
        code: "MSW-BOT-010",
        message: `The browser did not open. Copy this link into a browser: ${url}`,
        focusId,
      });
      return false;
    }
  }

  async function handleInvite() {
    if (!preview?.inviteUrl) {
      return;
    }
    try {
      await openUrl(preview.inviteUrl);
      setError(null);
    } catch {
      setError({
        where: "mapping",
        code: "MSW-BOT-010",
        message:
          "The browser did not open. Select Copy link and paste the link into a browser.",
        focusId: "bot-invite-url",
      });
    }
  }

  async function copyText(text: string) {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // The text stays on screen for a manual copy.
    }
  }

  async function copyInvite() {
    if (!preview?.inviteUrl) {
      return;
    }
    try {
      await navigator.clipboard.writeText(preview.inviteUrl);
      setLinkCopied(true);
    } catch {
      const field = document.getElementById(
        "bot-invite-url",
      ) as HTMLInputElement | null;
      field?.focus();
      field?.select();
    }
  }

  const botPage = botPageUrl(preview?.applicationId);
  const bot = preview ? botName(preview.identity) : "your bot";
  const privateChannels = [announcementId, revealId, hostId]
    .filter((id, index, ids) => id && ids.indexOf(id) === index)
    .map((id) => channels.find((channel) => channel.id === id))
    .filter((channel) => channel?.private);
  const tokenChecked = preview !== null && pasted === validatedToken;
  // Step 3 shows its own notices next to the server and channels.
  const stepThree = editing && (connected || changing);

  const mappingError =
    error?.where === "mapping" ? (
      <>
        <ErrorNote error={error} />
        {error.code === "MSW-BOT-014" ? (
          <>
            <div className="bot-links">
              <Button
                variant="secondary"
                onClick={() => void handleSave()}
                disabled={!canSave}
              >
                Check again
              </Button>
              <Button
                variant="secondary"
                onClick={() => void copyText(error.message)}
              >
                Copy message
              </Button>
            </div>
            <p className="field-help">
              No permission to change the channel? Send this message to an
              admin.
            </p>
          </>
        ) : null}
      </>
    ) : null;
  // Step 3: the invite first; once the bot is in a server, the channels first.
  const invitePart = (
    <>
      <p className="field-help" id="bot-invite-help">
        Select Add to server. Choose your server and select Continue. Check the
        permissions and select Authorize. Discord can ask you to prove you are
        human.
      </p>
      <p className="field-help">
        The bot can read and post messages, attach files, and use private
        threads. It cannot ban, kick, or change the server.
      </p>
      {preview?.inviteUrl ? (
        <>
          <div className="bot-links">
            <Button
              variant={guilds.length === 0 ? "primary" : "secondary"}
              icon="arrow-right"
              describedBy="bot-invite-help"
              onClick={handleInvite}
            >
              {guilds.length === 0 ? "Add to server" : "Add to another server"}
            </Button>
          </div>
          <p className="field-help">
            Your server is not in Discord's list? You need Manage Server. Select
            Copy link and send the link to an admin.
          </p>
          {guilds.length === 0 && busy !== "validate" ? (
            <p className="bot-notice bot-notice--warn" role="status">
              <Icon name="clock" size={16} />
              {discordBusy
                ? "Discord is busy. The app tries again."
                : stillWaiting
                  ? "Still waiting? If you used the install link in the Discord Portal, use Add to server here instead. Or send the link to an admin."
                  : "Waiting for the bot to join a server. This window updates by itself."}
            </p>
          ) : null}
          <Field
            label="Bot invite link"
            htmlFor="bot-invite-url"
            helpId="bot-invite-url-help"
            help="This window updates when the bot joins."
          >
            <div className="bot-token-row">
              <input
                id="bot-invite-url"
                className="input bot-invite-url"
                readOnly
                value={preview.inviteUrl}
                aria-describedby="bot-invite-url-help"
                onFocus={(event) => event.currentTarget.select()}
              />
              <Button variant="secondary" onClick={() => void copyInvite()}>
                Copy link
              </Button>
            </div>
          </Field>
          {linkCopied ? (
            <p className="field-help" role="status">
              Link copied.
            </p>
          ) : null}
        </>
      ) : null}
    </>
  );
  const mappingPart = (
    <>
      {notice ? <NoticeLine notice={notice} /> : null}

      {guilds.length > 0 ? (
        <div className="bot-mapping">
          {guilds.length === 1 ? (
            <div className="field">
              <span className="field-label">Server</span>
              <span className="field-help" id="bot-guild">
                {guilds[0].name}
              </span>
            </div>
          ) : (
            <Field
              label="Server"
              htmlFor="bot-guild"
              helpId="bot-guild-help"
              help="The bot is in each of these servers."
            >
              <select
                id="bot-guild"
                className="input"
                value={guildId}
                aria-describedby={
                  error?.where === "mapping"
                    ? "bot-guild-help bot-error-mapping"
                    : "bot-guild-help"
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
          )}

          <Field
            label="Announcement channel"
            htmlFor="bot-announcement"
            helpId="bot-announcement-help"
            help="Round openings, deadlines, and a note when the schedule stays the same."
          >
            <select
              id="bot-announcement"
              className="input"
              value={announcementId}
              aria-describedby={
                announcementId === revealId
                  ? "bot-announcement-help bot-channel-error"
                  : error?.focusId === "bot-announcement"
                    ? "bot-announcement-help bot-error-mapping"
                    : "bot-announcement-help"
              }
              aria-invalid={
                error?.focusId === "bot-announcement" ||
                (announcementId.length > 0 && announcementId === revealId) ||
                undefined
              }
              disabled={busy === "channels" || channels.length < 2}
              onChange={(event) => setAnnouncementId(event.target.value)}
            >
              <option value="" disabled>
                Choose a channel
              </option>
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
            help="The album, credits, comments, and downloads to keep."
          >
            <select
              id="bot-reveal"
              className="input"
              value={revealId}
              aria-describedby={
                announcementId === revealId
                  ? "bot-reveal-help bot-channel-error"
                  : error?.focusId === "bot-reveal"
                    ? "bot-reveal-help bot-error-mapping"
                    : "bot-reveal-help"
              }
              aria-invalid={
                error?.focusId === "bot-reveal" ||
                (revealId.length > 0 && announcementId === revealId) ||
                undefined
              }
              disabled={busy === "channels" || channels.length < 2}
              onChange={(event) => setRevealId(event.target.value)}
            >
              <option value="" disabled>
                Choose a channel
              </option>
              {channels.map((channel) => (
                <option key={channel.id} value={channel.id}>
                  #{channel.name}
                </option>
              ))}
            </select>
          </Field>

          <Field
            label="Host channel"
            htmlFor="bot-host"
            helpId="bot-host-help"
            help="Optional. A private channel where the bot sends alerts to you."
          >
            <select
              id="bot-host"
              className="input"
              value={hostId}
              aria-describedby="bot-host-help"
              disabled={busy === "channels" || channels.length < 2}
              onChange={(event) => setHostId(event.target.value)}
            >
              <option value="">Same as announcements</option>
              {channels.map((channel) => (
                <option key={channel.id} value={channel.id}>
                  #{channel.name}
                </option>
              ))}
            </select>
          </Field>

          {announcementId && announcementId === revealId ? (
            <p className="field-error" id="bot-channel-error" role="alert">
              Choose two different channels for announcements and the reveal.
            </p>
          ) : null}
        </div>
      ) : null}
      {privateChannels.map((channel) => (
        <p
          key={channel?.id}
          className="bot-notice bot-notice--warn"
          role="status"
        >
          <Icon name="alert" size={16} />#{channel?.name} is private. Before you
          save, select the gear (Edit Channel) next to #{channel?.name} →
          Permissions. Add {bot} (Add members or roles, or + under Advanced
          permissions). Allow View Channel and Send Messages.
        </p>
      ))}
      {mappingError}
      {guilds.length > 0 ? (
        <p className="field-help">
          When you save, the app checks that the bot can post in both channels.
        </p>
      ) : null}
      {guilds.length > 0 && settings.dmFallback ? (
        <p className="field-help">
          If a person blocks direct messages, the bot opens a private thread
          that only that person and the moderators can see. To turn this off,
          open Settings → Discord connection.
        </p>
      ) : null}
    </>
  );

  return (
    <Dialog
      title="Connect the Discord bot"
      labelledBy="bot-setup-title"
      initialFocusId={
        // The private-channel demo opens at the channel that it warns about.
        demoKey === "private"
          ? "bot-reveal"
          : savedNow
            ? "bot-set-up-event"
            : error?.where === "token" || (saved && replacing)
              ? "bot-token"
              : !saved
                ? demoUnsaved
                  ? "bot-token"
                  : "bot-open-portal"
                : "bot-test-user"
      }
      onClose={onClose}
      footer={
        editing ? (
          <>
            <Button
              variant="secondary"
              onClick={
                saved
                  ? () => {
                      setChanging(false);
                      setReplacing(false);
                      setToken("");
                      setValidatedToken("");
                      setError(null);
                    }
                  : onClose
              }
            >
              Cancel
            </Button>
            <Button
              // While the bot joins, Add to server is the one primary action.
              variant={waiting ? "secondary" : "primary"}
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
        ) : savedNow ? (
          <>
            <Button variant="secondary" onClick={onClose}>
              Close
            </Button>
            <Button
              id="bot-set-up-event"
              variant="primary"
              icon="arrow-right"
              onClick={onSetUpEvent}
            >
              Set up the event
            </Button>
          </>
        ) : (
          <Button variant="secondary" onClick={onClose}>
            Done
          </Button>
        )
      }
    >
      <p className="dialog__copy" id="bot-setup-intro" tabIndex={-1}>
        {savedNow
          ? "Your bot is connected. Next, set up your event."
          : saved
            ? "Your bot is connected. Send a test message to check that it can reach you."
            : "Monsquaz Swap uses a bot that you own. You make it once on Discord. It takes about 5 minutes."}
      </p>
      {saved ? null : (
        <p className="field-help">
          To add the bot, you need Manage Server on your Discord server. If you
          do not have it, an admin can add the bot for you. You also need two
          text channels, for example #swap-news and #swap-reveal. Make them in
          Discord first.
        </p>
      )}
      <p className="visually-hidden" role="status">
        {busyLabel}
      </p>
      {lockHelp ? (
        <div className="warning warning--warn" role="status">
          <Icon name="lock" size={18} />
          <div>
            <p>{lockHelp}</p>
          </div>
        </div>
      ) : null}

      {error?.where === "save" ? <ErrorNote error={error} /> : null}

      {tokenSteps ? (
        <section className="bot-step" aria-labelledby="bot-step-1">
          <h3 className="field-label" id="bot-step-1">
            1. Make a bot on Discord
          </h3>
          {connected && tokenChecked ? (
            <p className="field-help">Done.</p>
          ) : (
            <>
              <div className="bot-links">
                <Button
                  id="bot-open-portal"
                  variant="secondary"
                  icon="arrow-right"
                  onClick={() => void openLink(PORTAL_URL, "token")}
                >
                  Open the Developer Portal
                </Button>
              </div>
              <p className="field-help">
                Log in with your Discord account if the browser asks.
              </p>
              <ol className="bot-guide">
                <li>
                  In the Developer Portal, select{" "}
                  <strong>New Application</strong>. Type a name. Server members
                  see this name.
                </li>
                <li>
                  Tick the box to accept the terms. Select{" "}
                  <strong>Create</strong>.
                </li>
                <li>
                  In the left menu, select <strong>Bot</strong>.
                </li>
                <li>
                  Under <strong>Token</strong>, select{" "}
                  <strong>Reset Token</strong>. Your bot is new, so Reset Token
                  is safe. It makes the first token.
                </li>
                <li>
                  Select <strong>“Yes, do it!”</strong>. Discord can ask for
                  your password or 2FA code.
                </li>
                <li>
                  Select <strong>Copy</strong>. Paste the token here straight
                  away. If you lose it, select Reset Token again.
                </li>
              </ol>
              <p className="field-help">
                Copy the token from the Bot page. The Client Secret and the
                Public Key do not work.
              </p>
              <p className="field-help">
                Leave the switches on the Bot page as they are.
              </p>
              <details className="bot-optional">
                <summary>Optional: stop other people adding your bot</summary>
                <p className="field-help">
                  You can skip this. To stop other people adding your bot, turn
                  off <strong>Public Bot</strong> on the Bot page. If Discord
                  shows an error, open <strong>Installation</strong>, set{" "}
                  <strong>Install Link</strong> to <strong>None</strong>, and
                  save first.
                </p>
              </details>
            </>
          )}
        </section>
      ) : null}

      {tokenSteps ? (
        <section className="bot-step" aria-labelledby="bot-step-2">
          <h3 className="field-label" id="bot-step-2">
            2. Paste the token
          </h3>
          <Field
            label="Bot token"
            htmlFor="bot-token"
            helpId="bot-token-help"
            help="The app checks the token when you paste it."
          >
            <input
              id="bot-token"
              className="input"
              type="password"
              value={token}
              placeholder="Paste the bot token"
              autoComplete="off"
              spellCheck={false}
              aria-describedby={
                error?.where === "token"
                  ? "bot-token-help bot-error-token"
                  : "bot-token-help"
              }
              aria-invalid={error?.where === "token" || undefined}
              onChange={(event) => {
                const value = event.target.value;
                setToken(value);
                if (value.trim() !== validatedToken) {
                  setPreview(null);
                  setGuilds([]);
                  guildKeyRef.current = "";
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
          </Field>
          {busy === "validate" ? (
            <p className="field-help" role="status">
              Checking the token…
            </p>
          ) : null}
          {error?.where === "token" ? (
            <>
              <ErrorNote error={error} />
              {error.code === "MSW-BOT-013" ? (
                <div className="bot-links">
                  <Button
                    variant="secondary"
                    icon="arrow-right"
                    onClick={() => void openLink(botPage, "token")}
                  >
                    Open the Bot page
                  </Button>
                  <Button
                    variant="secondary"
                    onClick={() => void handleValidate(pasted)}
                    disabled={busy !== null}
                  >
                    Check the Bot page again
                  </Button>
                </div>
              ) : null}
            </>
          ) : connected && tokenChecked ? (
            <p className="bot-notice" role="status">
              <Icon name="check" size={16} />
              Token accepted. Your bot is {botName(preview.identity)}.
            </p>
          ) : null}
          {replacing ? (
            <p className="field-help">
              Reset Token stops the old token. The bot is offline until you
              paste the new one.
            </p>
          ) : null}
          <p className="field-help" id="bot-token-safety">
            The app keeps the token in {tokenStoreName(navigator.userAgent)} on
            this computer. The app sends the token only to Discord. If someone
            sees your token, select Reset Token in Discord and paste the new one
            here.
          </p>
        </section>
      ) : null}

      {saved && !editing ? (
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
            <span className="field-help">
              {revealName ? `#${revealName}` : "Not selected"}
            </span>
          </div>
          <div>
            <span className="field-label">Host channel</span>
            <span className="field-help">
              {hostName ? `#${hostName}` : "Same as the announcement channel"}
            </span>
          </div>
          <div className="bot-links">
            <Button
              variant="quiet"
              onClick={() => void startChange()}
              disabled={busy !== null}
            >
              Change server or channels
            </Button>
            <Button
              variant="quiet"
              onClick={() => {
                setReplacing(true);
                setError(null);
                setNotice(null);
                window.requestAnimationFrame(() => {
                  document.getElementById("bot-token")?.focus();
                });
              }}
              disabled={busy !== null}
            >
              Paste a new token
            </Button>
          </div>
        </div>
      ) : null}

      {stepThree ? (
        <section className="bot-step" aria-labelledby="bot-step-3">
          <h3 className="field-label" id="bot-step-3">
            {changing ? "Server and channels" : "3. Add the bot to your server"}
          </h3>
          {guilds.length > 0 ? (
            <>
              {mappingPart}
              {invitePart}
            </>
          ) : (
            <>
              {invitePart}
              {mappingPart}
            </>
          )}
        </section>
      ) : null}

      {stepThree ? null : mappingError}

      {keychainBlocked && editing ? (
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
              The token is stored only until you quit the app. The bot stops
              then. Add the token again after a restart.
            </small>
          </span>
        </label>
      ) : null}

      {testReady ? (
        <div className="bot-test">
          {pickMember && membersIntent ? (
            <Field
              label="Send a test direct message"
              htmlFor="bot-test-user"
              helpId="bot-test-user-help"
              help={
                !ownerName
                  ? "The app does not know the bot owner. Send the test to someone else in the server."
                  : members === null
                    ? "Loading the people in the server."
                    : "Choose a person in the server."
              }
            >
              <div className="bot-token-row">
                <select
                  id="bot-test-user"
                  className="input"
                  value={memberId}
                  disabled={members === null || members.length === 0}
                  aria-describedby={
                    error?.where === "test"
                      ? "bot-test-user-help bot-error-test"
                      : "bot-test-user-help"
                  }
                  aria-invalid={error?.where === "test" || undefined}
                  onChange={(event) => setMemberId(event.target.value)}
                >
                  <option value="" disabled>
                    Choose a person
                  </option>
                  {(members ?? []).map((member) => (
                    <option key={member.id} value={member.id}>
                      {member.name}
                    </option>
                  ))}
                </select>
                <Button
                  variant="secondary"
                  icon="mail"
                  onClick={handleTestDm}
                  disabled={!memberId || busy !== null}
                >
                  {busy === "test" ? "Sending…" : "Send test"}
                </Button>
              </div>
              {ownerName ? (
                <Button
                  variant="quiet"
                  onClick={() => {
                    setPicking(false);
                    setError(null);
                  }}
                >
                  Send to {ownerName}
                </Button>
              ) : null}
            </Field>
          ) : (
            <div className="field">
              <span className="field-label">Send a test direct message</span>
              <p className="field-help" id="bot-test-user-help">
                {ownerName
                  ? `The test goes to you (${ownerName}), because you made the bot.`
                  : "The app does not know the bot owner. Turn on Server Members Intent to choose a person."}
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
                    {busy === "test"
                      ? "Sending…"
                      : "Send a test message (optional)"}
                  </Button>
                ) : null}
                {membersIntent ? (
                  <Button variant="quiet" onClick={() => setPicking(true)}>
                    Send to someone else
                  </Button>
                ) : null}
              </div>
              {membersIntent ? null : (
                <>
                  <p className="field-help" id="bot-intent-help">
                    To send the test to someone else, open the Bot page. Turn on
                    Server Members Intent and select Save Changes. Then select
                    Check the Bot page again.
                  </p>
                  <div className="bot-links">
                    <Button
                      variant="secondary"
                      icon="arrow-right"
                      describedBy="bot-intent-help"
                      onClick={() => void openLink(botPage, "test")}
                    >
                      Open the Bot page
                    </Button>
                    <Button
                      variant="secondary"
                      onClick={() => void refreshSaved()}
                      disabled={busy !== null}
                    >
                      Check the Bot page again
                    </Button>
                  </div>
                </>
              )}
            </div>
          )}
          {error?.where === "test" ? <ErrorNote error={error} /> : null}
        </div>
      ) : null}

      {saved && !editing ? (
        <div className="bot-remove">
          <div>
            <span className="field-label">Remove this connection</span>
            <span className="field-help">
              {settings.tokenStorage === "session"
                ? "Deletes the stored token for this session and the channel choices. "
                : "Deletes the stored token and the channel choices. "}
              The bot goes offline and stops sending messages until you connect
              it again. Discord messages stay on Discord. The bot stays in your
              server. To remove the bot from your server, kick it in Discord.
            </span>
          </div>
          {confirmClear ? null : (
            <Button
              id="bot-remove"
              variant="danger"
              icon="trash"
              onClick={requestRemove}
              disabled={busy !== null}
            >
              Remove connection
            </Button>
          )}
        </div>
      ) : null}

      {confirmClear ? (
        <Dialog
          title="Remove the bot connection?"
          initialFocusId="bot-confirm-keep"
          onClose={cancelRemove}
          footer={
            <>
              <Button
                id="bot-confirm-keep"
                variant="secondary"
                onClick={cancelRemove}
              >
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
            </>
          }
        >
          <p>
            The bot goes offline and stops sending event messages until you
            connect it again.
          </p>
          <p className="field-help">
            Discord messages stay on Discord. The stored token and the channel
            choices are deleted from this computer.
          </p>
          <p className="field-help">
            The bot stays in your server. To remove the bot from your server,
            kick it in Discord.
          </p>
        </Dialog>
      ) : null}
      {error?.where === "remove" ? <ErrorNote error={error} /> : null}

      {editing && saveHelp ? (
        <p className="field-help" id="bot-save-help">
          {saveHelp}
        </p>
      ) : null}

      {notice && !stepThree ? <NoticeLine notice={notice} /> : null}
    </Dialog>
  );
}

/** The identity label ends with the bot id; people need only the name. */
function botName(identity: string): string {
  return identity.replace(/ \(\d+\)$/, "");
}

function NoticeLine({ notice }: { notice: Notice }) {
  return (
    <p className={`bot-notice bot-notice--${notice.tone}`} role="status">
      <Icon name={notice.tone === "warn" ? "alert" : "check"} size={16} />
      {notice.text}
    </p>
  );
}

function ErrorNote({ error }: { error: BotError }) {
  return (
    <p
      id={`bot-error-${error.where}`}
      className="field-error"
      role="alert"
      tabIndex={-1}
    >
      {error.message} <code>{error.code}</code>
    </p>
  );
}

function savedNotice(storage: HostSettings["tokenStorage"]): Notice {
  return {
    tone: "ok",
    text:
      storage === "session"
        ? "Connection saved for this session only. The bot stops when you quit the app. It posts nothing until you open an event. Next, set up your event."
        : "Connection saved. The bot is online but posts nothing until you open an event. Next, set up your event.",
  };
}

function channelWarning(count: number): Notice {
  if (count === 0) {
    return {
      tone: "warn",
      text: "This server has no text channels. Create two text channels in Discord. This window updates by itself.",
    };
  }
  return {
    tone: "warn",
    text: "This server has one text channel. Create a second text channel in Discord. This window updates by itself.",
  };
}

function describeError(error: unknown, where: Where): BotError {
  const message =
    typeof error === "string"
      ? error
      : error instanceof Error
        ? error.message
        : "";
  const lower = message.toLowerCase();

  if (
    lower.includes("does not provide a keychain") ||
    lower.includes("keychain is not available") ||
    lower.includes("no keychain")
  ) {
    return {
      where,
      code: "MSW-BOT-002",
      message:
        "This computer does not provide a keychain. Select Use this session only to continue.",
    };
  }
  if (
    lower.includes("keychain is locked") ||
    lower.includes("keychain refused")
  ) {
    return {
      where,
      code: "MSW-BOT-003",
      message: "The OS keychain is locked. Unlock it and try again.",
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
        "Discord does not accept this token. It can be old or cut short. On the Bot page, select Reset Token again and paste the new token.",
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
        "The bot is not in that server. Select Add to server and add the bot. This window updates by itself.",
      focusId: "bot-guild",
    };
  }
  if (lower.includes("paste the bot token first")) {
    return {
      where: "token",
      code: "MSW-BOT-001",
      message: "Paste the bot token first.",
    };
  }
  if (lower.includes("cannot post in") || lower.includes("private threads")) {
    return {
      where: "mapping",
      code: "MSW-BOT-014",
      message,
    };
  }
  if (lower.includes("choose a server")) {
    return {
      where: "mapping",
      code: "MSW-BOT-004",
      message:
        "The bot is not in that server. Select Add to server and add the bot. This window updates by itself.",
      focusId: "bot-guild",
    };
  }
  if (
    lower.includes("announcement channel") ||
    lower.includes("reveal channel") ||
    lower.includes("two different")
  ) {
    return {
      where: "mapping",
      code: "MSW-BOT-005",
      message: "Choose two different text channels that the bot can see.",
      focusId: "bot-announcement",
    };
  }
  if (lower.includes("does not exist") || lower.includes("unknown user")) {
    return {
      where: "test",
      code: "MSW-BOT-007",
      message:
        "Discord does not know this person. Choose someone else and send the test.",
    };
  }
  if (
    lower.includes("direct message") ||
    lower.includes("dmclosed") ||
    lower.includes("blocked")
  ) {
    return {
      where: "test",
      code: "MSW-BOT-006",
      message:
        "The person blocks direct messages from server members. Ask them to allow direct messages and send the test again.",
    };
  }
  if (
    lower.includes("user id") ||
    lower.includes("snowflake") ||
    lower.includes("bot owner")
  ) {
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
      message:
        "Discord asked the app to slow down. Wait one minute and try again.",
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
      message:
        "Discord did not answer. Check the internet connection and try again.",
    };
  }
  return {
    where,
    code: "MSW-BOT-099",
    message:
      "The setup request failed. Check the token and the connection, then try again.",
  };
}
