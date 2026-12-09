import { parseBudget } from "./signals.ts";

export function defaultBudget(raw) {
  try {
    return { amount: parseBudget(raw), unit: "credits" };
    // expect: silent-fallback
  } catch {
    return null;
  }
}

export function recordBudget(raw, record) {
  try {
    record(parseBudget(raw));
    // expect: swallowed-error
  } catch {}
}

export function readBudget(raw) {
  try {
    return parseBudget(raw);
    // clean: silent-fallback
  } catch (cause) {
    return { error: cause };
  }
}

export function prepareCheckpoint(checkpointId, nextCheckpointId) {
  // expect: parrot-comment
  // Set checkpoint ID.
  checkpointId = nextCheckpointId;
  return checkpointId;
}
