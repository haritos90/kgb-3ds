"""The stack that a panic needs on top of the code that panicked."""

import functools
import re
from collections import Counter

import call_sites
import stack_rules
from call_sites import PC, REGS

CONDITIONAL_RE = re.compile(rf"(.+?){call_sites.COND}")
# Each only lends its object to a panic on the same thread.
LENDERS = ("core::result::unwrap_failed::<", "core::panicking::assert_failed::<")


class After:
    """The code that runs on a thread once it panics."""

    def __init__(self, funcs, names, frames, calls, direct, elf, tables, reached, worst_stack, data, followed, apart):
        self.funcs, self.names, self.frames, self.calls, self.direct, self.elf = funcs, names, frames, calls, direct, elf
        self.tables, self.reached, self.worst_stack = tables, reached, worst_stack
        # Where the pointers of `followed` lead stands in `calls`; only they read the objects `apart`.
        self.objects, self.followed, self.apart = data, followed, apart
        self.known_calls, self.messages, self.alone = {}, {}, {}
        self.by_name = {names[addr]: addr for addr in funcs}
        self.hub, self.hook, self.is_screen = (self.by_name.get(name) for name in (stack_rules.PANIC_HUB, stack_rules.HOOK, stack_rules.IS_SCREEN))
        self.hooks = {table: names[method] for table, (_, method) in tables.items() if names.get(method, "").endswith(stack_rules.HOOK_SHIM)}

    @functools.cached_property
    def keeps_hook(self):
        return {place for place, words in self.objects.put.items() if words & self.hooks.keys()}

    def errors(self):
        """What the rules name and the file does not hold, or holds besides."""
        wanted = (stack_rules.PANIC_HUB, stack_rules.KEEP, stack_rules.IS_SCREEN, *stack_rules.HOOKS, *stack_rules.PERSONALITIES, *stack_rules.WRITERS)
        named = Counter(self.names[addr] for addr in self.funcs)
        gone = [f"after a panic, a name matches {'two functions' if named[name] else 'nothing'}: {name}" for name in wanted if named[name] != 1]
        others = set(self.hooks.values()) - {f"<{hook}{stack_rules.HOOK_SHIM}" for hook in stack_rules.HOOKS}
        return gone + [f"a panic hook that the check does not follow: {name}" for name in sorted(others)]

    def held(self, addrs):
        """Every function whose address the code at `addrs` holds, or finds in the data."""
        words = {word for addr in addrs for word in self.funcs[addr].held()}
        # Where std keeps the hook only std reads, and that call is followed.
        return set().union(*({word} if word in self.funcs else self.objects.functions(word) for word in words if self.objects.bounds(word) not in self.apart | self.keeps_hook))

    def is_formatter(self, addr):
        return stack_rules.FORMATTER_RE.search(self.names[addr]) is not None

    def is_handed(self, addr, reg):
        """Whether each pointer that `addr` calls is a method of the object it was handed in `reg`."""
        code = self.funcs[addr].code
        walk = call_sites.Walk(code, self.funcs[addr].words)
        objects = {("entry", place, reg) for place in untouched(walk, code, reg)}
        targets = walk.sources(target for _, target, _ in walk.calls)
        if any(what != "load" for what, *_ in targets):
            return False
        tables = walk.sources(of for _, of, *_ in targets)
        return all(what == "load" and rest == [4] and walk.sources([of]) <= objects for what, of, *rest in tables)

    def called(self, addr):
        """What `addr` calls, but for pointers told by who holds them."""
        if addr in self.known_calls:
            return self.known_calls[addr]
        name = self.names[addr]
        is_known = name in stack_rules.WRITERS or (
            self.funcs[addr].has_pointer_call
            and (name in (stack_rules.HOOK, stack_rules.KEEP) and self.is_handed(addr, 0) or self.is_formatter(addr) and self.is_handed(addr, 1))
        )
        found = self.direct[addr] if is_known else self.calls[addr]
        self.known_calls[addr] = {to for to in found if to in self.frames and not self.names[to].startswith(stack_rules.LAST)}
        return self.known_calls[addr]

    def need(self, root, given, first=None):
        """The deepest path from `root`, a pointer going to what the path holds or is given.

        `first` stands for all that `root` calls, if only a part is meant."""
        edges, pool, asking, todo = {}, set(given), set(), {root}
        while todo:
            addr = todo.pop()
            edges[addr] = first if addr == root and first is not None else self.called(addr)
            if self.funcs[addr].has_pointer_call and addr not in self.followed:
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
        found, todo, callers = set(), [self.hub] if self.hub else [], {}
        for addr, called in self.direct.items():
            for to in called:
                callers.setdefault(to, set()).add(addr)
        # The unwinder comes after the hook, not before it.
        stops = (*stack_rules.ENDS, *stack_rules.UNWINDER)
        while todo:
            addr = todo.pop()
            if addr not in found and not self.names[addr].startswith(stops):
                found.add(addr)
                todo += callers.get(addr, ())
        return found

    def ways(self, starts):
        """The calls from `starts` to where std calls the hook."""
        edges, todo = {self.hub: set()}, list(starts & self.before)
        while todo:
            addr = todo.pop()
            if addr not in edges:
                edges[addr] = self.direct[addr] & self.before
                todo += edges[addr]
        return edges

    def entry(self, starts):
        """The deepest way from `starts` to where std calls the hook."""
        edges = self.ways(starts)
        frames = {addr: self.frames[addr] for addr in edges}
        depths = [self.worst_stack(start, frames, edges, self.names, is_left_out=lambda name: False) for start in starts & self.before]
        return max(depths, default=(self.frames[self.hub], []))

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
    def shared(self):
        """The functions of every object that one thread can make and another print."""
        # A formatter, too, only lends what it prints.
        keepers = (fn for addr, fn in self.funcs.items() if not self.is_formatter(addr) and not self.names[addr].startswith(LENDERS))
        found = set().union(*map(self.objects.functions, {word for fn in keepers for word in fn.held()} - self.funcs.keys()))
        for table in self.tables:
            # An error is formatted both ways, its table's first two methods.
            both = {self.elf.pointers.get(table + at) if table + at < self.objects.bounds(table)[1] else None for at in (12, 16)}
            if self.funcs.keys() >= both and any(map(self.is_formatter, both)):
                found |= self.objects.functions(table)
        return found

    def formatters(self, label):
        """Every formatter that the code of the thread `label` holds, or that an object made elsewhere can."""
        # `assert_eq` leaves its formatters to cold code.
        found = self.held(self.reached[label] | self.ways(self.starts(label)).keys())
        return frozenset(filter(self.is_formatter, found | self.shared))

    @functools.cached_property
    def common(self):
        """What a panic's payload runs, the hook, the hook on the screen's thread, and the deepest that std calls besides."""
        payloads = self.held(addr for addr in self.funcs if self.hub in self.direct[addr])
        # The hook is handed what a payload's methods give.
        given, off = self.held(payloads), self.off_screen()
        screen = self.need(self.hook, given.union(*map(self.objects.functions, self.hooks)))
        hook = screen if off is None else self.need(self.hook, given, off)
        return payloads, hook, screen, max(self.need(addr, payloads) for addr in self.called(self.hub) | payloads)

    def parts(self, label):
        """What a panic runs on the thread `label`, one after another: the bytes and the path of each part."""
        payloads, hook, screen, std = self.common
        held, starts = self.formatters(label), self.starts(label)
        if held not in self.messages:
            self.messages[held] = max(self.need(addr, held) for addr in payloads)
        for addr in starts - self.alone.keys():
            self.alone[addr] = self.need(addr, set())
        entry, way = self.entry(starts)
        parts = self.messages[held], screen if label == "Main" else hook, std
        message, hook, std = ((entry + need, [*way, *path]) for need, path in parts)
        return message, hook, max([std, *map(self.alone.get, starts)])


def untouched(walk, code, reg):
    """Where the register `reg` holds what was handed over: at the start, and at each case of the only switch."""
    start = code[0][0]
    switches = [i for i, (_, op, args) in enumerate(code) if PC in call_sites.changed(op, args) and not op.startswith(("pop", "ldm"))]
    if len(switches) != 1:
        return {start}
    before, after = code[: switches[0]], code[switches[0] :]
    jumps = [call_sites.TARGET_RE.match(args) for _, op, args in after if call_sites.JUMP_RE.match(op)]
    back = {int(to.group(1), 16) for to in jumps if to} | walk.unseen - {start}
    is_changed = any(reg in call_sites.changed(op, args) or call_sites.CALL_RE.match(op) for _, op, args in before)
    return {start} if is_changed or any(start <= to <= after[0][0] for to in back) else walk.unseen


def check(after, budgets, max_ratio):
    """The errors, and the line that tells the figures; `budgets` holds each thread's stack."""
    errors = after.errors()
    if errors or "Main" not in budgets:
        return errors, None
    # What the limit of a thread's own code leaves.
    free = {label: budget - int(budget * max_ratio) for label, budget in budgets.items()}
    parts = {label: after.parts(label) for label in free}
    for label, each in parts.items():
        for what, (need, way) in zip(("the message of a panic", "the panic hook", "the rest of std after a panic"), each, strict=True):
            if need > free[label]:
                path = " > ".join(f"{name[:70]}={size}B" for name, size in way if size)
                errors.append(f"{what} needs {need} B, more than the {free[label]} B that {label} keeps free: {path}")
    most = {label: max(need for need, _ in each) for label, each in parts.items()}
    least = min(most, key=lambda label: free[label] - most[label])
    message, hook, std = (need for need, _ in parts[least])
    return errors, (
        f"check_stacks: after a panic: {message} B to format its message, then {hook} B for the hook, then {std} B for the rest of std; "
        f"at most {most[least]} B of the {free[least]} B that {least} keeps free, {free[least] - most[least]} B left; "
        f"on the screen's thread {most['Main']} B of {free['Main']} B"
    )
