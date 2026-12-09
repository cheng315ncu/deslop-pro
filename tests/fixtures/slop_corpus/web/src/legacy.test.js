import assert from "node:assert/strict";
import test from "node:test";
import { defaultBudget, readBudget } from "./legacy.js";

// expect: hollow-test
test("loads a malformed budget", () => {
  defaultBudget("missing");
});

// clean: hollow-test
test("exposes a malformed budget error", () => {
  const outcome = readBudget("missing");
  assert.match(outcome.error.message, /must be a non-negative integer/);
});
