// MSW-141 (D-079, D-077): every field declares its provenance.
//
// - Every input, select, textarea and date-time picker in the pilot views says
//   which field it is with `data-field`. A new field without the attribute
//   fails here.
// - Every `data-field` id has one entry in provenance.ts, its file matches, and
//   its control matches the element.
// - A DERIVE, DEFAULT, or CARRY value never renders free text. A field that
//   would show one fails here.
// - Every entry has a control in the code. A removed field leaves no stale
//   entry.
// - The files that still wait for their flow keep their pinned field count, so
//   an added field is a failing test, not a review comment.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { dynamicFields, fields, pendingFields, scannedFiles } from "./provenance";
import type { Provenance } from "./provenance";
import { scanFields } from "./scan";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (file: string) => readFileSync(join(ui, "src", file), "utf8");

/** The provenance values that must never render free text. */
const NOT_FREE_TEXT: Provenance[] = ["DERIVE", "DEFAULT", "CARRY"];

const rendered = scannedFiles.map((file) => ({ file, elements: scanFields(read(file)) }));
const entries = new Map(fields.map((field) => [field.id, field]));

describe("field provenance (MSW-141)", () => {
  it("gives every rendered field a provenance entry", () => {
    for (const { file, elements } of rendered) {
      for (const element of elements) {
        if (element.dynamicField) continue;
        expect(
          element.field,
          `${file}:${element.line} <${element.tag}> has no data-field`,
        ).not.toBeNull();
        const entry = entries.get(element.field!);
        expect(
          entry,
          `${file}:${element.line} field "${element.field}" has no entry`,
        ).toBeDefined();
        expect(entry?.file, `field "${element.field}" names the wrong file`).toBe(file);
        expect(
          entry?.control,
          `field "${element.field}" is a ${element.widget} control in the code`,
        ).toBe(element.widget);
        if (entry?.readOnly !== undefined) {
          expect(element.readOnly, `field "${element.field}" read-only`).toBe(entry.readOnly);
        }
        if (entry?.provenance === "DERIVE") {
          expect(element.readOnly, `field "${element.field}" is DERIVE and must be read-only`).toBe(
            true,
          );
        }
      }
    }
  });

  it("records every field id that is an expression", () => {
    for (const { file, elements } of rendered) {
      const dynamic = elements.filter((element) => element.dynamicField).length;
      const pinned = dynamicFields.find((entry) => entry.file === file)?.count ?? 0;
      expect(dynamic, `${file} has ${dynamic} expression field ids, pinned ${pinned}`).toBe(pinned);
    }
  });

  it("renders no free text for a derived, default, or carried value", () => {
    for (const entry of fields) {
      if (!NOT_FREE_TEXT.includes(entry.provenance)) continue;
      expect(
        entry.control,
        `"${entry.id}" is ${entry.provenance} and must not render free text`,
      ).toBe("choice");
    }
  });

  it("keeps no entry without a control in the code", () => {
    for (const { file } of rendered) {
      const source = read(file);
      const named = new Set<string>([
        ...[...source.matchAll(/(?:data-field|fieldId|field)="([^"]+)"/g)].map(
          (match) => match[1]!,
        ),
        ...scanFields(source)
          .map((element) => element.field)
          .filter((field): field is string => Boolean(field)),
      ]);
      for (const entry of fields) {
        if (entry.file !== file) continue;
        expect(named.has(entry.id), `"${entry.id}" has no field in ${entry.file}`).toBe(true);
      }
    }
  });

  it("names every field once", () => {
    const ids = fields.map((field) => field.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("pins the fields that wait for their flow", () => {
    for (const pending of pendingFields) {
      const count = scanFields(read(pending.file)).length;
      expect(count, `${pending.file} has ${count} fields, pinned ${pending.count}`).toBe(
        pending.count,
      );
    }
  });
});
