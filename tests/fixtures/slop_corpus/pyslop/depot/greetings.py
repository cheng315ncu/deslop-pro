from dataclasses import dataclass

from . import common, geometry


@dataclass
class RequestContext:
    locale: str
    user_id: int


class Greeter:
    # expect: tramp-data param=context
    def greet(self, context: RequestContext, name: str) -> str:
        trimmed = name.strip()
        return self._compose(context, trimmed)

    def _compose(self, context: RequestContext, name: str) -> str:
        title = f"Dear {common.initials(name)}"
        return self._localize(context=context, text=title)

    def _localize(self, context: RequestContext, text: str) -> str:
        collapsed = text.replace("  ", " ")
        return self._render(context, collapsed)

    def _render(self, context: RequestContext, text: str) -> str:
        return f"[{context.locale}#{context.user_id}] {text}"

    # clean: tramp-data
    def farewell(self, context: RequestContext, name: str) -> str:
        return self._sign_off(context, name.strip())

    def _sign_off(self, context: RequestContext, name: str) -> str:
        if not context.locale:
            return f"Bye {name}"
        return self._render(context, name)


# clean: tramp-data
def short_greeting(context: RequestContext, name: str) -> str:
    shouted = name.upper()
    return Greeter()._localize(context, shouted)


def seat_quadrant(x: int, y: int) -> int:
    return geometry.quadrant(geometry.Point(x, y))
