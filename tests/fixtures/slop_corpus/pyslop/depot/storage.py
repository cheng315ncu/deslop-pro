from abc import ABC, abstractmethod
from typing import Generic, TypeVar

from . import common, geometry

T = TypeVar("T")


# expect: speculative-abstraction
class _Repository(ABC, Generic[T]):
    @abstractmethod
    def find(self, row_id: int) -> T | None:
        raise NotImplementedError

    @abstractmethod
    def insert(self, row_id: int, value: T) -> None:
        raise NotImplementedError


class _MemoryRepository(_Repository[T]):
    def __init__(self) -> None:
        self._rows: dict[int, T] = {}

    def find(self, row_id: int) -> T | None:
        return self._rows.get(row_id)

    def insert(self, row_id: int, value: T) -> None:
        self._rows[row_id] = value


def _remember_name(repository: _Repository[str], row_id: int, name: str) -> bool:
    repository.insert(row_id, name.strip())
    return repository.find(row_id) is not None


def remember_guest(row_id: int, name: str) -> bool:
    return _remember_name(_MemoryRepository(), row_id, name)


# clean: speculative-abstraction
class _Weighted(ABC):
    @abstractmethod
    def weight(self) -> int:
        raise NotImplementedError


class _Parcel(_Weighted):
    def __init__(self, grams: int) -> None:
        self._grams = grams

    def weight(self) -> int:
        return self._grams


class _Pallet(_Weighted):
    def __init__(self, parcels: list[_Parcel], frame_grams: int) -> None:
        self._parcels = parcels
        self._frame_grams = frame_grams

    def weight(self) -> int:
        return self._frame_grams + sum(parcel.weight() for parcel in self._parcels)


def _heaviest(*items: _Weighted) -> int:
    return max((item.weight() for item in items), default=0)


def heaviest_load(parcel_grams: int, frame_grams: int) -> int:
    parcel = _Parcel(parcel_grams)
    return _heaviest(parcel, _Pallet([parcel], frame_grams))


# clean: speculative-abstraction
class Clock(ABC):
    @abstractmethod
    def now(self) -> int:
        raise NotImplementedError


class _FixedClock(Clock):
    def now(self) -> int:
        return 9


def starting_clock() -> Clock:
    return _FixedClock()


def february_slots(year: int) -> tuple[bool, int]:
    return common.is_leap_year(year), common.days_in_february(year)


def shifted_bay(x: int, y: int) -> int:
    moved = geometry.translate(geometry.Point(x, y), 2, -1)
    return geometry.quadrant(geometry.mirror_x(moved))
