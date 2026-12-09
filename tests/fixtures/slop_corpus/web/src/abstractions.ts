// expect: speculative-abstraction
interface PriceSource {
  quote(units: number): number;
}

class LocalPriceSource implements PriceSource {
  quote(units: number): number {
    return units * 4;
  }
}

function calculatePrice(source: PriceSource, units: number): number {
  return source.quote(units);
}

export function currentPrice(units: number): number {
  return calculatePrice(new LocalPriceSource(), units);
}

// expect: speculative-abstraction
interface CatalogRefresh {
  refresh(): void;
}

// clean: speculative-abstraction
interface MessageSink {
  push(message: string): void;
}

export class NoticeBoard implements MessageSink {
  readonly messages: string[] = [];

  push(message: string): void {
    this.messages.push(message);
  }
}

export class CountingSink implements MessageSink {
  count = 0;

  push(_message: string): void {
    this.count += 1;
  }
}

export function announce(sink: MessageSink): void {
  sink.push("ready");
}
