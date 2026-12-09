export class Address {
  private readonly street: string;
  private readonly city: string;
  private readonly postcode: string;
  private readonly country: string;

  constructor(street: string, city: string, postcode: string, country: string) {
    this.street = street.trim();
    this.city = city.trim();
    this.postcode = postcode.trim();
    this.country = country.trim();
  }

  streetLine(): string {
    return this.street.split(/\s+/).join(" ");
  }

  cityLine(): string {
    return `${this.postcode.toUpperCase()} ${this.city}`;
  }

  countryCode(): string {
    return this.country.slice(0, 2).toUpperCase();
  }

  isDomestic(home: string): boolean {
    return this.countryCode() === home;
  }
}
