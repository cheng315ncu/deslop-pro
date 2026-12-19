from dataclasses import dataclass

from .abstractions import current_price


# expect: pass-through-chain
# expect: tramp-data param=units
def order_price(units: int) -> int:
    return _price_service(units)


# expect: pass-through-chain
def _price_service(units: int) -> int:
    return _price_manager(units)


def _price_manager(units: int) -> int:
    return current_price(units)


# clean: pass-through-chain
def small_order_price(units: int) -> int:
    return min(max(units, 1), 5) * 4


class Ticket:
    def label(self) -> str:
        return "admission"


# expect: thin-wrapper
class TicketView:
    def __init__(self, ticket: Ticket, number: int, owner: str, opened: bool) -> None:
        self._ticket = ticket
        self._number = number
        self._owner = owner
        self._opened = opened

    def number(self) -> int:
        return self._number

    def owner(self) -> str:
        return self._owner

    def is_open(self) -> bool:
        return self._opened

    def label(self) -> str:
        return self._ticket.label()


# clean: thin-wrapper
class TimeBudget:
    def __init__(self, balance: int, cap: int) -> None:
        self._balance = balance
        self._cap = cap

    def remaining(self) -> int:
        return self._balance

    def cap(self) -> int:
        return self._cap

    def reserve(self, minutes: int) -> bool:
        if minutes > self._balance:
            return False
        self._balance -= minutes
        return True

    def restore(self, minutes: int) -> None:
        self._balance = min(self._balance + minutes, self._cap)


@dataclass
class PrintOptions:
    copies: int
    page_count: int


# expect: tramp-data param=options
def print_draft(options: PrintOptions, title: str) -> int:
    subject = title.strip()
    return _draft_service(subject, options)


def _draft_service(title: str, options: PrintOptions) -> int:
    label = title.upper()
    return _enqueue_draft(options, label)


def _enqueue_draft(options: PrintOptions, label: str) -> int:
    has_label = bool(label)
    return _count_sheets(has_label, options)


def _count_sheets(has_label: bool, options: PrintOptions) -> int:
    return options.copies * options.page_count if has_label else 0


# clean: tramp-data
def print_proof(options: PrintOptions) -> int:
    duplex = options.page_count > 1
    return _count_sheets(duplex, options)
