from typing import Protocol

from . import common, geometry


class ExportJob:
    # expect: boolean-trap
    def __init__(self, name, dry_run=False, force=False, verbose=False):
        self.name = name
        self.dry_run = dry_run
        self.force = force
        self.verbose = verbose
        self.origin = (0, 0, 0)

    # clean: boolean-trap
    def place(self, x: int, y: int, z: int, w: int, h: int, d: int, scale: int) -> None:
        self.origin = (x * scale + w, y * scale + h, z * scale + d)

    def describe(self) -> str:
        text = common.slugify(self.name)
        if self.dry_run:
            text += " (dry run)"
        if self.force:
            text += " (forced)"
        if self.verbose:
            text += " (verbose)"
        return text


# clean: boolean-trap
def plan_export(name: str, *, dry_run: bool = False, force: bool = False, verbose: bool = False) -> str:
    if dry_run:
        return f"{name} (dry run)"
    if force:
        return f"{name} (forced)"
    return f"{name} (verbose)" if verbose else name


# clean: speculative-abstraction
class Notifier(Protocol):
    def send(self, message: str) -> None: ...


def announce_export(job: ExportJob, notifier: Notifier) -> None:
    notifier.send(job.describe())


def queue_order(queue: list[int], order: int, total_price: int) -> int:
    # expect: parrot-comment
    # Append order to queue.
    queue.append(order)
    # clean: parrot-comment
    # Orders above 500 skip review because finance settles them by hand.
    if total_price > 500:
        return 0
    # expect: parrot-comment
    # Return the total price.
    return total_price


def hold_order(queue: list[int], order: int, file_handle: list[bytes]) -> None:
    # clean: parrot-comment
    # Queue order before charging so a declined card can be retried.
    queue.append(order)
    # expect: parrot-comment
    # Clear the file handle.
    file_handle.clear()


# clean: feature-envy
def sensor_readout(kelvin: float, channel: int, corner: tuple[int, int]) -> str:
    start = geometry.origin()
    far = geometry.Point(*corner)
    centre = geometry.midpoint(start, far)
    return (
        f"{common.kelvin_to_celsius(kelvin):.1f}C ch{common.hex_byte(channel)} "
        f"d={geometry.manhattan(start, far)} inside={geometry.is_inside(centre, far)}"
    )
