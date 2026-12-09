export function parseBudget(input: string): number {
  const amount = Number(input);
  if (!Number.isInteger(amount) || amount < 0 || input.trim() === "") {
    throw new Error("budget must be a non-negative integer");
  }
  return amount;
}

export function discardBudget(input: string): void {
  try {
    parseBudget(input);
    // expect: swallowed-error
  } catch (_error) {
    // Best effort.
  }
}

export function logBudget(input: string): void {
  try {
    parseBudget(input);
    // expect: swallowed-error
  } catch (error) {
    console.log(error);
  }
}

export function defaultBudget(input: string): number[] {
  try {
    return [parseBudget(input)];
    // expect: silent-fallback
  } catch {
    return [];
  }
}

export function readBudget(input: string): number {
  try {
    return parseBudget(input);
    // clean: swallowed-error
    // clean: silent-fallback
  } catch (cause) {
    throw new Error("could not read budget", { cause });
  }
}

// expect: boolean-trap
export function formatLabel(text: string, uppercase: boolean, trim: boolean, bracket: boolean): string {
  let label = trim ? text.trim() : text;
  if (uppercase) label = label.toUpperCase();
  return bracket ? `[${label}]` : label;
}

// expect: boolean-trap arity=8
export function rowTotal(a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number): number {
  return a + b + c + d + e + f + g + h;
}

// clean: boolean-trap
export function shortLabel(text: string, trim: boolean, uppercase: boolean): string {
  const label = trim ? text.trim() : text;
  return uppercase ? label.toUpperCase() : label;
}

export function nextRetry(retryCount: number, limit: number, increment = 1): number {
  // expect: parrot-comment
  // Increment retry count.
  retryCount += increment;
  // clean: parrot-comment
  // The scheduler keeps one slot reserved for recovery.
  return Math.min(retryCount, limit - 1);
}
