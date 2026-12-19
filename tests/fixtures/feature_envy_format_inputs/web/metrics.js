export function small(v) { return v + 1; }
export function medium(v) { return small(v) * 2; }
export function large(v) { return medium(v) * 3; }
export function extra(v) { return large(v) * 4; }
