"""Tells what a program's data holds."""

import drops


def untold(elf):
    """What the file does not tell of its addresses and its data."""
    data = [name for name in drops.DATA_SECTIONS if name in elf.sections]

    def silent(places, names):
        spans = {name: range(each.addr, each.addr + each.size) for name in names if (each := elf.sections.get(name)) and each.size}
        return ", ".join(name for name, span in spans.items() if not any(at in span for at in places))

    errors = []
    if names := silent(elf.pointers, [".text", *data]):
        errors.append(f"the linker lists no address in {names}: link with --emit-relocs")
    if names := silent(elf.starts, data):
        errors.append(f"no $d symbol marks an object in {names}: do not strip the file")
    return errors
