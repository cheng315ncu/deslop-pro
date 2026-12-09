import assert from "node:assert/strict";
import test, { mock } from "node:test";
import { announceExport, ExportJob, planExport, queueOrder } from "./style.ts";

// expect: hollow-test
test("builds an export job", () => {
  new ExportJob("daily", true, false, false);
});

// expect: hollow-test
test("prints the planned export", () => {
  console.log(planExport("daily", { dryRun: true }));
});

// expect: hollow-test
test("notifier receives a message", () => {
  const send = mock.fn((_message: string) => {});
  send("daily");
  assert.equal(send.mock.callCount(), 1);
});

// clean: hollow-test
test("plans each flag combination", () => {
  const cases: [Parameters<typeof planExport>[1], string][] = [
    [{}, "daily"],
    [{ dryRun: true }, "daily (dry run)"],
  ];
  for (const [flags, expected] of cases) {
    assert.equal(planExport("daily", flags), expected);
  }
});

// clean: hollow-test
test("announces the described export", () => {
  const send = mock.fn((_message: string) => {});
  announceExport(new ExportJob("Daily Run", true), { send });
  assert.deepEqual(send.mock.calls.map((call) => call.arguments), [["daily-run (dry run)"]]);
});

// clean: hollow-test
test("queues large orders without review", () => {
  const queue: number[] = [];
  assert.equal(queueOrder(queue, 7, 900), 0);
  assert.deepEqual(queue, [7]);
});
