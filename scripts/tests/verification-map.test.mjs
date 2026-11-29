// MSW-134: the verification map lists every proof artifact, and every listed
// path exists.
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const map = JSON.parse(readFileSync(join(root, "specs/verification/map.json"), "utf8"));
const listed = new Set(map.proofs.map((proof) => proof.artifact));

test("every mapped proof has the required fields and an existing artifact", () => {
  for (const proof of map.proofs) {
    for (const field of ["id", "tool", "artifact", "proves", "issue", "gate", "ci", "mutations"]) {
      assert.ok(proof[field], `${proof.id ?? "?"} has no ${field}`);
    }
    assert.ok(existsSync(join(root, proof.artifact)), `${proof.artifact} does not exist`);
  }
});

test("every Apalache module and Verus proof is in the map", () => {
  const inductive = readdirSync(join(root, "specs/tla"))
    .filter((name) => name.endsWith("Inductive.tla"))
    .map((name) => `specs/tla/${name}`);
  const verus = readdirSync(join(root, "crates"))
    .filter((crate) => existsSync(join(root, "crates", crate, "verus")))
    .flatMap((crate) =>
      readdirSync(join(root, "crates", crate, "verus"))
        .filter((name) => name.endsWith(".rs"))
        .map((name) => `crates/${crate}/verus/${name}`),
    );
  assert.ok(inductive.length > 0 && verus.length > 0);
  for (const path of [...inductive, ...verus]) {
    assert.ok(listed.has(path), `${path} is not in specs/verification/map.json`);
  }
});
