"""The stack that a panic needs on top of the code that panicked.

Not counted: the formatters of the panic's own message, which any code can choose.
"""

import functools
import re

import call_sites
import stack_rules
from call_sites import PC, REGS

CONDITIONAL_RE = re.compile(rf"(.+?){call_sites.COND}")


class After:
    """The code that runs on a thread once it panics."""

    def __init__(self, funcs, names, frames, calls, direct, elf, tables, reached, worst_stack):
        self.funcs, self.names, self.frames, self.calls, self.direct, self.elf = funcs, names, frames, calls, direct, elf
        self.reached, self.worst_stack = reached, worst_stack
        self.alone = {}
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
        return set().union(*({word} if word in self.funcs else self.methods(word) for word in words))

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

    @functools.cached_property
    def before(self):
        """Every function that can come to where std calls the hook."""
        found, todo, callers = set(), [self.hub], {}
        for addr, called in self.direct.items():
            for to in called:
                callers.setdefault(to, set()).add(addr)
        while todo:
            addr = todo.pop()
            if addr not in found and not self.names[addr].startswith(stack_rules.ENDS):
                found.add(addr)
                todo += callers.get(addr, ())
        return found

    def entry(self, starts):
        """The deepest way from `starts` to where std calls the hook."""
        edges, todo = {self.hub: set()}, list(starts & self.before)
        while todo:
            addr = todo.pop()
            if addr not in edges:
                edges[addr] = self.direct[addr] & self.before
                todo += edges[addr]
        frames = {addr: self.frames[addr] for addr in edges}
        ways = [self.worst_stack(start, frames, edges, self.names, is_left_out=lambda name: False) for start in starts & self.before]
        return max(ways, default=(self.frames[self.hub], []))

    def starts(self, label):
        """What the code of the thread `label` calls and its own figure leaves out."""
        called = set().union(*(self.direct[addr] for addr in self.reached[label]))
        return {addr for addr in called & self.frames.keys() if stack_rules.is_cold(self.names[addr])}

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

    @functools.cached_property
    def common(self):
        """The hook, the hook on the screen's thread, and the deepest that std calls besides."""
        payloads = self.held(addr for addr in self.funcs if self.hub in self.direct[addr])
        # The hook is handed what a payload's methods give.
        given, off = self.held(payloads), self.off_screen()
        screen = self.need(self.hook, given.union(*map(self.methods, self.hooks)))
        hook = screen if off is None else self.need(self.hook, given, off)
        return hook, screen, max(self.need(addr, payloads) for addr in self.called(self.hub) | payloads)

    def parts(self, label):
        """What a panic runs on the thread `label`, one after another: the bytes and the path of each part."""
        hook, screen, std = self.common
        starts = self.starts(label)
        for addr in starts - self.alone.keys():
            self.alone[addr] = self.need(addr, set())
        entry, way = self.entry(starts)
        hook, std = ((entry + need, [*way, *path]) for need, path in (screen if label == "Main" else hook, std))
        return hook, max(std, *map(self.alone.get, starts))


def check(after, budgets, max_ratio):
    """The errors, and the line that tells the figures; `budgets` holds each thread's stack."""
    errors = after.errors()
    if errors or "Main" not in budgets:
        return errors, None
    # What the limit of a thread's own code leaves.
    free = {label: budget - int(budget * max_ratio) for label, budget in budgets.items()}
    parts = {label: after.parts(label) for label in free}
    for label, each in parts.items():
        for what, (need, way) in zip(("the panic hook", "the rest of std after a panic"), each, strict=True):
            if need > free[label]:
                path = " > ".join(f"{name[:70]}={size}B" for name, size in way if size)
                errors.append(f"{what} needs {need} B, more than the {free[label]} B that {label} keeps free: {path}")
    most = {label: max(need for need, _ in each) for label, each in parts.items()}
    least = min(most, key=lambda label: free[label] - most[label])
    hook, std = (need for need, _ in parts[least])
    return errors, (
        f"check_stacks: after a panic: {hook} B for the hook, then {std} B for the rest of std; "
        f"at most {most[least]} B of the {free[least]} B that {least} keeps free, {free[least] - most[least]} B left; "
        f"on the screen's thread {most['Main']} B of {free['Main']} B"
    )
