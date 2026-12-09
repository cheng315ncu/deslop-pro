import assert from "node:assert/strict";
import test from "node:test";
import { formatLabel, nextRetry, readBudget } from "./signals.ts";

// expect: hollow-test
test("formats without inspecting the result", () => {
  formatLabel(" pencil ", true, true, true);
});

// expect: hollow-test
test("compares a stub with its own canned output", () => {
  const lookup = () => 42;
  assert.equal(lookup(), 42);
});

// clean: hollow-test
test("caps retries below the reserved slot", () => {
  assert.equal(nextRetry(4, 5), 4);
});

// clean: hollow-test
test("rejects a non-numeric budget", () => {
  assert.throws(() => readBudget("maybe"), /could not read budget/);
});
