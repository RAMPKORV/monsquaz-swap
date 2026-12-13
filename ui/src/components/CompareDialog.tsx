import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { Button, Dialog, Field, StatusChip } from "../components";
import { describeHostError, loadRevealPackage, previewUrl } from "../data/client";
import { cycleLabel } from "../views/mission/terms";
import type { EventMode } from "../types";
import { useTrackName } from "../trackNames";
import { compareTurns, handOver, type CompareTurn } from "./compare";
import { NewNames } from "./NewNames";

type Side = "A" | "B";

function clock(seconds: number): string {
  const whole = Number.isFinite(seconds) ? Math.max(0, Math.floor(seconds)) : 0;
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}

/**
 * D-123: the host plays the version before and the version after a turn and
 * switches A/B at the same position. Both decks use opaque preview URLs, so no
 * file crosses IPC (invariant 6). Keys: A and B pick a side, Space plays.
 */
export function CompareDialog({
  title,
  turns,
  error = null,
  initialKey = null,
  roundLabel,
  onClose,
}: {
  title: string;
  /** The turn to open on; the first turn otherwise. */
  initialKey?: string | null;
  /** Null while the turns load. */
  turns: CompareTurn[] | null;
  error?: string | null;
  roundLabel: (round: number | null) => string;
  onClose: () => void;
}) {
  const track = useTrackName();
  const hidden = track.names.hidden;
  const [key, setKey] = useState<string | null>(initialKey);
  const [side, setSide] = useState<Side>("A");
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [failed, setFailed] = useState(false);
  const decks = {
    A: useRef<HTMLAudioElement | null>(null),
    B: useRef<HTMLAudioElement | null>(null),
  };
  const turn = turns?.find((item) => item.key === key) ?? turns?.[0] ?? null;
  const urls = turn
    ? { A: previewUrl(turn.before.fileId), B: previewUrl(turn.after.fileId) }
    : { A: "", B: "" };
  const playable = Boolean(urls.A && urls.B);
  const helpId = useId();
  const pickId = useId();

  // A new turn starts at the top, on A, paused.
  function pick(next: string) {
    deck(side)?.pause();
    setKey(next);
    setSide("A");
    setPlaying(false);
    setTime(0);
    setFailed(false);
  }

  function deck(which: Side) {
    return decks[which].current;
  }

  function choose(next: Side) {
    if (next === side) {
      return;
    }
    const from = deck(side);
    const to = deck(next);
    if (from && to) {
      handOver(from, to);
    }
    setSide(next);
  }

  function toggle() {
    const active = deck(side);
    if (!active) {
      return;
    }
    if (active.paused) {
      void active.play()?.catch(() => setFailed(true));
    } else {
      active.pause();
    }
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    // Text entry keeps every key: typing into the Turn select or a title
    // field must never switch a side. Buttons keep their native Space press.
    const target = event.target;
    const textEntry =
      target instanceof HTMLSelectElement ||
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      (target instanceof HTMLElement && target.isContentEditable);
    if (textEntry) {
      return;
    }
    const pressed = event.key.toLowerCase();
    if (pressed === "a" || pressed === "b") {
      event.preventDefault();
      choose(pressed === "a" ? "A" : "B");
    } else if (
      pressed === " " &&
      (!(target instanceof HTMLButtonElement) ||
        (target instanceof HTMLElement && target.id === "compare-play"))
    ) {
      // The Play control is the open focus: Space starts playback here. Other
      // buttons keep their native Space press.
      event.preventDefault();
      toggle();
    }
  }

  // The play control takes focus once the turns arrive, so the advertised
  // Space key starts playback on open (D-124).
  const focusedPlay = useRef(false);
  useEffect(() => {
    if (focusedPlay.current || !turn) {
      return;
    }
    focusedPlay.current = true;
    document.getElementById("compare-play")?.focus();
  }, [turn]);

  const person = (name: string) => (hidden ? "a person" : name);
  const label = (item: CompareTurn) =>
    `${track.Name(item.trackCode)} · ${roundLabel(item.round)} · ${person(item.holderName)}`;
  const summary = turn?.after.summary ?? null;

  return (
    <Dialog
      title={title}
      labelledBy="compare-dialog-title"
      onClose={onClose}
      describedBy={helpId}
      initialFocusId="compare-play"
      onKeyDown={onKeyDown}
      footer={
        <Button variant="secondary" onClick={onClose}>
          Close
        </Button>
      }
    >
      <div className="compare">
        <p className="field-help" id={helpId}>
          A plays the version before the turn, B the version after. Both play from the same
          position. Press A or B to switch, Space to play or pause.
        </p>
        {error ? (
          <p className="field-help field-help--danger" role="alert">
            {error}
          </p>
        ) : turns === null ? (
          <p className="field-help" role="status">
            Loading the turns…
          </p>
        ) : !turn ? (
          <p className="field-help">No submitted turn to compare yet.</p>
        ) : (
          <>
            {turns.length > 1 ? (
              <Field label="Turn" htmlFor={pickId}>
                <select
                  id={pickId}
                  className="input"
                  data-read-only-allowed="true"
                  value={turn.key}
                  onChange={(event) => pick(event.target.value)}
                >
                  {turns.map((item) => (
                    <option key={item.key} value={item.key}>
                      {label(item)}
                      {item.late ? " · late" : ""}
                    </option>
                  ))}
                </select>
              </Field>
            ) : (
              <p className="compare__turn">
                <strong>{label(turn)}</strong>
              </p>
            )}
            <div className="compare__deck">
              <div className="compare__sides" role="group" aria-label="Version">
                <Button
                  pressed={side === "A"}
                  onClick={() => choose("A")}
                  ariaLabel={`A: version before, v${turn.before.version}`}
                >
                  A · before
                </Button>
                <Button
                  pressed={side === "B"}
                  onClick={() => choose("B")}
                  ariaLabel={`B: version after, v${turn.after.version}`}
                >
                  B · after
                </Button>
              </div>
              <Button
                id="compare-play"
                variant="primary"
                icon={playing ? "pause" : "play"}
                onClick={toggle}
                disabled={!playable}
                ariaLabel={playing ? `Pause ${side}` : `Play ${side}`}
              >
                {playing ? "Pause" : "Play"}
              </Button>
              <span className="compare__time" aria-live="off">
                {side} · {clock(time)}
              </span>
              {turn.late ? (
                <StatusChip plain tone="warn">
                  late
                </StatusChip>
              ) : null}
            </div>
            {(["A", "B"] as const).map((which) => (
              <audio
                key={`${turn.key}-${which}`}
                ref={decks[which]}
                src={urls[which] || undefined}
                data-side={which}
                preload="metadata"
                aria-label={
                  which === "A"
                    ? `Version before, v${turn.before.version}`
                    : `Version after, v${turn.after.version}`
                }
                onPlay={() => setPlaying(true)}
                onPause={() => which === side && setPlaying(false)}
                onEnded={() => which === side && setPlaying(false)}
                onTimeUpdate={(event) => which === side && setTime(event.currentTarget.currentTime)}
                onError={() => urls[which] && setFailed(true)}
              />
            ))}
            {!playable ? (
              <p className="field-help">Audio previews play in the app, not in this preview.</p>
            ) : null}
            {failed ? (
              <p className="field-help field-help--danger" role="alert">
                Audio preview needs openmpt123. The album export has the full files.
              </p>
            ) : null}
            <dl className="review-grid">
              <div>
                <dt>Change</dt>
                <dd>{summary?.change ?? "No change summary for this version."}</dd>
              </div>
              {summary?.length ? (
                <div>
                  <dt>Length after</dt>
                  <dd>{summary.length}</dd>
                </div>
              ) : null}
              {!hidden && summary && summary.newNames.length > 0 ? (
                <div>
                  <dt>New names</dt>
                  <dd>
                    <NewNames names={summary.newNames} />
                  </dd>
                </div>
              ) : null}
            </dl>
          </>
        )}
      </div>
    </Dialog>
  );
}

/**
 * The compare player for one person, one round, or one track. It reads the
 * host's reveal package, which already holds the opaque preview tokens.
 */
export function AlbumCompareDialog({
  mode,
  filter,
  trackCode,
  initialKey = null,
  onClose,
}: {
  mode: EventMode;
  filter?: { holderId?: string; round?: number };
  trackCode?: string;
  initialKey?: string | null;
  onClose: () => void;
}) {
  const [turns, setTurns] = useState<CompareTurn[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const holderId = filter?.holderId;
  const round = filter?.round;
  useEffect(() => {
    let live = true;
    loadRevealPackage("default")
      .then((data) => {
        if (live) {
          const album = trackCode
            ? data.album.filter((item) => item.trackCode === trackCode)
            : data.album;
          setTurns(compareTurns(album, { holderId, round }));
        }
      })
      .catch((reason: unknown) => live && setError(describeHostError(reason).message));
    return () => {
      live = false;
    };
  }, [holderId, round, trackCode]);
  return (
    <CompareDialog
      title="Compare before and after"
      turns={turns}
      error={error}
      initialKey={initialKey}
      roundLabel={(index) => (index === null ? "Round 1" : cycleLabel(mode, index))}
      onClose={onClose}
    />
  );
}
