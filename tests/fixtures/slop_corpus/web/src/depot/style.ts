import { hexByte, kelvinToCelsius, slugify } from "./common.ts";
import { isInside, manhattan, midpoint, origin, Point } from "./geometry.ts";

export class ExportJob {
  readonly name: string;
  readonly dryRun: boolean;
  readonly force: boolean;
  readonly verbose: boolean;
  origin: [number, number, number] = [0, 0, 0];

  // expect: boolean-trap
  constructor(name: string, dryRun = false, force = false, verbose = false) {
    this.name = name;
    this.dryRun = dryRun;
    this.force = force;
    this.verbose = verbose;
  }

  // clean: boolean-trap
  place(x: number, y: number, z: number, w: number, h: number, d: number, scale: number): void {
    this.origin = [x * scale + w, y * scale + h, z * scale + d];
  }

  describe(): string {
    let text = slugify(this.name);
    if (this.dryRun) text += " (dry run)";
    if (this.force) text += " (forced)";
    if (this.verbose) text += " (verbose)";
    return text;
  }
}

// expect: boolean-trap
export function exportNow(name: string, dryRun?: boolean, force?: boolean, verbose?: boolean): string {
  return new ExportJob(name, dryRun, force, verbose).describe();
}

export interface ExportFlags {
  dryRun?: boolean;
  force?: boolean;
}

// clean: boolean-trap
export function planExport(name: string, { dryRun = false, force = false }: ExportFlags = {}): string {
  if (dryRun) return `${name} (dry run)`;
  return force ? `${name} (forced)` : name;
}

export interface Notifier {
  send(message: string): void;
}

export function announceExport(job: ExportJob, notifier: Notifier): void {
  notifier.send(job.describe());
}

export function queueOrder(queue: number[], order: number, totalPrice: number): number {
  // expect: parrot-comment
  // Push order to queue.
  queue.push(order);
  // clean: parrot-comment
  // Orders above 500 skip review because finance settles them by hand.
  if (totalPrice > 500) return 0;
  // expect: parrot-comment
  // Return the total price.
  return totalPrice;
}

export function holdOrder(queue: number[], order: number, fileHandle: { close(): void }): void {
  // clean: parrot-comment
  // Queue order before charging so a declined card can be retried.
  queue.push(order);
  // expect: parrot-comment
  // Close the file handle.
  fileHandle.close();
}

// clean: feature-envy
export function sensorReadout(kelvin: number, channel: number, corner: [number, number]): string {
  const start = origin();
  const far = new Point(...corner);
  const centre = midpoint(start, far);
  return `${kelvinToCelsius(kelvin).toFixed(1)}C ch${hexByte(channel)} d=${manhattan(start, far)} inside=${isInside(centre, far)}`;
}
