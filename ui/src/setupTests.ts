import "@testing-library/jest-dom/vitest";
import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";
import { resetDemoEvent } from "./data/demoStore";

// The demo client has deliberate delays (up to 420 ms). A loaded CI worker
// must still see the result, so the default 1 s async timeout is too tight.
// The demo client has deliberate pauses (up to 420 ms). One timeout keeps the
// loaded-CI and loaded-local behaviour identical.
configure({ asyncUtilTimeout: 8_000 });

// MSW-277: a host action the preview applied must not leak into the next test.
afterEach(() => {
  cleanup();
  resetDemoEvent();
});
