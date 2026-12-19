import { clampPercent, median } from "./common.ts";

class OrderRepository {
  private readonly rows = new Map<number, number>();

  // expect: tramp-data param=id
  loadUnits(id: number): number | undefined {
    return this.rows.get(id);
  }

  saveUnits(id: number, units: number): void {
    this.rows.set(id, Math.max(units, 1));
  }
}

class OrderManager {
  private readonly repository: OrderRepository;

  constructor(repository: OrderRepository) {
    this.repository = repository;
  }

  loadUnits(id: number): number | undefined {
    return this.repository.loadUnits(id);
  }

  // clean: pass-through-chain
  saveUnits(id: number, units: number): void {
    this.repository.saveUnits(id, units);
  }
}

class OrderService {
  private readonly manager: OrderManager;

  constructor(manager: OrderManager) {
    this.manager = manager;
  }

  // expect: pass-through-chain
  loadUnits(id: number): number | undefined {
    return this.manager.loadUnits(id);
  }
}

export class OrderController {
  private readonly service: OrderService;

  constructor(service: OrderService) {
    this.service = service;
  }

  // expect: pass-through-chain
  loadUnits(id: number): number | undefined {
    return this.service.loadUnits(id);
  }
}

class ReceiptService {
  receiptTotal(units: number): number {
    return units * 3 + 1;
  }
}

export class ReceiptController {
  private readonly service = new ReceiptService();

  // clean: pass-through-chain
  receiptTotal(units: number): number {
    if (units === 0) return 0;
    return this.service.receiptTotal(units);
  }
}

class Inventory {
  private readonly counts = new Map<string, number>();

  count(sku: string): number {
    return this.counts.get(sku) ?? 0;
  }

  add(sku: string, units: number): void {
    this.counts.set(sku, this.count(sku) + units);
  }

  remove(sku: string, units: number): boolean {
    if (this.count(sku) < units) return false;
    this.counts.set(sku, this.count(sku) - units);
    return true;
  }

  fillPercent(capacity: number): number {
    const total = [...this.counts.values()].reduce((sum, count) => sum + count, 0);
    return clampPercent(Math.floor((total * 100) / Math.max(capacity, 1)));
  }

  medianCount(): number | undefined {
    return median([...this.counts.values()]);
  }
}

// expect: thin-wrapper
export class InventoryFacade {
  private readonly inventory = new Inventory();

  count(sku: string): number {
    return this.inventory.count(sku);
  }

  add(sku: string, units: number): void {
    this.inventory.add(sku, units);
  }

  remove(sku: string, units: number): boolean {
    return this.inventory.remove(sku, units);
  }

  fillPercent(capacity: number): number {
    return this.inventory.fillPercent(capacity);
  }
}

// clean: thin-wrapper
export class Shelf {
  private readonly labelText: string;
  private readonly limit: number;
  private held = 0;

  constructor(labelText: string, limit: number) {
    this.labelText = labelText;
    this.limit = limit;
  }

  get label(): string {
    return this.labelText;
  }

  get capacity(): number {
    return this.limit;
  }

  get stored(): number {
    return this.held;
  }

  store(units: number): number {
    const accepted = Math.min(units, this.limit - this.held);
    this.held += accepted;
    return accepted;
  }

  freeSpace(): number {
    return Math.max(this.limit - this.held, 0);
  }
}

// clean: thin-wrapper
export class Badge {
  private readonly badgeName: string;
  private readonly badgeLevel: number;
  private readonly active: boolean;

  constructor(badgeName: string, badgeLevel: number, active: boolean) {
    this.badgeName = badgeName;
    this.badgeLevel = badgeLevel;
    this.active = active;
  }

  name(): string {
    return this.badgeName;
  }

  level(): number {
    return this.badgeLevel;
  }

  isActive(): boolean {
    return this.active;
  }
}
