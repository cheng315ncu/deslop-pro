import { small, medium, large, extra } from "./metrics.js";
import { label } from "./reading.js";

export function sameLine(v) {
  label(v); return `${small(v)} ${medium(v)} ${large(v)} ${extra(v)}`;
}

export function mixedSources(v) {
  return `${label(v)} ${small(v)} ${medium(v)} ${large(v)} ${extra(v)}`;
}
