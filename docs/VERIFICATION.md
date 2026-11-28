# Schedule verification

The host commits the schedule before the event starts. The reveal publishes the
recipe in `verify.txt`. A participant can check the seal without the host app.

## What the reveal publishes

- `verify.txt` in the reveal ZIP.
- `verify.txt` as a file in the reveal channel.
- The commitment and the full SHA-256 in the file caption.
- The same metadata under `verification` in `credits.json`.

`/swap verify` sends `verify.txt` to the participant after the reveal. The
command refuses before the reveal, because the seed owner map is still secret.

## Canonical text

The v2 text has one line per field. The order is fixed. All lists are sorted.

```text
msw-plan-v2
event=<event id>
version=<plan version>
model=1
total_rounds=<seed round plus exchange rounds>
exchange_rounds=<exchange rounds>
secret=<128-bit event secret, 32 lowercase hex characters>
nonce=<128-bit nonce, 32 lowercase hex characters>
pack=<pack id or none>
policy=<SHA-256 of the locked settings JSON>
R1:<track code>:<owner user id>
...
R<round>:<track code>:<participant user id>
...
```

- The owner lines are sorted by track code.
- The assignment lines are sorted by round, track code, and participant id.
- The first exchange assignment is `R2`, because `R1` is the seed round.
- Line endings are `\n`.
- The last line ends with `\n`.
- The fields above are the v2 recipe. The v2 commitment covers the event id,
  plan version, model, round counts, secret, nonce, pack, policy, seed owner
  map, and assignments.

The v1 text is a legacy format. It starts with `msw-plan-v1` and hashes these
fields, in this order:

```text
msw-plan-v1
event=<event id>
seed=<event seed>
rounds=<exchange rounds>
settings=<locked settings JSON>
<round index>:<track code>:<participant user id>
...
```

The v1 commitment is the full 64-character SHA-256. V2 uses the first 32 hex
characters of the SHA-256.

## Check the seal

```bash
sha256sum verify.txt
```

For a v2 event, the first 32 hex characters of the SHA-256 must equal the commitment in the
reveal post. The full digest must equal the value in `credits.json`.

For a v1 event, the full 64-character digest must equal the commitment in the
reveal post. The same digest is in `credits.json`.

`/swap verify` recomputes the text from the stored plan, seed owner map, secret,
and nonce. It reports a mismatch when one value changed. The reveal refuses to
publish a seal that does not match the stored plan.

## What the seal covers

- Event id and plan version.
- The seed owner map.
- Every exchange assignment.
- The locked policy.
- The pack identity.
- The event secret and the nonce.

The seal does not cover file bytes or file hashes.
