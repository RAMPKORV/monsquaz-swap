import type { RevealAlbumTrack } from "./types";
import { trackOf } from "./trackNames";

/**
 * The tracks that still have no title (MSW-285). The publish dialog, the
 * album list, and the heading read the same selector, so a saved name clears
 * the count and the label together.
 */
export function untitledTracks(album: RevealAlbumTrack[]): RevealAlbumTrack[] {
  return album.filter((track) => !track.title?.trim());
}

/**
 * The album label for a track, titled or not. An untitled track names its seed
 * owner (D-113), or its album position while names are hidden, so two seeds
 * never read the same.
 */
export function trackLabel(track: RevealAlbumTrack, hideNames = false): string {
  return (
    track.title?.trim() ||
    (hideNames ? `Untitled track ${track.position}` : `Untitled · ${trackOf(track.seedOwnerName)}`)
  );
}
