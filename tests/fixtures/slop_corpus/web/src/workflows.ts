import { currentPrice } from "./abstractions.ts";

// expect: pass-through-chain
// expect: tramp-data param=units
export function orderPrice(units: number): number {
  return priceService(units);
}

// expect: pass-through-chain
function priceService(units: number): number {
  return priceManager(units);
}

function priceManager(units: number): number {
  return currentPrice(units);
}

// clean: pass-through-chain
export function smallOrderPrice(units: number): number {
  return Math.min(Math.max(units, 1), 5) * 4;
}

interface Ticket {
  label(): string;
}

// expect: thin-wrapper
export class TicketView {
  private readonly ticket: Ticket;
  private readonly ticketNumber: number;
  private readonly ticketOwner: string;
  private readonly opened: boolean;

  constructor(ticket: Ticket, number: number, owner: string, opened: boolean) {
    this.ticket = ticket;
    this.ticketNumber = number;
    this.ticketOwner = owner;
    this.opened = opened;
  }

  number(): number {
    return this.ticketNumber;
  }

  owner(): string {
    return this.ticketOwner;
  }

  isOpen(): boolean {
    return this.opened;
  }

  label(): string {
    return this.ticket.label();
  }
}

// clean: thin-wrapper
export class TimeBudget {
  private balance = 15;
  private readonly limit = 30;

  remaining(): number {
    return this.balance;
  }

  cap(): number {
    return this.limit;
  }

  reserve(minutes: number): boolean {
    if (minutes > this.balance) return false;
    this.balance -= minutes;
    return true;
  }

  restore(minutes: number): void {
    this.balance = Math.min(this.balance + minutes, this.limit);
  }
}

type PrintOptions = { copies: number; pageCount: number };

// expect: tramp-data param=options
export function printDraft(options: PrintOptions, title: string): number {
  const subject = title.trim();
  return draftService(subject, options);
}

function draftService(title: string, options: PrintOptions): number {
  const label = title.toUpperCase();
  return enqueueDraft(options, label);
}

function enqueueDraft(options: PrintOptions, label: string): number {
  const hasLabel = label.length > 0;
  return countSheets(hasLabel, options);
}

function countSheets(hasLabel: boolean, options: PrintOptions): number {
  return hasLabel ? options.copies * options.pageCount : 0;
}

// clean: tramp-data
export function printProof(options: PrintOptions): number {
  const duplex = options.pageCount > 1;
  return countSheets(duplex, options);
}
