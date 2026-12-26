"""Checks 3DS ARM ELF stack depths, recursion cycles, dynamic SP and thread spawners.

Usage: python3 -I -B tools/check_stacks.py --elf ELF [--rsf RSF] [--cia CIA]
"""

import argparse
import functools
import os
import sys
from collections import defaultdict

# Run with -I, Python leaves the tool's own folder off the path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import call_sites
import cia_read
import drops
import elf_read
import known_names
import libraries
import objects
import panics
import read_chains
import stack_rules

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
ROUTERS = ("server::router::dispatch", "server::router::answer")
MAKES_THREAD = "svcCreateThread"


def tarjan_sccs(nodes, edges, cyclic_only=True):
    """Iterative Tarjan SCC in reverse topological order over `nodes` and `edges`."""
    node_set = set(nodes)
    index = {}
    low = {}
    on_stack = set()
    stack = []
    comps = []
    counter = 0
    for start in sorted(node_set):
        if start in index:
            continue
        work = [(start, iter(sorted(edges.get(start, ()))))]
        index[start] = low[start] = counter
        counter += 1
        stack.append(start)
        on_stack.add(start)
        while work:
            node, it = work[-1]
            try:
                nxt = next(it)
                if nxt not in node_set:
                    continue
                if nxt not in index:
                    index[nxt] = low[nxt] = counter
                    counter += 1
                    stack.append(nxt)
                    on_stack.add(nxt)
                    work.append((nxt, iter(sorted(edges.get(nxt, ())))))
                elif nxt in on_stack and index[nxt] < low[node]:
                    low[node] = index[nxt]
            except StopIteration:
                work.pop()
                if work:
                    parent = work[-1][0]
                    low[parent] = min(low[parent], low[node])
                if low[node] == index[node]:
                    comp = []
                    while True:
                        member = stack.pop()
                        on_stack.remove(member)
                        comp.append(member)
                        if member == node:
                            break
                    if not cyclic_only or len(comp) > 1 or node in edges.get(node, ()):
                        comps.append(sorted(comp))
    return comps


def match_route_handler(symbol, route):
    """Matches a route handler path against a direct or re-exported ELF symbol."""
    if "::{closure" in symbol or symbol.startswith("core::ptr::drop_glue::"):
        return False
    if symbol == route or symbol.startswith(f"{route}<"):
        return True
    if "::" not in route:
        return False
    mod_prefix, fn_name = route.rsplit("::", 1)
    return symbol.startswith(f"{mod_prefix}::") and (
        symbol.endswith(f"::{fn_name}") or f"::{fn_name}<" in symbol
    )


def bounded_frame(addr, funcs, names):
    """What a function takes of the stack by a register at most, or None if its bound is not seen."""
    if not funcs[addr].dynamic_sp or names[addr] in stack_rules.SETS_SP:
        return 0
    most, by, limit = stack_rules.DYNAMIC_SP.get(names[addr], (None, None, None))
    bounds = [fn for to in funcs[addr].direct_calls if names.get(to) == by and (fn := funcs.get(to))]
    is_bounded = len(funcs[addr].dynamic_sp) == 1 and any(op == "cmp" and args.endswith(f", {limit}") for fn in bounds for _, op, args in fn.code)
    return most if is_bounded else None


def build_callgraph(funcs, addr_to_name, stack_sizes, route_handlers):
    """Builds per-function frames and call graph with injected dyn and HTTP route edges."""
    frames = {}
    calls = defaultdict(set)
    direct_only = defaultdict(set)
    indirect = set()
    error_drops = call_sites.error_drops(funcs, addr_to_name)
    for addr, fn in funcs.items():
        addr_to_name.setdefault(addr, fn.raw_name)
        frames[addr] = max(fn.frame_bytes, stack_sizes.get(addr, 0)) + (bounded_frame(addr, funcs, addr_to_name) or 0)
        for tgt in fn.direct_calls:
            if tgt in addr_to_name:
                calls[addr].add(tgt)
                direct_only[addr].add(tgt)
        for tgt in fn.tail_branches:
            if tgt in addr_to_name and tgt != addr:
                calls[addr].add(tgt)
                direct_only[addr].add(tgt)
        for _, kinds, constants in call_sites.sites(fn, funcs):
            calls[addr].update(constants)
            if kinds & {call_sites.ERROR, call_sites.UNKNOWN} or addr in error_drops and call_sites.METHOD in kinds:
                calls[addr].update(error_drops - {addr})
            if kinds & {call_sites.METHOD, call_sites.UNKNOWN} or call_sites.ERROR in kinds and not error_drops:
                indirect.add(addr)

    def find_addrs(pred):
        return [a for a, n in addr_to_name.items() if a in frames and pred(n)]

    # Inject HTTP route-table edges into router dispatch/answer (including re-exported handlers).
    router_nodes = find_addrs(ROUTERS.__contains__)
    unresolved_routes = []
    handler_addrs = set()
    if route_handlers:
        if not router_nodes:
            unresolved_routes.append("server::router::dispatch/answer")
        else:
            for route in sorted(route_handlers):
                matched = find_addrs(lambda n, r=route: match_route_handler(n, r))
                if matched:
                    handler_addrs.update(matched)
                else:
                    unresolved_routes.append(route)
            for rn in router_nodes:
                if rn in indirect:
                    calls[rn].update(handler_addrs)

    for _, is_callee, is_caller in stack_rules.dispatch_rules():
        callees = find_addrs(is_callee)
        for addr in indirect:
            if is_caller(addr_to_name[addr]):
                calls[addr].update(callees)

    return frames, calls, direct_only, unresolved_routes


def build_stack_dp(frames, calls, addr_to_name, is_left_out=stack_rules.is_cold):
    """Contracts SCCs into a condensation DAG and computes O(V+E) stack depth DP."""
    warm_nodes = sorted(a for a in frames if not is_left_out(addr_to_name[a]))
    warm_set = set(warm_nodes)
    warm_edges = {a: sorted(b for b in calls.get(a, ()) if b in warm_set) for a in warm_nodes}
    comps = tarjan_sccs(warm_nodes, warm_edges, cyclic_only=False)
    comp_of = {node: cid for cid, comp in enumerate(comps) for node in comp}
    # Tarjan emits SCCs in reverse topological order, so children precede parents.
    comp_depths = [0] * len(comps)
    best_next = [None] * len(comps)
    for cid, comp in enumerate(comps):
        comp_cost = sum(frames[node] for node in comp)
        next_cids = sorted({comp_of[nxt] for node in comp for nxt in warm_edges[node] if comp_of[nxt] != cid})
        best_depth = 0
        best_child = None
        for ncid in next_cids:
            if comp_depths[ncid] > best_depth:
                best_depth = comp_depths[ncid]
                best_child = ncid
        comp_depths[cid] = comp_cost + best_depth
        best_next[cid] = best_child
    return comps, comp_of, comp_depths, best_next


def worst_stack(root, frames, calls, addr_to_name, stack_dp=None, is_left_out=stack_rules.is_cold):
    """Returns `(bytes, path)` for the worst-case call chain from `root`, without code left out."""
    if root not in frames:
        return 0, []
    comps, comp_of, comp_depths, best_next = (
        stack_dp if stack_dp is not None else build_stack_dp(frames, calls, addr_to_name, is_left_out)
    )
    if root not in comp_of:
        return frames[root], [(addr_to_name[root], frames[root])]
    cid = comp_of[root]
    total = comp_depths[cid]
    chain = []
    while cid is not None:
        for node in sorted(comps[cid], key=lambda a: (-frames[a], addr_to_name[a], a)):
            chain.append((addr_to_name[node], frames[node]))
        cid = best_next[cid]
    return total, chain


def own_threads(library, dropped, before, max_ratio, report):
    """The errors of the threads that the libraries start for themselves; they run no code that can panic."""
    errors = []
    for addr, stack in library.threads.items():
        graph, name = dropped.graph(addr), library.names[addr]
        need = worst_stack(addr, *graph, library.names)[0] + library.funcs[library.by_name[stack_rules.THREAD_BASE[0]]].frame_bytes
        report.append(f"  {name:14s} {need:6d} / {stack:6d} B ({100.0 * need / stack:5.1f}%) a library's own")
        if need > stack * max_ratio:
            errors.append(f"stack budget exceeded: {name} needs {need} B of {stack} B, and a library fixes that stack")
        if graph[0].keys() & before:
            errors.append(f"{name} can panic, and a library fixes its stack")
    return errors


def object_at(elf, addr):
    """The object of data that `addr` lies in, in words."""
    for start, size, kind, name in elf.symbols:
        if kind == elf_read.STT_OBJECT and start <= addr < start + size:
            return f"byte {addr - start} of {name}, an object of {size} B at {start:#x}"
    start = max((at for at in elf.starts if at <= addr), default=addr)
    end = min((at for at in elf.starts if at > addr), default=start)
    return f"byte {addr - start} of a nameless object of {end - start} B at {start:#x}"


def deepest_drop(dropped, tables, elf):
    """The line that tells which table makes dropping an unknown object cost most."""
    known, dp = dropped.any & dropped.frames.keys(), build_stack_dp(dropped.frames, dropped.calls, dropped.names)
    needs = {
        table: worst_stack(drop, dropped.frames, dropped.calls, dropped.names, dp)[0]
        for table, (drop, _) in tables.items()
        if drop in known
    }
    if not needs:
        return None
    table = max(needs, key=needs.get)
    size, alignment = (elf.read_u32(table + at) for at in (4, 8))
    return (
        f"check_stacks: dropping an unknown object: at most {needs[table]} B, by {dropped.names[tables[table][0]]}; "
        f"its table at {table:#x} (size {size}, alignment {alignment}) is {object_at(elf, table)}"
    )


def analyze(
    funcs,
    addr_to_name,
    all_by_name,
    budgets,
    route_handlers,
    stack_sizes=None,
    elf_stacksize=None,
    rsf_stacksize=None,
    cia_stacksize=None,
    sevenz_path=None,
    max_frame=stack_rules.DEFAULT_MAX_FRAME,
    max_ratio=stack_rules.DEFAULT_MAX_RATIO,
    overhead=stack_rules.TRAMPOLINE_OVERHEAD,
    tables=None,
    elf=None,
    *,
    coders,
):
    """Runs all stack-safety checks and returns `(errors, report_lines)`.

    With `elf` the last two lines tell the deepest drop and what a panic needs.
    `coders` is how many decoders of an archive can read from one another."""
    errors = []
    report = []
    frames, calls, direct_only, unresolved_routes = build_callgraph(
        funcs, addr_to_name, stack_sizes or {}, route_handlers
    )
    for route in unresolved_routes:
        errors.append(f"HTTP route handler resolved to zero ELF symbols: {route}")
    followed = {}
    if elf is not None:
        data = objects.Objects(elf, funcs)
        library = libraries.Libraries(funcs, addr_to_name, elf, data)
        followed, both = library.calls, library.calls | library.more
        errors += library.errors
        # The unwinder comes after the hook, so no way to a panic leads through it.
        direct = direct_only | {addr: direct_only[addr] | to for addr, to in both.items() if not addr_to_name[addr].startswith(stack_rules.UNWINDER)}
        calls.update({addr: (direct_only if addr in followed else calls)[addr] | to for addr, to in both.items()})

    src_main = budgets["Main"]
    if elf_stacksize is not None and elf_stacksize != src_main:
        errors.append(f"__stacksize__ in ELF ({elf_stacksize:#x}) != app/src/plat/mod.rs ({src_main:#x})")
    if rsf_stacksize is not None and rsf_stacksize != src_main:
        errors.append(f"StackSize in app.rsf ({rsf_stacksize:#x}) != app/src/plat/mod.rs ({src_main:#x})")
    if cia_stacksize is not None and cia_stacksize != src_main:
        errors.append(f"StackSize in CIA ExHeader ({cia_stacksize:#x}) != app/src/plat/mod.rs ({src_main:#x})")

    for addr, size in sorted(frames.items(), key=lambda item: item[1], reverse=True):
        name = addr_to_name[addr]
        ceiling = stack_rules.FRAME_CEILINGS.get(name, max_frame)
        if size > ceiling:
            errors.append(f"frame too large: {name} uses {size} B (limit {ceiling} B)")

    thread_roots = []
    for addr, name in sorted(addr_to_name.items()):
        if addr not in frames:
            continue
        if name in stack_rules.ON_MAIN:
            thread_roots.append((addr, "Main", "Main", name))
        elif "FnOnce<()>>::call_once::{shim:vtable#0}" in name:
            classified = stack_rules.classify_closure(name)
            if classified is None:
                errors.append(f"unclassified FnOnce<()> closure: {name}")
            elif classified[1] is not None:
                thread_roots.append((addr, classified[0], classified[1], name))

    # Each thread but the first runs these around its work.
    base = {addr: stack_rules.THREAD_BASE.count(name) for addr, name in addr_to_name.items() if addr in frames and name in stack_rules.THREAD_BASE}
    held = sum(frames[addr] * times for addr, times in base.items())
    if held > overhead:
        errors.append(f"a new thread's stack holds {held} B under its work, more than the {overhead} B counted for it")
    for addr, label, _, _ in thread_roots:
        if label != "Main":
            calls[addr] = calls[addr] | base.keys()

    dropped = drops.Drops(funcs, addr_to_name, tables or {}, {root[0] for root in thread_roots}, frames, calls, followed.keys())
    reached = {}
    for addr, label, budget_key, name in thread_roots:
        budget = budgets[budget_key]
        graph = dropped.graph(addr)
        reached.setdefault(label, set()).update(graph[0])
        raw_depth, chain = worst_stack(addr, *read_chains.unfold(addr, *graph, direct_only, addr_to_name, coders))
        total = raw_depth + overhead
        limit = int(budget * max_ratio)
        pct = 100.0 * total / budget if budget else 0.0
        report.append(f"  {label:14s} {total:6d} / {budget:6d} B ({pct:5.1f}%) {name[:72]}")
        if total > limit:
            largest = sorted(chain, key=lambda item: item[1], reverse=True)[:5]
            top = ", ".join(f"{fn[:90]}={sz}B" for fn, sz in largest)
            errors.append(
                f"stack budget exceeded: {label} ({name}) needs {total} B "
                f"({pct:.1f}% of {budget} B, limit {limit} B); top frames: {top}"
            )

    warm_nodes = [a for a in frames if not stack_rules.is_cold(addr_to_name[a])]
    warm_edges = {
        a: {b for b in direct_only.get(a, ()) if b in frames and not stack_rules.is_cold(addr_to_name[b])}
        for a in warm_nodes
    }
    for comp in tarjan_sccs(warm_nodes, warm_edges):
        names = sorted(addr_to_name[a] for a in comp)
        if not all(any(n.startswith(prefix) for prefix in stack_rules.ALLOWED_SCC_PREFIXES) for n in names):
            errors.append(f"unallowlisted recursion SCC ({len(names)}): {', '.join(names[:4])}")

    for addr, fn in funcs.items():
        if bounded_frame(addr, funcs, addr_to_name) is None:
            errors.append(f"dynamic SP allocation in {addr_to_name[addr]}: {fn.dynamic_sp[0]}")

    for addr, fn in funcs.items():
        caller = addr_to_name[addr]
        for tgt in fn.direct_calls | fn.tail_branches:
            callee = addr_to_name.get(tgt, "")
            if callee == "pthread_create" and not any(caller.startswith(p) for p in stack_rules.ALLOWED_PTHREAD_CREATE):
                errors.append(f"disallowed pthread_create caller: {caller}")
            elif callee == "threadCreate" and caller not in stack_rules.ALLOWED_THREAD_CREATE:
                errors.append(f"disallowed threadCreate caller: {caller}")
            elif callee == MAKES_THREAD and caller not in stack_rules.ALLOWED_SVC_CREATE_THREAD:
                errors.append(f"disallowed {MAKES_THREAD} caller: {caller}")
            elif any(tok in callee for tok in stack_rules.STD_SPAWN_CALLEES):
                errors.append(f"disallowed std::thread::spawn caller: {caller} -> {callee}")
    for sym in all_by_name:
        if any(tok in sym for tok in stack_rules.STD_SPAWN_CALLEES):
            errors.append(f"disallowed std::thread spawn symbol linked: {sym}")

    if elf is not None:
        after = panics.After(funcs, addr_to_name, frames, calls, direct, elf, tables or {}, reached, worst_stack, data, followed.keys(), library.devices)
        wrong, line = panics.check(after, {label: budgets[key] for _, label, key, _ in thread_roots}, max_ratio)
        errors += wrong + own_threads(library, dropped, after.before, max_ratio, report)
        report += [deepest_drop(dropped, tables or {}, elf), line]

    if sevenz_path is not None:
        errors.extend(stack_rules.check_sevenz_single_thread(sevenz_path))

    return errors, report


def settle_names(names, every, routes):
    """Names each function as the rules of this check know it, and tells what they know twice."""
    asked = [is_one for _, *both in stack_rules.dispatch_rules() for is_one in both] + [functools.partial(match_route_handler, route=route) for route in routes]
    asked += [stack_rules.is_cold, call_sites.PAYLOAD_MAKER.__eq__, MAKES_THREAD.__eq__, ROUTERS.__contains__]
    return known_names.Rules(stack_rules, libraries, objects, panics, read_chains, asked=asked).settle(names, every)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--elf", required=True, help="Path to app.elf")
    parser.add_argument("--rsf", default=os.path.join(ROOT, "app/meta/app.rsf"), help="Path to app.rsf")
    parser.add_argument("--cia", help="Optional path to kgb.cia to cross-check ExHeader StackSize")
    parser.add_argument("--root", default=ROOT, help="Repository root for source-of-truth budgets")
    parser.add_argument("--max-frame", type=int, default=stack_rules.DEFAULT_MAX_FRAME)
    parser.add_argument("--max-ratio", type=float, default=stack_rules.DEFAULT_MAX_RATIO)
    parser.add_argument("--overhead", type=int, default=stack_rules.TRAMPOLINE_OVERHEAD)
    parser.add_argument("--verbose", action="store_true", help="Print every thread's stack summary")
    args = parser.parse_args(argv)

    with open(args.elf, "rb") as handle:
        elf = elf_read.Elf32(handle.read())
    if untold := objects.untold(elf):
        for error in untold:
            print(f"check_stacks: FAIL: {error}", file=sys.stderr)
        return 1
    addr_to_name, all_by_name = elf_read.read_nm(args.elf)
    funcs = elf_read.parse_disasm(elf_read.read_objdump(args.elf))
    for fn in funcs.values():
        fn.numbers = {at for at in fn.words if at not in elf.pointers}
    stack_sizes = elf.stack_sizes()

    elf_stacksize = elf.read_u32(all_by_name["__stacksize__"][0][0]) if "__stacksize__" in all_by_name else None
    rsf_stacksize = None
    if args.rsf and os.path.exists(args.rsf):
        with open(args.rsf, encoding="utf-8") as handle:
            rsf_stacksize = cia_read.parse_rsf(handle.read()).stack_size
    cia_stacksize = None
    if args.cia:
        with open(args.cia, "rb") as handle:
            cia_stacksize = cia_read.parse_cia(handle.read()).stack_size

    budgets = stack_rules.load_budgets(args.root)
    routes = stack_rules.parse_route_handlers(os.path.join(args.root, "server/src/routes.rs"))
    sevenz = os.path.join(args.root, "server/src/archive/sevenz.rs")
    twice = settle_names(addr_to_name, all_by_name, routes)

    tables = drops.read_tables(elf, funcs)
    errors, report = analyze(
        funcs=funcs,
        addr_to_name=addr_to_name,
        all_by_name=all_by_name,
        budgets=budgets,
        route_handlers=routes,
        stack_sizes=stack_sizes,
        elf_stacksize=elf_stacksize,
        rsf_stacksize=rsf_stacksize,
        cia_stacksize=cia_stacksize,
        sevenz_path=sevenz,
        max_frame=args.max_frame,
        max_ratio=args.max_ratio,
        overhead=args.overhead,
        tables=tables,
        elf=elf,
        coders=stack_rules.most_coders(args.root),
    )
    *threads, dropping, after_panic = report
    if not funcs:
        errors.append("no functions parsed from ELF disassembly")
    elif sum(len(fn.direct_calls) for fn in funcs.values()) == 0:
        errors.append("no direct function calls parsed from ELF disassembly")
    if strays := objects.strays(elf, funcs):
        errors.append(f"{len(strays)} addresses lead into the code where no function starts, so what they run is not counted; the first is {min(strays):#x}, held at {strays[min(strays)]:#x}")
    if not tables:
        errors.append("no trait object's table found in the ELF")
    if "app::main" not in addr_to_name.values():
        errors.append("app::main symbol missing from ELF (stripped binary?)")
    if elf_stacksize is None:
        errors.append("__stacksize__ symbol missing from ELF")
    if not threads:
        errors.append("zero thread roots checked in ELF")
    errors.extend(twice + stack_rules.unmatched_rules(addr_to_name.values()))
    errors.extend(read_chains.unlisted(addr_to_name, tables))
    errors.extend(drops.check_work(args.root))

    if args.verbose:
        for line in threads:
            print(line)
    for line in filter(None, (dropping, after_panic)):
        print(line)
    for name in stack_rules.misnamed_drops(funcs, addr_to_name):
        print(f"check_stacks: note: not the drop its name says: {name}")
    for name in drops.unproved(funcs, addr_to_name, tables):
        print(
            f"check_stacks: note: {name} uses an I/O error's drops in a way that drops.py does not follow, "
            "so an error may hold any object and the figures rise; teach drops.py that code before enlarging a stack"
        )
    found = call_sites.tally(funcs)
    share = sum(n for kinds, n in found.items() if call_sites.UNKNOWN in kinds) / max(found.total(), 1)
    listed = ", ".join(f"{n} {kinds}" for kinds, n in found.most_common())
    print(f"check_stacks: {found.total()} calls through a pointer: {listed}; {share:.1%} undecided")
    if share > stack_rules.MOST_UNDECIDED:
        print(f"check_stacks: note: more than {stack_rules.MOST_UNDECIDED:.0%} undecided; see whether call_sites.py knows the compiler's code")
    for kind in (call_sites.DROP, call_sites.ERROR):
        if not any(kind in kinds for kinds in found):
            errors.append(f"no call told to be of kind {kind}: call_sites.py does not know the compiler's code")
    if errors:
        for err in errors:
            print(f"check_stacks: FAIL: {err}", file=sys.stderr)
        return 1
    print(f"check_stacks: OK ({len(threads)} thread roots checked)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
