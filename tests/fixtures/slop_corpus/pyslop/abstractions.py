from abc import ABC, abstractmethod


# expect: speculative-abstraction
class _PriceSource(ABC):
    @abstractmethod
    def quote(self, units: int) -> int:
        raise NotImplementedError


class _FixedPrice(_PriceSource):
    def quote(self, units: int) -> int:
        return units * 4


def _calculate(source: _PriceSource, units: int) -> int:
    return source.quote(units)


def current_price(units: int) -> int:
    return _calculate(_FixedPrice(), units)


# expect: speculative-abstraction
class _CatalogRefresh(ABC):
    @abstractmethod
    def refresh(self) -> None:
        raise NotImplementedError


# clean: speculative-abstraction
class _MessageSink(ABC):
    @abstractmethod
    def push(self, message: str) -> None:
        raise NotImplementedError


class NoticeBoard(_MessageSink):
    def __init__(self) -> None:
        self.messages: list[str] = []

    def push(self, message: str) -> None:
        self.messages.append(message)


def announce(sink: _MessageSink) -> None:
    sink.push("ready")
