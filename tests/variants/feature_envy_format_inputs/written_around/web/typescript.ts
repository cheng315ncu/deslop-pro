import { small, medium, large, extra } from "./metrics.js";
import { label } from "./reading.js";

export function commented(v: number) {
  return (
    // Shown in the status bar.
    `${label(v)} ${small(v)} ${medium(v)} ${large(v)} ${extra(v)}`
  );
}

export function stored(v: number) {
  const l = label(v);
  const s = small(v);
  const m = medium(v);
  const g = large(v);
  const e = extra(v);
  return `${l} ${s} ${m} ${g} ${e}`;
}

export function decided(v: number) {
  const l = label(v);
  const s = small(v);
  const m = medium(v);
  const g = large(v);
  const e = extra(v);
  if (s + m > g + e) return "";
  return `${l} ${s} ${m} ${g} ${e}`;
}
