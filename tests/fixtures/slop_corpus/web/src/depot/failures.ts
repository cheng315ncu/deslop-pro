import { readFile, stat, writeFile } from "node:fs/promises";

export function saveSnapshot(path: string, body: string): Promise<void> {
  // expect: swallowed-error
  return writeFile(path, body).catch(() => {});
}

export async function logSnapshot(path: string, body: string): Promise<void> {
  try {
    await writeFile(path, body);
    // expect: swallowed-error
  } catch (error) {
    console.error("snapshot failed", error);
  }
}

export async function loadSnapshots(paths: string[]): Promise<string[]> {
  const bodies: string[] = [];
  for (const path of paths) {
    try {
      bodies.push(await readFile(path, "utf8"));
      // expect: swallowed-error
    } catch {
      continue;
    }
  }
  return bodies;
}

export async function storeSnapshot(path: string, body: string): Promise<void> {
  try {
    await writeFile(path, body);
    // clean: swallowed-error
  } catch (cause) {
    throw new Error(`snapshot ${path}`, { cause });
  }
}

export function snapshotLines(path: string): Promise<string[]> {
  return (
    readFile(path, "utf8")
      .then((text) => text.split("\n"))
      // expect: silent-fallback
      .catch(() => [])
  );
}

export async function snapshotOwners(path: string): Promise<Record<string, number>> {
  try {
    return JSON.parse(await readFile(path, "utf8"));
    // expect: silent-fallback
  } catch {
    return {};
  }
}

export async function snapshotSize(path: string): Promise<number> {
  try {
    return (await stat(path)).size;
    // expect: silent-fallback
  } catch (_error) {
    return 0;
  }
}

// clean: silent-fallback
export function shelfStock(stock: Map<string, number>, sku: string): number {
  return stock.get(sku) ?? 0;
}

export async function snapshotExists(path: string): Promise<boolean> {
  try {
    await stat(path);
    return true;
    // clean: swallowed-error
    // clean: silent-fallback
  } catch (error) {
    if ((error as { code?: string }).code === "ENOENT") return false;
    throw error;
  }
}
