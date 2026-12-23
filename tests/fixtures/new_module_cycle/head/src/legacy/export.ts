export function exportOrders(
  path: string,
  overwrite: boolean,
  compress: boolean,
  notify: boolean,
): string {
  const flags = [overwrite, compress, notify].filter(Boolean).length;
  return `${path}?flags=${flags}`;
}
