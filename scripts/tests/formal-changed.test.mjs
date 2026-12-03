import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { touchedModels, touchedTrace } from "../formal/changed.mjs";

const mapping = JSON.parse(readFileSync(new URL("../../specs/tla/mapping.json", import.meta.url), "utf8"));

test("an engine change runs the claim model", () => {
  assert.ok(touchedModels(mapping, ["crates/swap-engine/src/engine/turns.rs"]).includes("SwapClaim"));
});

test("a delivery change runs the delivery model only", () => {
  assert.deepEqual(touchedModels(mapping, ["crates/swap-discord/src/http.rs"]), ["SwapDelivery"]);
});

test("a copy or next-action change runs the guidance model", () => {
  assert.deepEqual(touchedModels(mapping, ["crates/swap-engine/src/delivery.rs"]), [
    "SwapDelivery",
    "SwapGuidance",
    "SwapRestore",
    "SwapCoHost",
  ]);
  assert.deepEqual(touchedModels(mapping, ["ui/src/views/mission/phase.ts"]), [
    "SwapClaimFinish",
    "SwapGuidance",
  ]);
});

test("a model or script change always runs", () => {
  assert.deepEqual(touchedModels(mapping, ["specs/tla/SwapClaim.tla"]), ["always", "SwapClaim"]);
  assert.deepEqual(touchedModels(mapping, ["scripts/formal/check.sh"]), ["always"]);
});

test("a docs change does not run the formal gate", () => {
  assert.deepEqual(touchedModels(mapping, ["docs/PRD.md", "ui/src/App.tsx"]), []);
});

test("a trace file change runs the trace gate", () => {
  assert.ok(touchedTrace(mapping, ["crates/swap-sim/src/trace.rs"]).includes("trace"));
  assert.ok(touchedTrace(mapping, ["specs/tla/traces/classic-4.claim.ndjson"]).includes("trace"));
  assert.deepEqual(touchedTrace(mapping, ["docs/PRD.md"]), []);
});

test("a mapped engine change runs the trace gate", () => {
  assert.ok(touchedTrace(mapping, ["crates/swap-engine/src/engine/turns.rs"]).includes("SwapClaim"));
});

test("every mapped path exists", async () => {
  const { existsSync } = await import("node:fs");
  for (const model of mapping.models) {
    for (const path of [model.spec, ...model.configs, ...model.covers.map((cover) => cover.path)]) {
      assert.ok(existsSync(new URL(`../../${path}`, import.meta.url)), path);
    }
  }
  for (const path of mapping.trace.covers) {
    assert.ok(existsSync(new URL(`../../${path}`, import.meta.url)), path);
  }
});

test("any engine or host module runs the models that covered engine.rs and host.rs", () => {
  const engineModels = [
    "SwapClaim", "SwapClaimFinish", "SwapDelivery", "SwapRotation", "SwapSchedule", "SwapGroupLevel",
    "SwapReveal", "SwapFillIn", "SwapQueue", "SwapInbound", "SwapGuidance", "SwapCoHost",
  ];
  for (const file of ["crates/swap-engine/src/engine.rs", "crates/swap-engine/src/engine/titles.rs"]) {
    const hits = touchedModels(mapping, [file]);
    for (const model of engineModels) assert.ok(hits.includes(model), `${file} -> ${model}`);
  }
  for (const file of ["src-tauri/src/host.rs", "src-tauri/src/host/people.rs"]) {
    const hits = touchedModels(mapping, [file]);
    for (const model of ["SwapClaimFinish", "SwapReveal", "SwapInbound", "SwapGuidance"]) {
      assert.ok(hits.includes(model), `${file} -> ${model}`);
    }
  }
});
