import { useEffect, useRef, useState } from "react";
import { Button, Dialog } from "./components";
import { countOf } from "./i18n";
import type { PublishBlocker, RevealAlbumTrack } from "./types";
import { untitledTracks } from "./untitled";
import { lateSeedWait } from "./views/mission/lateSeeds";

export interface PublishResult {
  published: boolean;
  blocked: PublishBlocker[];
}

/**
 * The one publish check and confirm (MSW-254). Mission control and the Reveal
 * tab render this component, so both routes show the same titles, the same
 * turns, and the same anonymity statement. Naming a track happens here, in
 * the dialog, and never needs the Show names control.
 */
export function PublishDialog({
  album,
  blockers = [],
  posts,
  maskPosts = false,
  pendingLateSeeds = 0,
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
  onSetTitle: (trackCode: string, title: string) => Promise<void>;
  onPublish: () => Promise<PublishResult>;
  onClose: () => void;
  onReviewTurns: () => void;
}) {
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [saving, setSaving] = useState(false);
  const [busy, setBusy] = useState(false);
  const listRef = useRef<HTMLUListElement | null>(null);
  // The album is the one source: a saved title arrives in the new album.
  const untitled = untitledTracks(album);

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
    if (busy || blockers.length > 0) {
      return;
    }
    setBusy(true);
    try {
      await onPublish();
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
            disabled={busy || blockers.length > 0}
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
              {countOf(blockers.length, "turn")}{" "}
              {blockers.length === 1 ? "still needs" : "still need"} a decision.
            </strong>{" "}
            Publish stays off until every turn is resolved.
          </p>
          <Button variant="secondary" onClick={onReviewTurns}>
            Review the turns
          </Button>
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
              <pre key={index} tabIndex={0}>
                {post}
              </pre>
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

/** The row states the turn; the menu states the choices. */
export function shortBlocker(message: string): string {
  return message.replace(/ Mark the turn missed, extend the deadline, or keep waiting\.$/, "");
}
