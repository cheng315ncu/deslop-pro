import { initials } from "./common.ts";
import { Point, quadrant } from "./geometry.ts";

export interface RequestContext {
  locale: string;
  userId: number;
}

export class Greeter {
  // expect: tramp-data param=context
  greet(context: RequestContext, name: string): string {
    const trimmed = name.trim();
    return this.compose(context, trimmed);
  }

  private compose(context: RequestContext, name: string): string {
    const title = `Dear ${initials(name)}`;
    return this.localize(context, title);
  }

  localize(context: RequestContext, text: string): string {
    const collapsed = text.replaceAll("  ", " ");
    return this.render(context, collapsed);
  }

  private render(context: RequestContext, text: string): string {
    return `[${context.locale}#${context.userId}] ${text}`;
  }

  // clean: tramp-data
  farewell(context: RequestContext, name: string): string {
    return this.signOff(context, name.trim());
  }

  private signOff(context: RequestContext, name: string): string {
    if (context.locale === "") return `Bye ${name}`;
    return this.render(context, name);
  }
}

// clean: tramp-data
export function shortGreeting(context: RequestContext, name: string): string {
  const shouted = name.toUpperCase();
  return new Greeter().localize(context, shouted);
}

export function seatQuadrant(x: number, y: number): number {
  return quadrant(new Point(x, y));
}
