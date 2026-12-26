"""Tells where ARM code takes the target of each call through a pointer."""

import re
from collections import Counter, defaultdict

DROP = "drop"  # the first entry of a trait object's table
METHOD = "method"  # a later entry, or another pointer in memory
ERROR = "error"  # the pointer an I/O error keeps for its own drop
CODE = "code"  # an address the function holds
UNKNOWN = "unknown"

REGS = {f"r{i}": i for i in range(16)} | {"sl": 10, "fp": 11, "ip": 12, "sp": 13, "lr": 14, "pc": 15}
SP, PC = 13, 15
CLOBBERED = (0, 1, 2, 3, 12, 14)
# Where a table keeps its object's size and alignment.
SIZE, ALIGNMENT = 4, 8
# Where an I/O error keeps its payload's table, and both its drops.
ERROR_TABLE, ERROR_INNER, ERROR_DROP = 4, 8, 12
# An I/O error's payload tag, and its kind "interrupted".
ERROR_TAGS = {"#3", "#35"}
# Puts a payload into an I/O error; it can also be inlined.
PAYLOAD_MAKER = "alloc::io::error::custom_owner_from_box"

COND = r"(eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le)?"
OPPOSITE = {"eq": "ne", "ne": "eq"}
JUMP_RE = re.compile(rf"^b{COND}$")
CALL_RE = re.compile(rf"^(?:blx?|bx){COND}$")
WORD_RE = re.compile(rf"^(ldr|ldrd|str|strd|mov|add|sub){COND}$")
# These move a word and set the flags by it.
SETTING = ("movs", "adds", "subs")
MANY_RE = re.compile(rf"^(ldm|stm)(ia|ib|da|db)?{COND}$")
# A store at a place that a register tells, or that only one of two threads makes.
LOOSE_RE = re.compile(rf"^str(d|exd?)?{COND}$")
LOOSE_ARGS_RE = re.compile(r"^((?:\w+, )+)\[(\w+)(?:, -?(\w+)(?:, \w+ #\d+)?)?\]")
TARGET_RE = re.compile(r"^(?:0x)?([0-9a-f]+)(?: <|$)")
MEMORY_RE = re.compile(r"^(\w+), (?:\w+, )?\[(\w+)(?:, #(-?\w+))?\](?:(!)|, #(-?\w+))?$")
MOVED_RE = re.compile(r"^(\w+), (\w+)(?:, #(-?\w+))?$")
CHANGED_BASE_RE = re.compile(r"\[(\w+)[^\]]*\]!|\[(\w+)\],|^(\w+)!")
MEMORY = ("ldr", "str", "ldm", "stm", "vld", "vst", "push", "pop")
ONLY_READS = ("cmp", "cmn", "tst", "teq", "str", "stm", "push", "vst", "vpush", "vcmp", "vmsr", "svc", "pld", "mcr", "nop", "udf", "clrex")
COMPARES = ("cmp", "cmn", "tst", "teq")
SETS_FLAGS_RE = re.compile(rf"^(?:cmp|cmn|tst|teq|vmrs|msr|svc|blx?|.*s{COND}$)")
WORKED_OUT_RE = re.compile(r"^(?:add|adc|sub|sbc|rsb|rsc|and|bic|orr|eor|mul|mla|mvn|lsl|lsr|asr|ror|mov\w* \w+, #)")
INDEXED_RE = re.compile(rf"^ldr{COND} \w+, \[(?!sp\b)\w+, \w+(?:, lsl #\d+)?\]$")
TWO_RESULTS = ("umull", "smull", "umlal", "smlal", "umaal", "mrrc", "vmov")


CONDITION_RE = re.compile(r"(?:eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le)s?$")
# These end like a condition, but always run.
ALWAYS = ("adcs", "bics", "lsls", "mls", "movs", "muls", "rscs", "sbcs", "smlals", "smulls", "svc", "teq", "umlals", "umulls")


def listed(args):
    """The registers in the braces of `args`, in order."""
    found = []
    for item in args[args.index("{") + 1 : args.index("}")].split(","):
        first, _, last = item.strip().partition("-")
        found += range(REGS[first], REGS[last or first] + 1)
    return found


def changed(op, args):
    """Every register that an instruction may change."""
    found = {REGS[name] for names in CHANGED_BASE_RE.findall(args) for name in names if name in REGS}
    if op.startswith(("push", "pop", "vpush", "vpop")):
        found.add(SP)
    if op.startswith(("pop", "ldm")):
        return found | set(listed(args))
    if op.startswith(ONLY_READS) and not op.startswith("strex"):
        return found
    parts = [part.strip() for part in args.split(",")]
    # A coprocessor's number and its first operand stand before the result.
    parts = parts[2:] if op.startswith(("mrc", "mrrc")) else parts
    found |= {REGS[part] for part in parts[: 2 if op.startswith(TWO_RESULTS) else 1] if part in REGS}
    if op.startswith(("ldrd", "ldrexd")):
        found.add(REGS[parts[0]] + 1)
    return found


def used(op, args):
    """Every register that an instruction may read."""
    if op.startswith(("mrc", "mrrc")):
        return set()
    # Others only take the result in their first register.
    if op.startswith("strex") or not op.startswith((*ONLY_READS, "ldm", "vldm", "movt", "bf")):
        args = args.partition(",")[2]
    before = args.partition("{")[0]
    found = {REGS[name] for name in re.findall(r"\w+", before) if name in REGS}
    return found | set(listed(args)) if op.startswith(("stm", "push")) else found


def ends(op, args):
    """Whether the next instruction in the code is not the next to run."""
    return op in ("b", "bx", "udf", "trap") or (op in ("pop", "ldm") and "pc}" in args) or (op in ("ldr", "mov", "add") and args.startswith("pc,"))


class Walk:
    """Follows the values of registers through one function; a word kept on the stack is lost."""

    def __init__(self, code, words):
        self.code = code
        self.words = words
        self.ids = {}
        self.merged = {}  # a value of several origins -> the values met
        self.sums = {}  # a value plus a constant -> both
        self.given = {}  # a merged value -> when it is sure, and what
        self.reads = defaultdict(set)
        self.tested = set()
        self.compared = set()
        self.calls = []
        self.stored = defaultdict(set)  # a base and an offset -> the values put there
        self.scattered = defaultdict(set)  # a base -> the values put somewhere near it
        self.passed = defaultdict(list)  # a function called, or None -> each call's address and registers
        self.lost = set()  # values used where they are not followed
        self.spread = set()  # those of them that can be used again
        self.indexed = {}  # where a register tells the place of a load -> its base
        self.returned = set()  # what `r0` holds at each return
        self.uses_pc = False  # whether `pc` is used in a way not followed
        self.stack = self.value("stack", 0)
        self._split()
        self._settle()
        self.lines = {addr: f"{op} {args}" for addr, op, args in code}
        # How the walk came by each value.
        self.parts = {number: value for value, number in self.ids.items()}

    def value(self, *parts):
        return self.ids.setdefault(parts, len(self.ids))

    def _split(self):
        """Cuts the code where jumps start and land."""
        inside = {addr for addr, _, _ in self.code}
        # A switch jumps to addresses among the function's words.
        self.unseen = {word for word in self.words.values() if word in inside} | {addr for addr, _, _ in self.code[:1]}
        starts, jumps = set(self.unseen), {}
        for i, (addr, op, args) in enumerate(self.code):
            target = TARGET_RE.match(args) if JUMP_RE.match(op) else None
            if target and int(target.group(1), 16) in inside:
                jumps[addr] = int(target.group(1), 16)
                starts.add(jumps[addr])
            if (addr in jumps or ends(op, args)) and i + 1 < len(self.code):
                starts.add(self.code[i + 1][0])
        self.blocks = {}
        self.before = defaultdict(set)
        start, last = None, None
        for addr, op, args in self.code:
            if start is None or addr in starts:
                if last and not ends(*last):
                    self.before[addr].add(start)
                start = addr
                self.blocks[start] = []
            self.blocks[start].append((addr, op, args))
            if addr in jumps:
                self.before[jumps[addr]].add(start)
            last = op, args

    def _settle(self):
        """Repeats the walk until no loop changes a value."""
        looped, after, entries = defaultdict(set), {}, None
        while True:
            seen, entries = entries, {}
            for start, block in self.blocks.items():
                entries[start] = self._entry(start, after, looped[start])
                if seen is None or entries[start] != seen[start]:
                    after[start] = self._run(block, entries[start])
            if entries == seen:
                break
        self.reads.clear()
        self.tested.clear()
        self.calls.clear()
        self.stored.clear()
        self.scattered.clear()
        self.passed.clear()
        self.lost.clear()
        self.spread.clear()
        self.returned.clear()
        for start, block in self.blocks.items():
            self._run(block, entries[start])

    def _entry(self, start, after, looped):
        states = [after[each] for each in sorted(self.before[start]) if each in after]
        if start in self.unseen or not states:
            states.append({reg: self.value("entry", start, reg) for reg in REGS.values()})
        has_loop = any(each >= start for each in self.before[start])
        entry = {}
        for key in states[0]:
            held = {state[key] for state in states}
            if len(held) == 1 and key not in looped:
                entry[key] = held.pop()
                continue
            entry[key] = self._either(held, "entry", start, key)
            if has_loop:
                looped.add(key)
        return entry

    def _either(self, held, *place):
        value = self.value("either", *place)
        self.merged[value] = held - {value}
        return value

    def _run(self, block, entry):
        state = dict(entry)
        # The flags are followed no further than a block.
        self.flags = block[0][0]
        for addr, op, args in block:
            if SETS_FLAGS_RE.match(op):
                self.flags = addr
            # A conditional return changes nothing for the code after it.
            if op.startswith("bx") and args == "lr" or "pc}" in args:
                self.returned.add(state[0])
                continue
            target = TARGET_RE.match(args) if op.startswith("b") else None
            called = int(target.group(1), 16) if target else None
            if CALL_RE.match(op) or target and called not in self.blocks:
                self.passed[called].append((addr, dict(state)))
            # The kernel, too, keeps none of these registers.
            if CALL_RE.match(op) or op.startswith("svc"):
                if op.startswith(("blx", "bx")) and args in REGS:
                    self.calls.append((addr, state[REGS[args]], state[0]))
                state.update({reg: self.value("made", addr, reg) for reg in CLOBBERED})
                continue
            if not JUMP_RE.match(op) and not self._word(addr, op, args, state) and not self._many(addr, op, args, state):
                self._other(addr, op, args, state)
        return state

    def _other(self, addr, op, args, state):
        if op.startswith("cmp"):
            self.compared.add(args.split(", ")[-1])
        if INDEXED_RE.match(f"{op} {args}"):
            self.indexed[addr] = state[REGS[re.findall(r"\w+", args)[1]]]
        if (shape := LOOSE_RE.match(op)) and (m := LOOSE_ARGS_RE.match(args)):
            given = [REGS[reg] for reg in m.group(1).split(", ")[1 if op.startswith("strex") else 0 : -1]]
            for i, reg in enumerate(given if m.group(3) is None else ()):
                self._store(state, addr, shape.group(2), REGS[m.group(2)], 4 * i, reg)
            for base in {m.group(2), m.group(3)} if m.group(3) else ():
                self.scattered[state[REGS[base]]] |= {state[reg] for reg in given}
        if op == "cmp" and args.endswith(", #0"):
            self.tested.add(state.get(REGS.get(args.split(",")[0])))
        found = changed(op, args)
        regs = used(op, args)
        self.lost |= {state[reg] for reg in regs}
        # Beside a saved register, an argument's only makes room on the stack.
        room = CLOBBERED[:4] if op == "push" and max(regs) > 3 else ()
        self.spread |= {state[reg] for reg in regs if reg not in room and not op.startswith(COMPARES)}
        self.uses_pc |= PC in regs | found
        now = {reg: self.value("made", addr, reg) for reg in found}
        if op.startswith(MEMORY):
            stepped = {REGS.get(name) for names in CHANGED_BASE_RE.findall(args) for name in names}
            from_stack = {reg for reg in stepped & found if self._is_stack(state[reg])}
        else:
            read = {REGS[name] for name in re.findall(r"\w+", args.partition(",")[2]) if name in REGS}
            from_stack = found if any(reg == SP or self._is_stack(state[reg]) for reg in read) else ()
        condition = op[-2:] if op not in ALWAYS and CONDITION_RE.search(op[-2:]) else None
        for reg, value in (now | {reg: self.stack for reg in from_stack if reg != SP}).items():
            self._put(state, addr, condition, reg, value)

    def _word(self, addr, op, args, state):
        """Follows a word moved, loaded or stored; false for anything else."""
        if op in SETTING:
            self.tested.update({state[REGS[args.split(", ")[1]]]} if op == "movs" and args.split(", ")[1] in REGS else ())
            op = op[:-1]
        shape = WORD_RE.match(op)
        kind = shape and shape.group(1)
        m = shape and (MOVED_RE if kind in ("mov", "add", "sub") else MEMORY_RE).match(args)
        if not m or m.group(1) not in REGS or m.group(2) not in REGS or m.group(1) in ("sp", "pc"):
            return False
        first, base, offset = REGS[m.group(1)], REGS[m.group(2)], int(m.group(3) or "0", 0)
        if kind in ("mov", "add", "sub"):
            if (kind == "mov") != (m.group(3) is None) or base == PC:
                return False
            value = self.stack if base == SP else state[base]
            self._put(state, addr, shape.group(2), first, self._sum(value, -offset if kind == "sub" else offset))
            return True
        is_moved, after = m.group(4), m.group(5)
        if (is_moved or after) and base in (SP, PC, first):
            return False
        of, regs = state[base], (first, first + 1) if kind.endswith("d") else (first,)
        for i, reg in enumerate(regs):
            if kind.startswith("str"):
                self._store(state, addr, shape.group(2), base, offset + 4 * i, reg)
            else:
                self._put(state, addr, shape.group(2), reg, self._load(state, addr, base, of, offset + 4 * i, reg))
        if is_moved or after:
            self._put(state, addr, shape.group(2), base, self._sum(of, offset if is_moved else int(after, 0)))
        return True

    def _many(self, addr, op, args, state):
        """Follows several words loaded or stored; false for anything else."""
        shape = MANY_RE.match(op)
        first, regs = args.split(",")[0], listed(args) if shape else ()
        base, is_moved = REGS.get(first.rstrip("!")), first.endswith("!")
        if not shape or base is None or PC in regs or is_moved and (base == SP or base in regs):
            return False
        kind, way, condition = shape.groups()
        of, size = state[base], 4 * len(regs)
        start = {"ib": 4, "da": 4 - size, "db": -size}.get(way, 0)
        for i, reg in enumerate(regs):
            if kind == "stm":
                self._store(state, addr, condition, base, start + 4 * i, reg)
            else:
                self._put(state, addr, condition, reg, self._load(state, addr, base, of, start + 4 * i, reg))
        if is_moved:
            self._put(state, addr, condition, base, self._sum(of, -size if way in ("da", "db") else size))
        return True

    def _sum(self, of, offset):
        of, before = self.sums.get(of, (of, 0))
        if before + offset == 0:
            return of
        value = self.value("sum", of, before + offset)
        self.sums[value] = of, before + offset
        return value

    def _load(self, state, addr, base, of, offset, reg):
        if base == PC:
            word = self.words.get(((addr + 8) & ~3) + offset)
            return self.value("made", addr, reg) if word is None else self.value("word", word, addr)
        if base == SP:
            return self.value("made", addr, reg)
        of, before = self.sums.get(of, (of, 0))
        self.reads[of].add(before + offset)
        # The stack can hold any word, a table's first too.
        return self.value("slot" if self._is_stack(of) else "load", of, before + offset)

    def _store(self, state, addr, condition, base, offset, reg):
        value = state[reg]
        when, sure = self.given.get(value, (None, None))
        if condition and when == (condition, self.flags):
            value = sure
        if base == SP:
            self.lost.add(value)
            self.spread.add(value)
        else:
            of, before = self.sums.get(state[base], (state[base], 0))
            self.stored[of, before + offset].add(value)

    def _put(self, state, addr, condition, key, value):
        """A conditional write may leave the value of before."""
        if condition:
            sure, before = value, state.get(key, self.value("made", addr, key))
            when, other = self.given.get(before, (None, None))
            # Of two opposite writes one has run.
            before = other if when == (OPPOSITE.get(condition), self.flags) else before
            value = self._either({before, sure}, condition, addr, key)
            self.given[value] = (condition, self.flags), sure
        state[key] = value

    def _is_stack(self, value):
        """Whether `value` can point into the stack."""
        return any(self.sums.get(each, (each,))[0] == self.stack for each in self.origins(value))

    def origins(self, value):
        """The values that `value` can be."""
        seen, todo = set(), [value]
        while todo:
            each = todo.pop()
            if each not in seen:
                seen.add(each)
                todo += self.merged.get(each, ())
        return seen - self.merged.keys()

    def is_worked_out(self, value):
        """Whether `value` is a constant or the result of arithmetic, so no object that was handed over."""
        what, of, *_ = self.parts[value]
        return what in ("sum", "stack", "word") or what == "made" and WORKED_OUT_RE.match(self.lines[of]) is not None

    def is_any_word(self, value):
        """Whether the code does not show which word `value` is."""
        what, of, *_ = self.parts[value]
        return what == "slot" or what == "entry" and of != self.code[0][0] or what == "made" and not self.is_worked_out(value)

    def bases(self, value):
        """The words through which `value` was read, one after another."""
        seen, todo = set(), [value]
        while todo:
            what, of, *_ = self.parts[todo.pop()]
            if what == "load":
                todo += self.origins(of) - seen
                seen |= self.origins(of)
        return seen

    def may_be_one(self, value, other, asked=frozenset()):
        """Whether both can be one word; false only if the code shows two."""
        if (value, other) in asked:
            return False
        asked |= {(value, other), (other, value)}
        return any(self._is_one(a, b, asked) or self._is_one(b, a, asked) for a in self.origins(value) for b in self.origins(other))

    def _is_one(self, value, other, asked):
        # No object read here holds its own address.
        is_apart = other in self.bases(value) or value in self.bases(other) or self.is_worked_out(value) or self.is_worked_out(other)
        if value == other or is_apart:
            return value == other
        what, base, *at = self.parts[value]
        if what == "made" and self.parts[other][0] == "entry" and INDEXED_RE.match(self.lines[base]) and not self.is_any_word(other):
            # An array holds what the function was given only if it put it there.
            return any(other in self.origins(each) for each in self.lost.union(*self.stored.values()))
        if what != "load":
            return self.is_any_word(value)
        what, of, *offset = self.parts[other]
        if what == "load" and of == base:
            # Two fields of one object never hold the same box.
            return False
        # Read from one place, or put there by this function.
        read = [of] if what == "load" and at == offset else []
        put = [to for (to, place), values in self.stored.items() if [place] == at and any(self.may_be_one(each, other, asked) for each in values)]
        return any(self.may_be_one(base, each, asked) for each in read + put)

    def sources(self, values):
        """How the walk came by each of `values`: a word, a load, an entry."""
        return {self.parts[origin] for value in values for origin in self.origins(value)}

    def roots(self, values):
        """What `values` are or were read from: `(kind, of, the last step from it, whether by a load)`.

        An argument is "handed", by its register."""
        found, seen, todo = set(), set(), [(value, 0, False) for value in values]
        while todo:
            value, step, is_loaded = todo.pop()
            for what, of, *at in self.sources([value]):
                if what == "entry" and of == self.code[0][0] and at[0] < 4:
                    found.add(("handed", at[0], step, is_loaded))
                elif what == "made" and of in self.indexed:
                    todo += [(self.indexed[of], 0, True)] if (of, None) not in seen else []
                    seen.add((of, None))
                elif what not in ("load", "sum"):
                    found.add((what, of, step, is_loaded))
                elif (of, is_loaded or what == "load") not in seen:
                    seen.add((of, is_loaded or what == "load"))
                    todo.append((of, at[0] + (step if what == "sum" else 0), is_loaded or what == "load"))
        return found

    def is_nothing(self, what, of):
        """Whether a value's part is the number 0, or a byte, which is no address."""
        return what == "made" and re.match(r"mov\w* \w+, #0$|uxtb\w* \w+, \w+$", self.lines[of]) is not None

    def gone(self):
        """The values that this code puts into memory, returns, or uses in a way not followed."""
        return set().union(self.spread, self.returned, *self.stored.values())


def classify(code, words, funcs):
    """`(address, kinds, functions named)` for each call through a pointer in `code`."""
    walk = Walk(code, words)
    parts = walk.parts
    found = []
    for addr, target, argument in walk.calls:
        kinds, constants = set(), set()
        for origin in walk.origins(target):
            what, of, *rest = parts[origin]
            if what == "word":
                kinds.update({CODE} if of in funcs else {CODE, UNKNOWN})
                constants.update({of} if of in funcs else ())
            # A pointer that moves walks an array, not a table.
            elif what != "load" or any(parts[each][0] == "sum" for each in walk.origins(of)):
                kinds.add(UNKNOWN)
            elif rest[0] == 0:
                is_table = walk.reads[of] & {SIZE, ALIGNMENT} and walk.tested & {origin, target}
                # A callback stands beside its data; a table does not.
                is_callback = any(
                    walk.is_any_word(each) or parts[each][0] == "load" and walk.may_be_one(parts[each][1], of) for each in walk.origins(argument)
                )
                kinds.add(DROP if is_table and not is_callback else UNKNOWN)
            else:
                # Two paths that share the call each bring their object.
                is_own = rest[0] == ERROR_DROP and walk.may_be_one(of, argument)
                own = ERROR if walk.compared & ERROR_TAGS else UNKNOWN
                kinds.update({own} if is_own else {METHOD}, {METHOD} if of != argument else ())
        found.append((addr, kinds, constants))
    return found


def sites(fn, funcs):
    """The calls through a pointer of a parsed function, read once."""
    if fn.pointer_calls is None:
        fn.pointer_calls = classify(fn.code, fn.words, funcs) if fn.has_pointer_call else []
    return fn.pointer_calls


def tally(funcs):
    """How many calls through a pointer there are of each kind, or mix of kinds."""
    return Counter(" and ".join(sorted(kinds)) for fn in funcs.values() for _, kinds, _ in sites(fn, funcs))


def error_drops(funcs, names):
    """The code that an I/O error's own pointers can call: what its maker holds."""
    held = {word for addr, fn in funcs.items() if names.get(addr) == PAYLOAD_MAKER for word in fn.held()}
    return held & funcs.keys()
