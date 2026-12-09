import { daysInFebruary, isLeapYear } from "./common.ts";
import { mirrorX, Point, quadrant, translate } from "./geometry.ts";

// expect: speculative-abstraction
interface Repository<T> {
  find(id: number): T | undefined;
  insert(id: number, value: T): void;
}

class MemoryRepository<T> implements Repository<T> {
  private readonly rows = new Map<number, T>();

  find(id: number): T | undefined {
    return this.rows.get(id);
  }

  insert(id: number, value: T): void {
    this.rows.set(id, value);
  }
}

function rememberName(repository: Repository<string>, id: number, name: string): boolean {
  repository.insert(id, name.trim());
  return repository.find(id) !== undefined;
}

export function rememberGuest(id: number, name: string): boolean {
  return rememberName(new MemoryRepository<string>(), id, name);
}

// expect: speculative-abstraction
abstract class Exporter {
  abstract write(rows: string[]): string;
}

class CsvExporter extends Exporter {
  write(rows: string[]): string {
    return rows.join(",");
  }
}

export function exportRows(rows: string[]): string {
  const exporter: Exporter = new CsvExporter();
  return exporter.write(rows);
}

// clean: speculative-abstraction
interface Weighted {
  weight(): number;
}

class Parcel implements Weighted {
  readonly grams: number;

  constructor(grams: number) {
    this.grams = grams;
  }

  weight(): number {
    return this.grams;
  }
}

class Pallet implements Weighted {
  private readonly parcels: Parcel[];
  private readonly frameGrams: number;

  constructor(parcels: Parcel[], frameGrams: number) {
    this.parcels = parcels;
    this.frameGrams = frameGrams;
  }

  weight(): number {
    return this.frameGrams + this.parcels.reduce((sum, parcel) => sum + parcel.weight(), 0);
  }
}

function heaviest(...items: Weighted[]): number {
  return Math.max(0, ...items.map((item) => item.weight()));
}

export function heaviestLoad(parcelGrams: number, frameGrams: number): number {
  const parcel = new Parcel(parcelGrams);
  return heaviest(parcel, new Pallet([parcel], frameGrams));
}

// clean: speculative-abstraction
export interface Clock {
  now(): number;
}

class FixedClock implements Clock {
  now(): number {
    return 9;
  }
}

export function startingClock(): Clock {
  return new FixedClock();
}

export function februarySlots(year: number): [boolean, number] {
  return [isLeapYear(year), daysInFebruary(year)];
}

export function shiftedBay(x: number, y: number): number {
  return quadrant(mirrorX(translate(new Point(x, y), 2, -1)));
}
