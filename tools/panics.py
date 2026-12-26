"""The stack that a panic needs on top of the code that panicked.

Not counted: the formatters of the panic's own message, which any code can choose.
"""

import re

import call_sites
import stack_rules
from call_sites import PC, REGS

CONDITIONAL_RE = re.compile(rf"(.+?){call_sites.COND}")


class After:
    """The code that runs on a thread once it panics."""

    def __init__(self, funcs, names, frames, calls, direct, elf, tables, worst_stack):
        self.funcs, self.names, self.frames, self.calls, self.direct, self.elf = funcs, names, frames, calls, direct, elf
        self.worst_stack = worst_stack
        self.drops = {0, *funcs}
        self.by_name = {names[addr]: addr for addr in funcs}
        self.personalities = {self.by_name[name] for name in stack_rules.PERSONALITIES if name in self.by_name}
        self.hub, self.hook, self.is_screen = (self.by_name.get(name) for name in (stack_rules.PANIC_HUB, stack_rules.HOOK, stack_rules.IS_SCREEN))
        self.hooks = {table: names[method] for table, (_, method) in tables.items() if names.get(method, "").endswith(stack_rules.HOOK_SHIM)}

    def errors(self):
        """What the rules name and the file does not hold, or holds besides."""
        wanted = (stack_rules.PANIC_HUB, stack_rules.KEEP, stack_rules.IS_SCREEN, *stack_rules.HOOKS, *stack_rules.PERSONALITIES)
        gone = [f"after a panic, a name matches nothing: {name}" for name in wanted if name not in self.by_name]
        others = set(self.hooks.values()) - {f"<{hook}{stack_rules.HOOK_SHIM}" for hook in stack_rules.HOOKS}
        return gone + [f"a panic hook that the check does not follow: {name}" for name in sorted(others)]

    def methods(self, table):
        """The functions of the table at `table`: a plain one, or a trait object's."""
        found = set()
        for at in (table, table + 12) if self.elf.read_u32(table) in self.drops else ():
            while (addr := self.elf.read_u32(at)) in self.funcs:
                found.add(addr)
                at += 4
        return found

    def held(self, addrs):
        """Every function whose address, or whose object's table, the code at `addrs` holds."""
        words = {word for addr in addrs for word in self.funcs[addr].words.values()}
        return (words & self.funcs.keys()).union(*(self.methods(word) for word in words - self.funcs.keys()))

    def is_handed(self, addr):
        """Whether each pointer that `addr` calls is a method of the object it was handed first."""
        walk = call_sites.Walk(self.funcs[addr].code, self.funcs[addr].words)
        table = ("load", walk.ids.get(("entry", addr, 0)), 4)
        targets = walk.sources(target for _, target, _ in walk.calls)
        return all(what == "load" and walk.sources([of]) == {table} for what, of, *_ in targets)

    def called(self, addr):
        """What `addr` calls, but for pointers told by who holds them."""
        name = self.names[addr]
        is_known = name in (stack_rules.HOOK, stack_rules.KEEP) and self.is_handed(addr)
        found = self.direct[addr] if is_known else self.calls[addr]
        if name.startswith(stack_rules.UNWINDER) and self.funcs[addr].has_pointer_call:
            found = found | self.personalities
        return {to for to in found if to in self.frames and not self.names[to].startswith(stack_rules.LAST)}

    def need(self, root, given, first=None):
        """The deepest path from `root`, a pointer going to what the path holds or is given.

        `first` stands for all that `root` calls, if only a part is meant."""
        edges, pool, asking, todo = {}, set(given), set(), {root}
        while todo:
            addr = todo.pop()
            edges[addr] = first if addr == root and first is not None else self.called(addr)
            if self.funcs[addr].has_pointer_call and not self.names[addr].startswith(stack_rules.UNWINDER):
                asking.add(addr)
            pool |= self.held([addr])
            todo |= edges[addr] - edges.keys()
            if not todo and asking:
                pool = {to for to in pool if to != self.hook and not self.names[to].startswith(stack_rules.LAST)}
                todo = pool - edges.keys()
        for addr in asking:
            edges[addr] = edges[addr] | pool
        frames = {addr: self.frames[addr] for addr in edges}
        return self.worst_stack(root, frames, edges, self.names, is_left_out=lambda name: False)

    def entry(self):
        """The deepest way from a panic to where std calls the hook."""
        starts = self.starts()
        before, todo, callers = set(), [self.hub], {}
        for addr, called in self.direct.items():
            for to in called:
                callers.setdefault(to, set()).add(addr)
        while todo:
            addr = todo.pop()
            if addr not in before and not self.names[addr].startswith(stack_rules.ENDS):
                before.add(addr)
                todo += callers.get(addr, ())
        edges, todo = {self.hub: set()}, list(starts & before)
        while todo:
            addr = todo.pop()
            if addr not in edges:
                edges[addr] = self.direct[addr] & before
                todo += edges[addr]
        frames = {addr: self.frames[addr] for addr in edges}
        return max(self.worst_stack(start, frames, edges, self.names, is_left_out=lambda name: False) for start in starts & before)

    def starts(self):
        """What of a panic the code of a thread calls itself."""
        warm = [addr for addr in self.frames if not stack_rules.is_cold(self.names[addr])]
        return {to for addr in warm for to in self.direct[addr] if to in self.frames and self.names[to].startswith(stack_rules.LAST)}

    def off_screen(self):
        """What the hook calls where `is_screen` returns 0, or None if that is not followed."""
        code = self.funcs[self.hook].code
        places = {addr: i for i, (addr, _, _) in enumerate(code)}
        found, seen, todo = set(), set(), [(0, "")]
        while todo:
            i, known = todo.pop()
            if (i, known) in seen or i == len(code):
                continue
            seen.add((i, known))
            _, op, args = code[i]
            base, condition = CONDITIONAL_RE.fullmatch(op).groups()
            is_sure = not condition or known == "no" and condition == "eq"
            if known == "no" and condition == "ne":
                todo.append((i + 1, known))
                continue
            target = call_sites.TARGET_RE.match(args) if base in ("b", "bl", "blx") and args not in REGS else None
            to = int(target.group(1), 16) if target else None
            if base in ("bl", "blx") or base in ("b", "bx") and args != "lr" and to not in places:
                if to is None:
                    return None
                found.add(to)
            elif target:
                todo.append((places[to], known))
            elif PC in call_sites.changed(op, args) and base not in ("pop", "ldm"):
                return None
            if not (call_sites.ends(base, args) and is_sure):
                todo.append((i + 1, self._learned(known, op, args, to)))
        return found

    def _learned(self, known, op, args, to):
        """What is known of the screen after an instruction: that `r0` tells it, or that the flags say no."""
        if to == self.is_screen and op == "bl":
            return "asked"
        if known == "asked" and not call_sites.CALL_RE.match(op):
            return "no" if (op, args) == ("cmp", "r0, #0") else known if 0 not in call_sites.changed(op, args) else ""
        return "" if call_sites.SETS_FLAGS_RE.match(op) else known

    def figures(self):
        """The bytes and the path of the hook, of std without it, and of the hook on the screen's thread."""
        entry, way = self.entry()
        payloads = self.held(addr for addr in self.funcs if self.hub in self.direct[addr])
        # The hook is handed what a payload's methods give.
        given = self.held(payloads)
        screen = self.need(self.hook, given.union(*map(self.methods, self.hooks)))
        off = self.off_screen()
        hook = screen if off is None else self.need(self.hook, given, off)
        std = [self.need(addr, payloads) for addr in self.called(self.hub) | payloads]
        hook, screen, std = ((entry + need, [*way, *path]) for need, path in (hook, screen, max(std)))
        return hook, max(std, *(self.need(addr, set()) for addr in self.starts())), screen


def check(after, budgets, max_ratio):
    """The errors, and the line that tells the figures; `budgets` holds each thread's stack."""
    errors = after.errors()
    if errors or "Main" not in budgets:
        return errors, None
    # What the limit of a thread's own code leaves.
    free = {label: budget - int(budget * max_ratio) for label, budget in budgets.items()}
    least = min(free, key=free.get)
    hook, std, screen = after.figures()
    for what, (need, way), label in (("the panic hook", hook, least), ("std's part of a panic", std, least), ("the screen's panic hook", screen, "Main")):
        if need > free[label]:
            path = " > ".join(f"{name[:70]}={size}B" for name, size in way if size)
            errors.append(f"{what} needs {need} B, more than the {free[label]} B that {label} keeps free: {path}")
    return errors, (
        f"check_stacks: after a panic: {hook[0]} B with the hook, {std[0]} B in std, of {free[least]} B that {least} keeps free; "
        f"{screen[0]} B with the screen's hook, of {free['Main']} B"
    )
