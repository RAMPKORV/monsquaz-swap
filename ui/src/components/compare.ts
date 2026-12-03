import type { RevealAlbumTrack, RevealVersion } from "../types";

/** D-123: one submitted turn, as the version before and the version after. */
export type CompareTurn = {
  key: string;
  trackCode: string;
  holderId: string;
  holderName: string;
  /** The exchange index, as in RevealVersion. */
  round: number | null;
  before: RevealVersion;
  after: RevealVersion;
  late: boolean;
};

/**
 * Every submitted edit with the version its editor received. A B-side that a
 * rewind replaced is neither a turn nor a "before" (D-053).
 */
export function compareTurns(
  album: RevealAlbumTrack[],
  filter: { holderId?: string; round?: number } = {},
): CompareTurn[] {
  const turns: CompareTurn[] = [];
  for (const track of album) {
    const kept = [...track.versions]
      .filter((version) => !version.extraMaterial)
      .sort((left, right) => left.version - right.version);
    kept.forEach((after, index) => {
      const before = kept[index - 1];
      if (!before || after.role !== "edit") {
        return;
      }
      if (filter.holderId !== undefined && after.holderId !== filter.holderId) {
        return;
      }
      if (filter.round !== undefined && after.round !== filter.round) {
        return;
      }
      turns.push({
        key: `${track.trackCode}:${after.version}`,
        trackCode: track.trackCode,
        holderId: after.holderId,
        holderName: after.holderName,
        round: after.round,
        before,
        after,
        late: after.late === true,
      });
    });
  }
  return turns;
}

/** The part of an audio element that the A/B switch uses. */
export type Deck = {
  currentTime: number;
  readonly paused: boolean;
  readonly duration: number;
  pause(): void;
  play(): Promise<void> | void;
};

/**
 * Switch from one version to the other at the same position. A playing deck
 * keeps playing; the position stops at the end of a shorter version. Before
 * the other deck knows its length, the browser keeps the position as the
 * start position.
 */
export function handOver(from: Deck, to: Deck): void {
  const time = from.currentTime;
  const playing = !from.paused;
  from.pause();
  to.currentTime =
    Number.isFinite(to.duration) && to.duration > 0 ? Math.min(time, to.duration) : time;
  if (playing) {
    void to.play();
  }
}
