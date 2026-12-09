import type { Address } from "./addresses.ts";
import { plural, slugify } from "./common.ts";
import { boundingWidth, Point } from "./geometry.ts";

export class Courier {
  readonly name: string;
  private readonly baseFee: number;

  constructor(name: string, baseFee: number) {
    this.name = name;
    this.baseFee = baseFee;
  }

  fee(domestic: boolean): number {
    return domestic ? this.baseFee : this.baseFee * 3;
  }

  // expect: feature-envy
  customsForm(address: Address): string {
    const street = address.streetLine();
    const city = address.cityLine();
    const country = address.countryCode();
    const domestic = address.isDomestic("TW");
    return `${street} / ${city} / ${country} / domestic=${domestic}`;
  }
}

// expect: feature-envy
export function mailingLabel(address: Address): string {
  const street = address.streetLine();
  const city = address.cityLine();
  if (address.isDomestic("TW")) return `${street}\n${city}`;
  return `${street}\n${city}\n${address.countryCode()}`;
}

// clean: feature-envy
export function deliveryQuote(courier: Courier, address: Address): string {
  const fee = courier.fee(address.isDomestic("TW"));
  return `${courier.name}: ${fee}`;
}

// clean: feature-envy
export function dispatchNote(courier: Courier, address: Address, stops: number, route: [number, number][]): string {
  const span = boundingWidth(route.map(([x, y]) => new Point(x, y)));
  return `${courier.name} to ${address.cityLine()} via ${plural(stops, "stop")} (${span}) ${slugify(courier.name)}`;
}
