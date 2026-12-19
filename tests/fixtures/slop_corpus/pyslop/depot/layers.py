from . import common


class _OrderRepository:
    def __init__(self) -> None:
        self._rows: dict[int, int] = {}

    def load_units(self, order_id: int) -> int | None:
        return self._rows.get(order_id)

    def save_units(self, order_id: int, units: int) -> None:
        self._rows[order_id] = max(units, 1)


class _OrderManager:
    def __init__(self, repository: _OrderRepository) -> None:
        self._repository = repository

    def load_units(self, order_id: int) -> int | None:
        return self._repository.load_units(order_id)

    # clean: pass-through-chain
    def save_units(self, order_id: int, units: int) -> None:
        self._repository.save_units(order_id, units)


class _OrderService:
    def __init__(self, manager: _OrderManager) -> None:
        self._manager = manager

    # expect: pass-through-chain
    def load_units(self, order_id: int) -> int | None:
        return self._manager.load_units(order_id)


class OrderController:
    def __init__(self, service: _OrderService) -> None:
        self._service = service

    # expect: pass-through-chain
    # expect: tramp-data param=order_id
    def load_units(self, order_id: int) -> int | None:
        return self._service.load_units(order_id)


class _ReceiptService:
    def receipt_total(self, units: int) -> int:
        return units * 3 + 1


class ReceiptController:
    def __init__(self, service: _ReceiptService) -> None:
        self._service = service

    # clean: pass-through-chain
    def receipt_total(self, units: int) -> int:
        if units == 0:
            return 0
        return self._service.receipt_total(units)


class _Inventory:
    def __init__(self) -> None:
        self._counts: dict[str, int] = {}

    def count(self, sku: str) -> int:
        return self._counts.get(sku, 0)

    def add(self, sku: str, units: int) -> None:
        self._counts[sku] = self._counts.get(sku, 0) + units

    def remove(self, sku: str, units: int) -> bool:
        if self._counts.get(sku, 0) < units:
            return False
        self._counts[sku] -= units
        return True

    def fill_percent(self, capacity: int) -> int:
        return common.clamp_percent(sum(self._counts.values()) * 100 // max(capacity, 1))

    def median_count(self) -> int | None:
        return common.median(list(self._counts.values()))


# expect: thin-wrapper
class InventoryFacade:
    def __init__(self, inventory: _Inventory) -> None:
        self._inventory = inventory

    def count(self, sku: str) -> int:
        return self._inventory.count(sku)

    def add(self, sku: str, units: int) -> None:
        self._inventory.add(sku, units)

    def remove(self, sku: str, units: int) -> bool:
        return self._inventory.remove(sku, units)

    def fill_percent(self, capacity: int) -> int:
        return self._inventory.fill_percent(capacity)


# clean: thin-wrapper
class Shelf:
    def __init__(self, label: str, capacity: int) -> None:
        self._label = label
        self._capacity = capacity
        self._stored = 0

    def label(self) -> str:
        return self._label

    def capacity(self) -> int:
        return self._capacity

    def stored(self) -> int:
        return self._stored

    def store(self, units: int) -> int:
        accepted = min(units, self._capacity - self._stored)
        self._stored += accepted
        return accepted

    def free_space(self) -> int:
        return max(self._capacity - self._stored, 0)


# clean: thin-wrapper
class Badge:
    def __init__(self, name: str, level: int, active: bool) -> None:
        self._name = name
        self._level = level
        self._active = active

    def name(self) -> str:
        return self._name

    def level(self) -> int:
        return self._level

    def is_active(self) -> bool:
        return self._active
