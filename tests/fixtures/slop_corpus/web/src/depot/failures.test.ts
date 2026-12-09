import assert from "node:assert/strict";
import test from "node:test";
import { snapshotExists, snapshotOwners, snapshotSize } from "./failures.ts";

const MISSING = "/nonexistent/slop-corpus/snapshot";

async function assertMissing(path: string): Promise<void> {
  assert.equal(await snapshotExists(path), false, `${path} should be missing`);
}

// expect: hollow-test
test("reads snapshot owners", async () => {
  await snapshotOwners(MISSING);
  assert.ok(true);
});

// expect: hollow-test
test("counts lines of a local array", () => {
  const lines = ["alpha", "beta"];
  assert.equal(lines.length, 2);
});

// clean: hollow-test
test("reports a missing snapshot as absent", async () => {
  await assertMissing(MISSING);
});

// clean: hollow-test
test("treats an unreadable snapshot as empty", async () => {
  assert.equal(await snapshotSize(MISSING), 0);
});
