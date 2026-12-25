"""Tells where ARM code takes the target of each call through a pointer."""

import re
from collections import Counter, defaultdict

import elf_read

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
# Where an I/O error's payload keeps its table and its own drop.
ERROR_TABLE, ERROR_DROP = 4, 12
# An I/O error's tag for a payload, and the kind "interrupted".
ERROR_TAGS = {"#3", "#35"}
PAYLOAD_MAKER = f"alloc::io::error::{elf_read.PAYLOAD_MAKER}"
# A state's keys: registers, then stack slots by offset.
SLOTS = 16

COND = r"(eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le)?"
JUMP_RE = re.compile(rf"^b{COND}$")
CALL_RE = re.compile(rf"^(?:blx?|bx){COND}$")
WORD_RE = re.compile(rf"^(ldr|ldrd|str|strd|mov|add){COND}$")
MANY_RE = re.compile(rf"^(ldm|stm)(ib)?{COND}$")
TARGET_RE = re.compile(r"^(?:0x)?([0-9a-f]+)(?: <|$)")
MEMORY_RE = re.compile(r"^(\w+), (?:\w+, )?\[(\w+)(?:, #(-?\w+))?\]$")
MOVED_RE = re.compile(r"^(\w+), (\w+)(?:, #(-?\w+))?$")
CHANGED_BASE_RE = re.compile(r"\[(\w+)[^\]]*\]!|\[(\w+)\],|^(\w+)!")
TAKEN_RE = re.compile(r"^(?:add|mov)\w* (?!sp,)\w+, sp(?:, #(\w+))?")
LOWERED_RE = re.compile(r"^(?:v?push|(?:sub|bic|and)\w* sp, sp|v?stm\w* sp!|.*\[sp, #-)")
BELOW_RE = re.compile(r"^(?:(?:sub|bic|and)\w* (?!sp,)\w+, (\w+),|.*\[(\w+), (?:#-|-))")
ONLY_READS = ("cmp", "cmn", "tst", "teq", "str", "stm", "push", "vst", "vpush", "vcmp", "vmsr", "svc", "pld", "mcr", "nop", "udf", "clrex")
SETS_FLAGS_RE = re.compile(rf"^(?:cmp|cmn|tst|teq|vmrs|msr|svc|blx?|.*s{COND}$)")
TWO_RESULTS = ("umull", "smull", "umlal", "smlal", "umaal", "mrrc", "vmov")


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
    found |= {REGS[part] for part in parts[: 2 if op.startswith(TWO_RESULTS) else 1] if part in REGS}
    if op.startswith(("ldrd", "ldrexd")):
        found.add(REGS[parts[0]] + 1)
    return found


def ends(op, args):
    """Whether the next instruction in the code is not the next to run."""
    return op in ("b", "bx", "udf", "trap") or (op in ("pop", "ldm") and "pc}" in args) or (op in ("ldr", "mov", "add") and args.startswith("pc,"))


def lowest_taken(code):
    """The lowest stack offset whose address is taken; 0 if the stack grows after that."""
    lines = [f"{op} {args}" for _, op, args in code]
    taken = [(i, m) for i, m in enumerate(map(TAKEN_RE.match, lines)) if m]
    if taken and any(map(LOWERED_RE.match, lines[taken[0][0] :])):
        return 0
    return min((int(m.group(1) or "0", 0) for _, m in taken), default=1 << 20)


class Walk:
    """Follows the values of registers and stack slots through one function."""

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
        self.passed = defaultdict(list)  # a function called -> its registers each time
        # A slot whose address is taken can change unseen.
        self.taken_from = lowest_taken(code)
        self.stack = self.value("stack", 0)
        self.reaches_below = False
        self._split()
        self._settle()
        if self.reaches_below:
            self.taken_from = 0
            self._settle()

    def value(self, *parts):
        return self.ids.setdefault(parts, len(self.ids))

    def _split(self):
        """Cuts the code where jumps start and land."""
        inside = {addr for addr, _, _ in self.code}
        # A switch jumps to addresses among the function's words.
        self.unseen = {word for word in self.words.values() if word in inside}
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
        self.passed.clear()
        for start, block in self.blocks.items():
            self._run(block, entries[start])

    def _entry(self, start, after, looped):
        states = [after[each] for each in sorted(self.before[start]) if each in after]
        if start in self.unseen or not states:
            states.append({reg: self.value("entry", start, reg) for reg in range(SLOTS)})
        has_loop = any(each >= start for each in self.before[start])
        entry = {}
        for key in states[0]:
            held = {state.get(key) for state in states}
            if None in held:
                continue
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
            if op.startswith("bx") and args == "lr":
                continue
            target = TARGET_RE.match(args) if op.startswith("b") else None
            if target:
                self.passed[int(target.group(1), 16)].append([state[reg] for reg in range(4)])
            if CALL_RE.match(op):
                if op.startswith(("blx", "bx")) and args in REGS:
                    self.calls.append((addr, state[REGS[args]], state[0]))
                state.update({reg: self.value("made", addr, reg) for reg in CLOBBERED})
                continue
            below = BELOW_RE.match(f"{op} {args}")
            base = below and REGS.get(below.group(1) or below.group(2))
            self.reaches_below |= base not in (None, SP, PC) and self._is_stack(state[base])
            if not JUMP_RE.match(op) and not self._word(addr, op, args, state) and not self._many(addr, op, args, state):
                self._other(addr, op, args, state)
        return state

    def _other(self, addr, op, args, state):
        if op.startswith("cmp"):
            self.compared.add(args.split(", ")[-1])
        if op in ("cmp", "movs"):
            first, second = [part.strip() for part in args.split(",")][:2]
            if op == "movs" or second == "#0":
                self.tested.add(state.get(REGS.get(second if op == "movs" else first)))
        found = changed(op, args)
        state.update({reg: self.value("made", addr, reg) for reg in found})
        if SP in found or ("[sp" in args or args.startswith("sp")) and op.startswith(("str", "stm", "vst")):
            for key in [key for key in state if key >= SLOTS]:
                del state[key]

    def _word(self, addr, op, args, state):
        """Follows a word moved, loaded or stored; false for anything else."""
        shape = WORD_RE.match(op)
        kind = shape and shape.group(1)
        m = shape and (MOVED_RE if kind in ("mov", "add") else MEMORY_RE).match(args)
        if not m or m.group(1) not in REGS or m.group(2) not in REGS or m.group(1) in ("sp", "pc"):
            return False
        first, base, offset = REGS[m.group(1)], REGS[m.group(2)], int(m.group(3) or "0", 0)
        if kind in ("mov", "add"):
            if (kind == "add") != (m.group(3) is not None) or base == PC:
                return False
            value = self.stack if base == SP else state[base]
            self._put(state, addr, shape.group(2), first, self._sum(value, offset) if kind == "add" else value)
            return True
        of, regs = state[base], (first, first + 1) if kind.endswith("d") else (first,)
        for i, reg in enumerate(regs):
            if kind.startswith("str"):
                self._store(state, addr, shape.group(2), base, offset + 4 * i, reg)
            else:
                self._put(state, addr, shape.group(2), reg, self._load(state, addr, base, of, offset + 4 * i, reg))
        return True

    def _many(self, addr, op, args, state):
        """Follows several words loaded or stored; false for anything else."""
        shape = MANY_RE.match(op)
        base = REGS.get(args.split(",")[0])
        if not shape or base is None or PC in listed(args):
            return False
        of = state[base]
        for i, reg in enumerate(listed(args)):
            offset = 4 * i + (4 if shape.group(2) else 0)
            if shape.group(1) == "stm":
                self._store(state, addr, shape.group(3), base, offset, reg)
            else:
                self._put(state, addr, shape.group(3), reg, self._load(state, addr, base, of, offset, reg))
        return True

    def _sum(self, of, offset):
        of, before = self.sums.get(of, (of, 0))
        value = self.value("sum", of, before + offset)
        self.sums[value] = of, before + offset
        return value

    def _load(self, state, addr, base, of, offset, reg):
        if base == PC:
            word = self.words.get(((addr + 8) & ~3) + offset)
            return self.value("made", addr, reg) if word is None else self.value("word", word)
        if base == SP:
            return state.setdefault(SLOTS + offset, self.value("made", addr, reg)) if offset < self.taken_from else self.value("made", addr, reg)
        of, before = self.sums.get(of, (of, 0))
        self.reads[of].add(before + offset)
        # A slot can hold any word, a table's first too.
        return self.value("slot" if self._is_stack(of) else "load", of, before + offset)

    def _store(self, state, addr, condition, base, offset, reg):
        value = state[reg]
        when, sure = self.given.get(value, (None, None))
        if condition and when == (condition, self.flags):
            value = sure
        if base == SP and offset < self.taken_from:
            self._put(state, addr, condition, SLOTS + offset, value)
        elif base != SP:
            of, before = self.sums.get(state[base], (state[base], 0))
            self.stored[of, before + offset].add(value)

    def _put(self, state, addr, condition, key, value):
        """A conditional write may leave the value of before."""
        if condition:
            sure = value
            value = self._either({state.get(key, self.value("made", addr, key)), sure}, condition, addr, key)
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

    def sources(self, values):
        """How the walk came by each of `values`: a word, a load, an entry."""
        parts = {number: value for value, number in self.ids.items()}
        return {parts[origin] for value in values for origin in self.origins(value)}


def classify(code, words, funcs):
    """`(address, kinds, functions named)` for each call through a pointer in `code`."""
    walk = Walk(code, words)
    parts = {number: value for value, number in walk.ids.items()}
    found = []
    for addr, target, argument in walk.calls:
        kinds, constants = set(), set()
        for origin in walk.origins(target):
            what, of, *rest = parts[origin]
            if what == "word":
                kinds.update({CODE} if of in funcs else {CODE, UNKNOWN})
                constants.update({of} if of in funcs else ())
            elif what != "load":
                kinds.add(UNKNOWN)
            elif rest[0] == 0:
                is_table = walk.reads[of] & {SIZE, ALIGNMENT} and walk.tested & {origin, target}
                # A callback stands beside its data; a table does not.
                is_callback = any(parts[each][:2] == ("load", of) for each in walk.origins(argument))
                kinds.add(DROP if is_table and not is_callback else UNKNOWN)
            else:
                # Two paths that share the call each bring their object.
                is_own = rest[0] == ERROR_DROP and walk.origins(of) & walk.origins(argument)
                own = ERROR if walk.compared & ERROR_TAGS else UNKNOWN
                kinds.update({own} if is_own else {METHOD}, {METHOD} if of != argument else ())
        found.append((addr, kinds, constants))
    return found


def sites(fn, funcs):
    """The calls through a pointer of a parsed function, read once."""
    if fn.pointer_calls is None:
        fn.pointer_calls = classify(fn.code, fn.words, funcs) if fn.code else []
    return fn.pointer_calls


def tally(funcs):
    """How many calls through a pointer there are of each kind, or mix of kinds."""
    return Counter(" and ".join(sorted(kinds)) for fn in funcs.values() for _, kinds, _ in sites(fn, funcs))


def error_drops(funcs, names):
    """The code that an I/O error's own pointers can call: what its maker holds."""
    held = {word for addr, fn in funcs.items() if names.get(addr) == PAYLOAD_MAKER for word in fn.words.values()}
    return held & funcs.keys()
