import type { RevealAlbumTrack } from "./types";

/**
 * The tracks that still have no title (MSW-285). The publish dialog, the
 * album list, and the heading read the same selector, so a saved name clears
 * the count and the label together.
 */
export function untitledTracks(album: RevealAlbumTrack[]): RevealAlbumTrack[] {
  return album.filter((track) => !track.title?.trim());
}

/** The album label for a track, titled or not. An untitled track keeps its code. */
export function trackLabel(track: RevealAlbumTrack): string {
  return track.title?.trim() || `Untitled · ${track.trackCode}`;
}
