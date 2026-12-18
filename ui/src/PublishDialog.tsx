import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Button, Dialog, Field } from "./components";
import { countOf } from "./i18n";
import type { EventMode, PublishBlocker, RevealAlbumTrack } from "./types";
import { untitledTracks } from "./untitled";
import { maskNames, trackOf, type TrackNames } from "./trackNames";
import { lateSeedWait } from "./views/mission/lateSeeds";

export interface PublishResult {
  published: boolean;
  blocked: PublishBlocker[];
}

/**
 * A Discord message as the reader sees it: paragraph breaks stay, and
 * `**bold**` becomes strong text. That is the whole markup that the reveal
 * post uses, so a small renderer is enough and no new dependency enters.
 */
export function renderDiscordPost(post: string): ReactNode[] {
  return post
    .split("\n")
    .map((line, index) => (
      <p key={index}>
        {line
          .split(/(\*\*[^*]+\*\*)/g)
          .map((part, position) =>
            part.startsWith("**") && part.endsWith("**") && part.length > 4 ? (
              <strong key={position}>{part.slice(2, -2)}</strong>
            ) : (
              part
            ),
          )}
      </p>
    ));
}

/** One http or https address, with no space (D-106). */
const ALBUM_LINK = /^https?:\/\/\S+$/i;

/**
 * The one publish check and confirm (MSW-254). Mission control and the Reveal
 * tab render this component, so both routes show the same titles, the same
 * turns, and the same anonymity statement. Naming a track happens here, in
 * the dialog, and never needs the Show names control.
 *
 * D-106: when the album ZIP is too large to attach, the dialog asks for the
 * link where the host put the album.
 */
export function PublishDialog({
  album,
  blockers = [],
  posts,
  maskPosts = false,
  names,
  pendingLateSeeds = 0,
  albumBytes = null,
  uploadLimit = null,
  mode = "Classic",
  channelWarning,
  channelMissing = false,
  onSetTitle,
  onPublish,
  onClose,
  onReviewTurns,
}: {
  album: RevealAlbumTrack[];
  blockers?: PublishBlocker[];
  /** The channel posts the reveal will send, so the host reads them first. */
  posts?: string[];
  /** True while the stream is shared: the posts stay masked. */
  maskPosts?: boolean;
  /** D-124: Hide names masks the blocker lines too, not only the posts. */
  names?: TrackNames;
  pendingLateSeeds?: number;
  /** The size of the reveal ZIP in bytes, when the app can build it (D-106). */
  albumBytes?: number | null;
  /** The server upload limit in bytes, from the transport adapter (D-106). */
  uploadLimit?: number | null;
  /** D-124: a queue blocker names a track that is still out, not a turn. */
  mode?: EventMode;
  /** D-134: the reveal channel is the announcement or host channel. */
  channelWarning?: string | null;
  /** True when no reveal channel is mapped. */
  channelMissing?: boolean;
  onSetTitle: (trackCode: string, title: string) => Promise<void>;
  onPublish: (albumLink?: string) => Promise<PublishResult>;
  onClose: () => void;
  onReviewTurns: () => void;
}) {
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [albumLinkDraft, setAlbumLinkDraft] = useState("");
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const listRef = useRef<HTMLUListElement | null>(null);
  // The album is the one source: a saved title arrives in the new album.
  const untitled = untitledTracks(album);
  const queue = mode === "Queue";
  const maskBlocker = (text: string) => {
    if (!names) {
      return text;
    }
    let out = text;
    if (names.hidden) {
      // D-124/D-125: keep each track distinct while the owner names are
      // hidden. An owner phrase becomes the album position, so ten blockers
      // never read as ten identical lines.
      for (const track of [...album].sort(
        (left, right) => right.seedOwnerName.length - left.seedOwnerName.length,
      )) {
        out = out.split(trackOf(track.seedOwnerName)).join(`Track ${track.position}`);
      }
    }
    return maskNames(names, out);
  };
  const queueBlocked = blockers.length;
  const albumTooLarge = albumBytes !== null && uploadLimit !== null && albumBytes > uploadLimit;
  const noTracks = album.length === 0;
  const albumLink = albumLinkDraft.trim();
  const albumLinkInvalid = albumLink.length > 0 && !ALBUM_LINK.test(albumLink);
  // A too-large album needs a link; the engine refuses the publish without it.
  const albumLinkMissing = albumTooLarge && albumLink.length === 0;
  const publishOff =
    busy ||
    noTracks ||
    blockers.length > 0 ||
    albumLinkMissing ||
    albumLinkInvalid ||
    pendingLateSeeds > 0 ||
    channelMissing;

  useEffect(() => {
    if (editing) {
      document.getElementById(titleFieldId(editing))?.focus();
    }
  }, [editing]);

  async function saveTitle(trackCode: string) {
    const title = draft.trim();
    if (!title || saving) {
      return;
    }
    setSaving(true);
    setProblem(null);
    try {
      await onSetTitle(trackCode, title);
      setEditing(null);
      setDraft("");
      // The finished row is gone, so focus the next fix, then the confirm.
      window.requestAnimationFrame(() => {
        const next = listRef.current?.querySelector<HTMLButtonElement>("button");
        (next ?? document.getElementById("publish-confirm"))?.focus();
      });
    } catch (error) {
      // The toast sits behind the dialog, so the dialog says it.
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setSaving(false);
    }
  }

  async function publish() {
    if (
      busy ||
      noTracks ||
      blockers.length > 0 ||
      albumLinkMissing ||
      albumLinkInvalid ||
      pendingLateSeeds > 0
    ) {
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      await onPublish(albumLink || undefined);
      onClose();
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Publish the reveal?"
      initialFocusId="publish-cancel"
      onClose={onClose}
      closeDisabled={busy}
      busy={busy}
      footer={
        <>
          <Button id="publish-cancel" variant="secondary" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            id="publish-confirm"
            variant="danger"
            actionId="publish-reveal"
            flowStep="publish"
            className="dialog__danger-action"
            disabled={publishOff}
            onClick={() => void publish()}
          >
            Publish reveal
          </Button>
        </>
      }
    >
      <p data-flow-step="check-publish">
        The bot publishes every title, name, credit, and comment in the reveal channel. This ends
        anonymity and cannot be undone.
      </p>
      {problem ? (
        <p className="dialog__error" role="alert">
          {problem}
        </p>
      ) : null}
      {/* The reason the confirm is off sits beside it, before the preview. */}
      {pendingLateSeeds > 0 ? (
        <p className="dialog__meta">{lateSeedWait(pendingLateSeeds)}</p>
      ) : null}
      {channelWarning ? (
        <p className="banner banner--warn" role="status">
          {channelWarning}
        </p>
      ) : null}
      {channelMissing ? (
        <p className="banner banner--warn" role="status">
          Map the reveal channel in Settings before you publish.
        </p>
      ) : null}
      {blockers.length > 0 ? (
        <div className="reveal-publish__untitled">
          <p>
            <strong>
              {queue
                ? `${countOf(queueBlocked, "track")} ${
                    queueBlocked === 1 ? "is" : "are"
                  } still out.`
                : `${countOf(blockers.length, "turn")} ${
                    blockers.length === 1 ? "still needs" : "still need"
                  } a decision.`}
            </strong>{" "}
            {queue
              ? "Publish stays off until the queue is done."
              : "Publish stays off until every turn is resolved."}
          </p>
          {queue ? (
            <ul className="dialog-list">
              {blockers.map((blocker) => (
                <li key={blocker.message}>{maskBlocker(blocker.message)}</li>
              ))}
            </ul>
          ) : null}
          <Button variant="secondary" onClick={onReviewTurns}>
            Review the turns
          </Button>
        </div>
      ) : null}
      {albumTooLarge ? (
        <div>
          <Field
            label="Album link"
            htmlFor="album-link"
            helpId="album-link-help"
            help={
              <>
                The album ZIP is{" "}
                {megabytes(albumBytes) === megabytes(uploadLimit)
                  ? `a little more than ${megabytes(uploadLimit)}`
                  : megabytes(albumBytes)}{" "}
                MB. Discord accepts {megabytes(uploadLimit)} MB on this server, so the bot cannot
                attach it. Put the album on a shared drive and paste the link.
              </>
            }
          >
            <input
              id="album-link"
              data-field="album-link"
              className="input"
              type="url"
              inputMode="url"
              value={albumLinkDraft}
              maxLength={500}
              placeholder="https://…"
              aria-describedby="album-link-help"
              aria-invalid={albumLinkInvalid}
              onChange={(event) => setAlbumLinkDraft(event.target.value)}
            />
          </Field>
          {albumLinkInvalid ? (
            <p className="field-help" role="status">
              The link must start with http:// or https://.
            </p>
          ) : null}
          {albumLinkMissing ? (
            <p className="field-help" role="status">
              Add the link before you publish. The bot cannot attach this album.
            </p>
          ) : null}
        </div>
      ) : null}
      {untitled.length > 0 ? (
        <div className="reveal-publish__untitled">
          <p>
            <strong>
              {countOf(untitled.length, "track")} {untitled.length === 1 ? "has" : "have"} no title.
            </strong>{" "}
            {/* D-113: the host never reads a track code. The post preview
                below shows exactly what the bot sends. D-125: a missing title
                is advisory, so the sentence never promises a gate. */}
            You can name {untitled.length === 1 ? "it" : "each one"} here before you publish.
          </p>
          <ul className="reveal-publish__fixes" role="list" ref={listRef}>
            {untitled.map((track) => (
              <li key={track.trackCode}>
                {editing === track.trackCode ? (
                  <form
                    className="reveal-publish__fix"
                    onSubmit={(event) => {
                      event.preventDefault();
                      void saveTitle(track.trackCode);
                    }}
                  >
                    <label className="visually-hidden" htmlFor={titleFieldId(track.trackCode)}>
                      Title for track {track.position}
                    </label>
                    <input
                      id={titleFieldId(track.trackCode)}
                      data-field="publish-title"
                      className="input"
                      value={draft}
                      maxLength={80}
                      placeholder="Name the final track"
                      onChange={(event) => setDraft(event.target.value)}
                    />
                    <Button
                      type="submit"
                      variant="secondary"
                      disabled={saving || draft.trim().length === 0}
                    >
                      Save title
                    </Button>
                  </form>
                ) : (
                  <>
                    {/* The position names the row; the seed owner helps the host
                        find it, unless names are hidden (D-113). */}
                    <span>
                      Track {track.position}
                      {maskPosts || track.seedOwnerName === "Removed participant"
                        ? ""
                        : ` · ${trackOf(track.seedOwnerName)}`}
                    </span>
                    <Button
                      variant="quiet"
                      onClick={() => {
                        setDraft("");
                        setEditing(track.trackCode);
                      }}
                    >
                      Name this track
                    </Button>
                  </>
                )}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {(posts?.length ?? 0) > 0 ? (
        <div className="reveal-publish__post">
          <h3>What the bot posts</h3>
          {maskPosts ? (
            <p className="dialog__meta">
              The post names every track, seed owner, and editor. It stays hidden while names are
              hidden.
            </p>
          ) : (
            posts!.map((post, index) => (
              // The preview draws the post as Discord draws it: **bold** is
              // bold, so the host never thinks the asterisks will show. The
              // raw text is one press away under "Show as text".
              <div className="reveal-publish__post-message" key={index}>
                <div className="reveal-publish__rendered">{renderDiscordPost(post)}</div>
                <details className="reveal-publish__raw">
                  <summary>Show as text</summary>
                  <pre tabIndex={0}>{post}</pre>
                </details>
              </div>
            ))
          )}
        </div>
      ) : null}
      <p className="dialog__meta">
        {noTracks
          ? "The event has no tracks. Publish opens after the event has tracks."
          : `The album has ${countOf(album.length, "track")}.`}
      </p>
    </Dialog>
  );
}

function titleFieldId(trackCode: string): string {
  return `publish-title-${trackCode}`;
}

/** A byte count in whole or one-place megabytes: "9.6", "12". */
function megabytes(bytes: number | null): string {
  if (bytes === null) {
    return "0";
  }
  const value = bytes / (1024 * 1024);
  return value >= 10 ? Math.round(value).toString() : value.toFixed(1).replace(/\.0$/, "");
}

/** The row states the turn; the menu states the choices. */
export function shortBlocker(message: string): string {
  return message.replace(/ Mark the turn missed, extend the deadline, or keep waiting\.$/, "");
}
