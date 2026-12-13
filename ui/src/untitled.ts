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
 * The album label for a track, titled or not. D-125: an untitled track reads
 * as its seed owner's track, the same label that the reveal post and the cover
 * use. With names hidden it keeps the album position, so two seeds never read
 * the same.
 */
export function trackLabel(track: RevealAlbumTrack, hideNames = false): string {
  if (track.title?.trim()) {
    return track.title.trim();
  }
  if (hideNames || track.seedOwnerName === "Removed participant") {
    return `Untitled track ${track.position}`;
  }
  return trackOf(track.seedOwnerName);
}
