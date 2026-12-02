import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Button, Dialog, Field } from "./components";
import { countOf } from "./i18n";
import type { PublishBlocker, RevealAlbumTrack } from "./types";
import { untitledTracks } from "./untitled";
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
  pendingLateSeeds = 0,
  albumBytes = null,
  uploadLimit = null,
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
  pendingLateSeeds?: number;
  /** The size of the reveal ZIP in bytes, when the app can build it (D-106). */
  albumBytes?: number | null;
  /** The server upload limit in bytes, from the transport adapter (D-106). */
  uploadLimit?: number | null;
  onSetTitle: (trackCode: string, title: string) => Promise<void>;
  onPublish: (albumLink?: string) => Promise<PublishResult>;
  onClose: () => void;
  onReviewTurns: () => void;
}) {
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [albumLinkDraft, setAlbumLinkDraft] = useState("");
  const [saving, setSaving] = useState(false);
  const [busy, setBusy] = useState(false);
  const listRef = useRef<HTMLUListElement | null>(null);
  // The album is the one source: a saved title arrives in the new album.
  const untitled = untitledTracks(album);
  const albumTooLarge = albumBytes !== null && uploadLimit !== null && albumBytes > uploadLimit;
  const albumLink = albumLinkDraft.trim();
  const albumLinkInvalid = albumLink.length > 0 && !ALBUM_LINK.test(albumLink);
  // A too-large album needs a link; the engine refuses the publish without it.
  const albumLinkMissing = albumTooLarge && albumLink.length === 0;
  const publishOff =
    busy || blockers.length > 0 || albumLinkMissing || albumLinkInvalid || pendingLateSeeds > 0;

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
    try {
      await onSetTitle(trackCode, title);
      setEditing(null);
      setDraft("");
      // The finished row is gone, so focus the next fix, then the confirm.
      window.requestAnimationFrame(() => {
        const next = listRef.current?.querySelector<HTMLButtonElement>("button");
        (next ?? document.getElementById("publish-confirm"))?.focus();
      });
    } catch {
      // The app reports the error; the field stays for another try.
    } finally {
      setSaving(false);
    }
  }

  async function publish() {
    if (
      busy ||
      blockers.length > 0 ||
      albumLinkMissing ||
      albumLinkInvalid ||
      pendingLateSeeds > 0
    ) {
      return;
    }
    setBusy(true);
    try {
      await onPublish(albumLink || undefined);
      onClose();
    } catch {
      // The app reports the error; the dialog stays for another try.
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Publish the reveal?"
      initialFocusId="publish-cancel"
      onClose={onClose}
      busy={busy}
      footer={
        <>
          <Button id="publish-cancel" variant="secondary" onClick={onClose}>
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
      {blockers.length > 0 ? (
        <div className="reveal-publish__untitled">
          <p>
            <strong>
              {countOf(blockers.filter((blocker) => blocker.trackCode).length, "turn")}{" "}
              {blockers.filter((blocker) => blocker.trackCode).length === 1
                ? "still needs"
                : "still need"}{" "}
              a decision.
            </strong>{" "}
            Publish stays off until every turn is resolved.
          </p>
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
                The album ZIP is {megabytes(albumBytes)} MB. Discord accepts{" "}
                {megabytes(uploadLimit)} MB on this server, so the bot cannot attach it. Put the
                album on a shared drive and paste the link.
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
            {/* The engine posts the track code as the title, so the dialog
                names the real post and never a placeholder. */}
            {untitled.length === 1
              ? `The bot uses the code as the title: the post reads “${untitled[0]!.trackCode} (${untitled[0]!.trackCode})”.`
              : `The bot uses each code as the title, so each post reads its code twice, as in “${untitled[0]!.trackCode} (${untitled[0]!.trackCode})”.`}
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
                    {/* The position names the row; the code adds nothing. */}
                    <span>Track {track.position}</span>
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
      {pendingLateSeeds > 0 ? (
        <p className="dialog__meta">{lateSeedWait(pendingLateSeeds)}</p>
      ) : null}
      <p className="dialog__meta">The album has {countOf(album.length, "track")}.</p>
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
