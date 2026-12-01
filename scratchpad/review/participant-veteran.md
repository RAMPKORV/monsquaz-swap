# Wave review — participant, tracker veteran (IT/XM/MOD, OpenMPT/FT2)

Scope read: `swap-discord/inbound.rs`, `swap-engine/{delivery,engine,inbound,copy,preferences}.rs`,
`swap-files/{policy,pack,scrub}.rs`, plus `docs/EVENT_SETTINGS.md` §5 and PRD REQ-FILES-003
for the intended rules. Lens: does the app speak tracker language, respect the file format,
say what to do with the template, and does every refusal make sense to someone who knows the format.

Findings use: **must-fix** (wrong, misleading, or breaks the file), **should-fix** (costs trust or
craft), **nit**.

---

## Must-fix

### V-1 The pack never states the rule the file is judged by
**Where:** `engine.rs:1017-1028` (`pack_steps`), `docs/EVENT_SETTINGS.md:213-215`, PRD REQ-FILES-003.
**What a veteran reads:** "Open the zip and load the template… Make one track and export it as .it."
**Problem:** the product refuses or flags exactly what a tracker user naturally does:
new samples are disallowed by default, pack samples must stay unchanged, added instruments are
allowed. None of that is in the pack caption or the join DM. The veteran drops in a breakbeat,
loses a working session to a host review, and never learns why (the review is host-only by design,
`pack.rs:1-8`).
**Fix:** one sentence in `pack_steps`, e.g. "Use only the samples in the pack and do not change
them. You can add instruments." Keep the host-review sentence for the host.

### V-2 "The app does not know that file type" is false for many valid .mod files
**Where:** `policy.rs:291-327` (`MOD_SIGNATURES`), `copy.rs:83-86` (`seed_refused_unknown`).
**Problem:** only 13 MOD tags are sniffed. A legitimate ProTracker-family file carrying `10CH`–`32CH`,
`TDZ1`–`TDZ3`, `EXO4`, `M\0K\0`, `xCHN` above 8, or a padded `M.K.` is `FileKind::Unknown`.
The participant is told "The app does not know that file type. Export the track from your
tracker again." Re-exporting cannot help; the file is valid. OpenMPT opens it instantly.
**Fix:** add the missing tags (OpenMPT's `mod` loader set), and change the refusal to the truth:
"The app could not read the module tag. It reads .it, .mptm, .xm, .s3m, .mtm, .669 and common
.mod tags. Send the file unchanged, or ask the host." Name the accepted set instead of blaming the user.

### V-3 IT and MPTM are the same bytes; the name decides the type
**Where:** `policy.rs:296-303`, `engine.rs:5718-5723` (`FormatChange`), `inbound.rs:3755-3762`.
**Problem:** MPTM also starts with `IMPM`. `detect_kind` returns `Mptm` only when the extension
says `mptm`, else `It`. Consequences:
- an event with track format `.mptm` refuses a real `.mptm` that the user saved as `.it` with
  "This event does not take .it files" — correct advice, but the app's own type label for the
  same bytes flips with the name;
- renaming `.it` → `.mptm` passes `FormatChange`, so "Keep the same file format"
  (`inbound.rs:3909`) is enforceable for XM/IT but nominal for IT/MPTM.
A veteran notices immediately that the type badge is cosmetic.
**Fix:** read the MPTM version/flags (`0x3C..0x40`) to separate IT from MPTM, or state in the
copy that the module name sets the type, and make the `.mptm` refusal say "name it .mptm".

### V-4 The scrub deletes every instrument and sample name, and nobody is told
**Where:** `scrub.rs:111-147` (IT), `199-217` (XM), `238-266` (S3M), `267-303` (MTM),
`304-326` (669); receipt copy at `engine.rs:1551-1552` and `delivery.rs:767-779`.
**Problem:** the next editor receives `S7F3A.it` with a blank song title and every instrument,
sample, and "filename" field zeroed. In a tracker the sample and instrument names are the map:
pattern data is a wall of numbers without them. Anonymity needs the person's name gone, not the
word "kick". The receipt ("Received version 2…") does not say the app rewrote the file.
**Fix:** neutralise instead of blanking — `smp 01`, `ins 01` — and keep the song title blank only
until the reveal. Add one receipt line: "The app clears the song title, message, and any
instrument or sample names so the next editor cannot see who you are." That is the kind of
disclosure a tracker user expects, and it makes the transformation a feature, not a surprise.

### V-5 The album publishes titles but leaves every module untitled
**Where:** `engine.rs:6992-6995` (zip name `{:02}_{track_code}.{ext}`), `7042`, reveal path
stores the scrubbed `file.sha256` (delivery bytes, `file_record` at `engine.rs:10413-10441`).
**Problem:** after the reveal the title is public (`reveal_messages`, `reveal_dm_content`) but the
downloaded module still has a blank song-name field, and the album zip still says
`03_S7F3A.it` instead of `03_Bassline Riot.it`. Even the cover and README carry the title; the file
does not. That reads as "the app doesn't really get modules".
**Fix:** at reveal, write the public title into the song-name field of the delivered copy, and
name the zip entry from the title (sanitised), keeping the code as a fallback.

### V-6 The offer is a blind claim
**Where:** `delivery.rs:579-581` (`offer_content`), buttons at `795-820`.
**Problem:** "A track for you. Due <t>." Claim/Skip is a one-shot decision, and the app already
knows the module's format, size, pattern count and render length. A veteran deciding whether to
spend a turn wants ".it, 12 patterns, 2:41". Right now the only facts arrive after the claim.
**Fix:** name the format and length in the offer line; the code and size are optional.

---

## Should-fix

### V-7 The template instruction says load, not what to keep
`engine.rs:1025-1026` — "Load the template… Make one track and export it as .it." A template
exists to fix structure (patterns, tempo, channels, mix levels). Say which parts to keep and
which to change, e.g. "Keep the template's patterns and tempo; replace the notes. Export the
whole module, not a rendered WAV." Also state the conversion rule: do not convert between
module formats (XM→IT loses instrument envelopes), which is the veteran's real accident risk.

### V-8 "A tracker is a music app that edits these files" is wrong and condescending
`engine.rs:1021-1026`. A tracker is where you compose by entering notes into patterns; it does
not exist to "edit these files". "Use a computer with a tracker (free: OpenMPT)" is equally
odd — this is a desktop app and the audience already has a tracker. Drop the definition; keep
"(OpenMPT is free)" as a single aside for first-timers.

### V-9 "version 2 of track S7F3A"
`delivery.rs:767-779`, `engine.rs:5505-5508`. "Version" already means the module header version
(IT/MPTM/XM all carry one); "track" is the app's word for a module, which collides with a track
inside the arrangement. A veteran will ask "version 2 of what?". Use "edit 2" or "revision 2" in
participant copy, and introduce "track = one module" once, in the first message.

### V-10 Three different format lists, one sentence
`engine.rs:955` gives ".it, .xm, or .mod" (Oxford comma), `copy.rs:44` gives ".it, .xm or .mod",
`settings.rs:457` gives "an .it file", and `OGG_REFUSED` (`inbound.rs:3628`) gives a fixed
"WAV, FLAC or MP3" list even when the event allows only one audio type. Same fact, four voices.
Keep one formatter and one punctuation rule; for a refusal, always print the event's list.

### V-11 Refusal copy that names the wrong fix
- `seed_refused_empty` (`copy.rs:66-68`): "Export the track again." If the upload arrived empty,
  say that: "The upload arrived empty. Send the file again."
- `seed_refused_name` (`copy.rs:94-96`): no reason given. A veteran tries `bass & drums.it`, then
  `bass-drums.it`, and still fails if the real rule is `/`, `\` or NUL (`policy.rs:279-289`).
  Say the rule.
- `seed_refused_tags` (`copy.rs:107-109`): for a WAV the verb is save/render, not export.
- `seed_refused_too_large` (`copy.rs:58-64`): a module over the cap usually has unused samples.
  "Remove unused samples or shorten the module, or ask the host to raise the limit" is the
  tracker fix; "Send a smaller file" is not.

### V-12 The standard join DM omits the premise the fill-in welcome keeps
`inbound.rs:1334-1341` vs `delivery.rs:593-606`. A mid-event addition is told "names stay secret
until the reveal… you edit a track that someone else made". A normal signup is not. The thinner
copy goes to the larger audience. Reuse the two clauses in the join DM.

### V-13 Small wrong or stuttering labels
- `inbound.rs:3663` — "a MOD module" stutters; use "a ProTracker (.mod) module".
- `engine.rs:6605` — "(B-side)" is unexplained at the reveal; say "(B-side: reworked from an
  earlier version)" or rename the pass.
- `engine.rs:1022` — "Starter pack pack.zip." needs an article rule: "Your starter pack: pack.zip."

### V-14 Seed ask says "one track" twice
`inbound.rs:1315-1318, 1338-1340` — "That file is your seed. It must be one track you made
(.it, up to 8 MB)." Say "one module you made yourself", and add the one thing missing: it must be
your own new module, not the pack file back with a new name (a real failure mode with templates).

---

## Nits

- `megabytes` uses 1024² but says "MB" (`copy.rs:34-41`); consistent with Discord, worth a comment.
- `.far` is in `MODULE_EXTENSIONS` (`policy.rs:16`) but not in `DEFAULT_EXTENSIONS`; only noticed
  because a `.far` seed gets a "does not take" refusal while the pack profile could set it.
- The unclaimed reminder, skip receipt, deadline copy, and seal line are all clear and in tracker
  register — no change.

---

## What lands well (do not "fix")
- File delivery is named by track code with the true extension (`engine.rs:6039`); no author name,
  no Discord URL.
- Refusals name one fact and one change, not "not allowed" (`copy.rs:56-57`).
- The A/B render before delivery is exactly the check a tracker user would respect, and the
  scrub touches text only, never pattern or sample data (`scrub.rs:3-4`).
- Claim window, Skip cost, extension wording, and "the track goes on to the next person" are
  honest and unambiguous.
- OGG and zip refusals are correct for the format.

---

skipped: not run — no tests or gates executed (review-only).
not checked: Discord renderer behaviour for `<t:…>` in DMs, UI surfaces, reveal presenter beyond
the archive/credit text, async queue copy.
risk: V-3 and V-2 depend on OpenMPT's real loader set; confirm the missing MOD tags before the fix.
