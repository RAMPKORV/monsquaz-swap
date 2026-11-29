// Timeout and concurrency helpers for the design gate.
//
// The gate drives a browser over a page matrix. A browser call can stall
// forever when the renderer runs out of resources, so every step needs a
// deadline that names the page and the step. scripts/design-runs.test.mjs
// covers the helpers with node:test.

/** A gate step that did not finish before its deadline. */
export class DesignStepError extends Error {
  constructor({ page, step, timeoutMs }) {
    super(
      `${page}: ${step} did not finish within ${Math.round(timeoutMs / 1000)}s`,
    );
    this.name = "DesignStepError";
    this.page = page;
    this.step = step;
    this.timeoutMs = timeoutMs;
  }
}

/**
 * Run one asynchronous step with a deadline. `page` names the page under test
 * and `step` names the browser action, so the error is actionable.
 */
export async function runStep(page, step, action, timeoutMs) {
  let timer;
  const deadline = new Promise((resolve, reject) => {
    timer = setTimeout(
      () => reject(new DesignStepError({ page, step, timeoutMs })),
      timeoutMs,
    );
  });
  try {
    return await Promise.race([Promise.resolve().then(action), deadline]);
  } catch (error) {
    if (error instanceof DesignStepError) {
      throw error;
    }
    // A browser error must name the page and the step too.
    const wrapped = new Error(`${page}: ${step}: ${error.message}`, {
      cause: error,
    });
    wrapped.name = error.name ?? "Error";
    wrapped.page = page;
    wrapped.step = step;
    throw wrapped;
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Run `worker` over `items` with at most `limit` tasks in flight. Keep the
 * input order in the result. Stop at the first failure and throw it, so a
 * broken page cannot hold the rest of the gate open.
 */
export async function runPool(items, limit, worker) {
  const results = new Array(items.length);
  const queue = items.entries();
  const size = Math.max(1, Math.min(limit, items.length));
  let failure = null;
  const runners = Array.from({ length: size }, async () => {
    for (const [index, item] of queue) {
      if (failure) {
        return;
      }
      try {
        results[index] = await worker(item, index);
      } catch (error) {
        failure = failure ?? error;
        return;
      }
    }
  });
  await Promise.all(runners);
  if (failure) {
    throw failure;
  }
  return results;
}

/**
 * Apply `--only <name[,name]>` to the page matrix. An unknown name fails, so a
 * typo cannot report a green gate on no pages.
 */
export function selectPages(pages, only) {
  if (!only) {
    return pages;
  }
  const wanted = only
    .split(",")
    .map((name) => name.trim())
    .filter(Boolean);
  const known = new Set(pages.map((page) => page.id));
  const unknown = wanted.filter((name) => !known.has(name));
  if (unknown.length > 0) {
    throw new Error(
      `--only: unknown page ${unknown.join(", ")}. Known pages: ${pages
        .map((page) => page.id)
        .join(", ")}`,
    );
  }
  return pages.filter((page) => wanted.includes(page.id));
}
