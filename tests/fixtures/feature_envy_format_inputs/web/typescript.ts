import { small, medium, large, extra } from "./metrics.js";
import { label } from "./reading.js";

export function sameLine(v: number) {
  label(v); return `${small(v)} ${medium(v)} ${large(v)} ${extra(v)}`;
}

export function mixedSources(v: number) {
  return `${label(v)} ${small(v)} ${medium(v)} ${large(v)} ${extra(v)}`;
}
