# Wave brief: the participant who sends the wrong thing

Persona: a participant DMs the bot a zip of their whole project, a renamed
`.wav`, an 80 MB file, a file with their own name in the title, or a corrupt
export. Device: a phone. They cannot run a tracker, rename a file comfortably,
or shrink an export.

Read: `crates/swap-files/src/{policy,pack,audio,scrub}.rs`,
`crates/swap-engine/src/{copy,inbound}.rs`.

Question: does each refusal name the one thing to change, does it ever blame
them, and is the fix reachable on a phone.

## Verdict

- Names the one thing to change: **yes, on the seed path. No, on the edit
  path.** Every `copy::seed_refused_*` sentence carries the fact and one
  change. `submit_message` (the edit path) reuses almost none of them and
  falls back to "The file was rejected. Check the file and try again."
- Blames the participant: **no sentence says "you".** Two read as suspicion
  (see F5, F6). Credit where due: "The app cannot read that file" puts the
  failure on the app, not the person.
- Reachable on a phone: **no, for 9 of 11 refusals.** Every fix asks for a
  desktop action (export from a tracker, rename, shrink). Only the round-state
  refusals offer an in-chat escape ("The host can reopen it"). `seed_refused_*`
  never mentions the host, although the host is the one actor who can act from
  a phone.

## Findings

### F1 — must-fix: the edit path drops the numbered size refusal
`inbound.rs:1107-1115` refuses an oversize edit with
"That file is larger than this event allows. Send a smaller file."
No actual size, no limit, although `copy::megabytes` exists for exactly this
and its own doc comment says the participant compares the two numbers
(MSW-200). The same check on the seed path (`inbound.rs:635`) uses
`seed_refused_too_large` and is correct. One event, two voices, and the quieter
one is the one an 80 MB sender on a phone meets.
Fix: call `crate::copy::seed_refused_too_large(attachment.size, settings.max_file_bytes)`.

### F2 — must-fix: the edit path has no precise refusal at all
`submit_message` (`inbound.rs:3900`) handles only `NoActiveAssignment`,
`FormatChange`, `WrongTrackFormat`, `OfferExpired`, `DeadlinePassed`,
`WrongAssignmentState`, and Ogg/Zip via `refused_kind`. Every other
`EngineError::File(_)` and `Prepare(_)` — empty, too large, unknown type,
mismatch, invalid name, unsafe archive, malformed header, tag failure — falls
to "The file was rejected. Check the file and try again." `terminal_submit`
lists `File(_)` and `Prepare(_)` as terminal, so the file is dropped and the
person is told to check it.
Consequence: a corrupt export is diagnosed well as a seed and not at all as an
edit. `seed_refusal()` already returns the right sentence for each of these; it
takes `&EventSettings` only for the extension list.
Fix: let `submit_message` take `&EventSettings` and reuse `seed_refusal`.

### F3 — must-fix: the rename advice can point at a format the event refuses
`seed_refused_mismatch` says "Rename it to .{detected_extension}, or export the
track again." The detected extension is not checked against the event's
allowed list.
Loop: an event takes only `.it`; the person sends a real WAV named `song.it`.
Extension `.it` passes, then `TypeMismatch{it, Wav}` →
"The file content is a WAV audio file, but the name ends in .it. Rename it to
.wav, or export the track again."
They rename to `.wav` → `UnsupportedExtension("wav")` →
"This event does not take .wav files. Send .it instead."
Two refusals, opposite instructions, no exit. This is the exact "renamed .wav"
persona and the loop is two messages long.
Fix: when `detected_extension` is not in `settings.track_extensions()`, lead
with the export: "The file content is a WAV audio file, but this event takes
.it. Export the track as .it." Same for `seed_refused_no_extension`, which
suggests `.it` unconditionally (`copy.rs:71`) and is wrong for an event that
takes only `.xm`.

### F4 — should-fix: "Send a smaller file" is not reachable on a phone
`seed_refused_too_large` (`copy.rs:58`) ends with the fix. A tracker module
shrinks only by resampling samples in OpenMPT. The person reading it on a phone
has no action, and the copy offers no second lever.
The host fix exists (`"Ask them for a smaller export, or raise the event's file
limit."`) but that field reaches the host alert, never the participant.
Fix: end with "Or ask the host to raise the limit." One clause, and it is the
only part of the message a phone user can act on.

### F5 — should-fix: "safely" makes an innocent zip sound dangerous
`seed_refused_archive` (`copy.rs:98`) covers a real unsafe archive (symlink,
traversal, bomb) and a benign one that trips a bound (101 entries, high ratio).
"The app cannot open that archive safely" tells the first person nothing and
tells the second person they sent something malicious. It is nearly
unreachable for seeds (zip is not in `DEFAULT_EXTENSIONS`, so a `.zip` hits the
extension refusal first), which is why it survived.
Fix: "The app cannot open that zip. Send the track file itself, not a zip." — or
delete it and rely on the extension refusal, which is already correct.

### F6 — should-fix: the generic fallbacks still exist
`join_message` falls back to "The seed was rejected. Ask the host for help."
(`inbound.rs:3831`) and `submit_message` to "The file was rejected. Check the
file and try again." These are the MSW-200 sentence the e2e guard was built to
retire; the guard matches the old wording, not the behaviour, so a new generic
line passes.
Reachable: `terminal_join` includes `EngineError::Settings(_)`, so a
misconfigured event tells the participant their file was rejected.
Fix: name the cause ("The event settings blocked that file. The host can fix
it.") or make these unreachable and assert it.

### F7 — should-fix: the mismatch sentence gives two changes, in the risky order
"Rename it to .xm, or export the track again." The rename is listed first but
is the weaker fix (it keeps a file the person did not export on purpose) and
the one a phone cannot do. Order the export first when the event takes the
detected type.

### F8 — note: the phone has no file workflow
`pack_steps` (`engine.rs:1018`) already says "Use a computer with a tracker
(free: OpenMPT)". That is an honest boundary, and the refusals forget it: they
ask for desktop actions with no reminder and no host escape. A single clause on
the four export-class refusals (empty, unknown, unreadable, tags) would settle
it: "You can do this on a computer."

### F9 — note: a file with your name in the title is never refused, and never mentioned
`scrub.rs` zeroes the song name, tracker name, instrument names, sample names,
file names, and message. `audio.rs` drops LIST/bext/iXML/ID3/APE/Vorbis and
similar. Nothing refuses the person, which is correct. Nothing tells them
either: the seed receipt (`engine.rs:1453`) says the seed arrived and the host
must approve it, with no word that the author details are gone.
That is defensible for anonymity, but a participant who deliberately titled the
track after themselves should learn that the title is not what the reveal will
show. Low priority; raise it only if the reveal copy is being touched anyway.

### F10 — note: the largest file never reaches our copy
Discord's own attachment cap (10 MB without Nitro) refuses an 80 MB upload
before the bot sees it, so the 80 MB persona meets Discord's error, not ours.
That is not a defect, but it means F1 and F4 are the ones a real oversize
sender meets, and they are the two weakest sentences in the set.

## What is right (do not change)

- Every `seed_refused_*` sentence names the fact before the change.
- No sentence uses "you", "invalid", "illegal", "error", or a code.
- `megabytes` prints "8 MB" and "9.5 MB" identically to the settings screen, so
  the two numbers compare.
- `TypeMismatch` names the content as a noun ("an XM module"), not as a MIME
  type or a hex signature. An e2e guard proves the refusal copy passes
  `participant_copy_defects`.
- Ogg and zip refusals are one line, name the accepted alternative, and are the
  model the rest should follow.

## Skipped / not checked / risk

- Skipped: the host-side alert rendering (`SeedRefusalRepo` → UI) and the
  audit-log text; the brief is participant-facing.
- Not checked: `src-tauri` refusal surfaces and the reveal copy.
- Risk: the F3 loop is inferred from the check order in
  `FilePolicy::validate_with` (extension → empty → allowed → size → unknown →
  mismatch). No test drives the two-step loop, so it is unproven end to end.
