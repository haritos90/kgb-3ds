"""Unit tests for `tools/check_stacks.py`, `tools/stack_rules.py` and `tools/elf_read.py`."""

import contextlib
import io
import os
import shutil
import struct
import unittest
from unittest import mock

import check_stacks
import elf_read
import stack_rules

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SCRATCH = os.path.join(ROOT, "target", "check-stacks-unit")


def sample_budgets():
    return {
        "Main": 0x40000,
        "Camera": 0x8000,
        "Sampler": 0x8000,
        "Worker::Music": 0x10000,
        "Worker::Connection": 0x10000,
        "Worker::Poll": 0x8000,
        "Worker::Lane": 0x20000,
    }


def make_uleb128(value):
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


class DisasmAndStackSizes(unittest.TestCase):
    def test_parses_arm_prologues_and_generic_address_targets(self):
        disasm = """
00100000 <raw_caller>:
  100000: e92d4ff0 push {r4, r5, r6, r7, r8, r9, sl, fp, lr}
  100004: e24dd004 sub sp, sp, #4
  100008: ed2d8b06 vpush {d8-d10}
  10000c: e24ddfd6 sub sp, sp, #856 @ 0x358
  100010: e24ddb09 sub sp, sp, #9216 @ 0x2400
  100014: eb000010 bl 10005c <raw_callee>
  100018: e12fff33 blx r3

0010005c <raw_callee>:
  10005c: e52de004 str lr, [sp, #-4]!
  100060: e24dd010 sub sp, sp, #16
  100064: eafffffc b 10005c <raw_callee>
"""
        funcs = elf_read.parse_disasm(disasm)
        self.assertEqual(funcs[0x100000].frame_bytes, 36 + 4 + 24 + 856 + 9216)
        self.assertEqual(funcs[0x100000].direct_calls, {0x10005C})
        self.assertTrue(funcs[0x100000].code)
        self.assertEqual(funcs[0x10005C].frame_bytes, 4 + 16)
        # Intra-function branch back to offset +0 is a loop, not a tail call.
        self.assertEqual(funcs[0x10005C].tail_branches, set())

        nm_text = (
            "00100000 0000005c t app::main\n"
            "0010005c 00000010 t <Foo<Bar<u32, Baz<u8>>> as Qux<Vec<i32>>>::run\n"
        )
        addr_to_name, _ = elf_read.parse_nm(nm_text)
        frames, calls, _, _ = check_stacks.build_callgraph(funcs, addr_to_name, {}, set())
        self.assertIn(0x10005C, calls[0x100000])
        self.assertEqual(frames[0x10005C], 20)

    def test_parses_hex_mnemonics_llvm_objdump_and_zero_size_nm(self):
        disasm = """
00100000 <gnu_fn>:
  100000:\te0800001 \tadd\tr0, r0, r1
  100004:\te0a00002 \tadc\tr0, r0, r2
  100008:\te7c7001f \tbfc\tr0, #0, #8
  10000c:\t3a000005 \tbcc\t100030 <target_fn>
  100010:\tea000006 \tb\t100030 <target_fn>

00100030 <llvm_fn>:
  100030: e59f1010     \tldr\tr1, [pc, #0x10]         @ 0x100048 <llvm_fn+0x18>
  100034: eb000010     \tbl\t0x100080 <callee_fn>     @ imm = #0x44
  100038: ef0000b0     \tsvc\t#0xb0
  10003c: ea00000f     \tb\t0x100080 <callee_fn>      @ imm = #0x3c
  100048: d4 45 64 00  \t.word\t0x006445d4
"""
        funcs = elf_read.parse_disasm(disasm)
        self.assertEqual(funcs[0x100000].tail_branches, {0x100030})
        self.assertEqual(len(funcs[0x100000].v7_ops), 1)
        self.assertIn("bfc", funcs[0x100000].v7_ops[0])
        self.assertEqual(funcs[0x100030].direct_calls, {0x100080})
        self.assertEqual(funcs[0x100030].tail_branches, {0x100080})
        self.assertEqual(funcs[0x100030].words, {0x100048: 0x006445D4})
        self.assertEqual(funcs[0x100030].pc_loads, [(0x100030, "r1", 0x100048)])
        self.assertEqual(funcs[0x100030].svcs, [0xB0])

        nm_text = (
            "00100000 t <Foo as Bar>::baz\n"
            "00100004 d a spaced data\n"
            "00100030 00000020 T normal_fn\n"
            "         U extern_sym\n"
        )
        code, all_syms = elf_read.parse_nm(nm_text)
        self.assertEqual(code[0x100000], "<Foo as Bar>::baz")
        self.assertEqual(code[0x100030], "normal_fn")
        self.assertIn("a spaced data", all_syms)
        self.assertNotIn("extern_sym", all_syms)

    def test_stack_sizes_section_takes_max_over_disasm(self):
        raw = struct.pack("<I", 0x100000 | 1) + make_uleb128(4096) + struct.pack("<I", 0x10005C) + make_uleb128(8)
        parsed = elf_read.parse_stack_sizes_section(raw)
        self.assertEqual(parsed, {0x100000: 4096, 0x10005C: 8})
        disasm = """
00100000 <f1>:
  100000: e24dd010 sub sp, sp, #16
0010005c <f2>:
  10005c: e24dd040 sub sp, sp, #64
"""
        funcs = elf_read.parse_disasm(disasm)
        addr_to_name = {0x100000: "f1", 0x10005C: "f2"}
        frames, _, _, _ = check_stacks.build_callgraph(funcs, addr_to_name, parsed, set())
        self.assertEqual(frames[0x100000], 4096)
        self.assertEqual(frames[0x10005C], 64)


class SourceOfTruthParsing(unittest.TestCase):
    def test_loads_real_budgets_and_routes_from_repo(self):
        budgets = stack_rules.load_budgets(ROOT)
        self.assertEqual(budgets["Main"], 0x40000)
        self.assertEqual(budgets["Camera"], 0x8000)
        self.assertEqual(budgets["Sampler"], 0x8000)
        self.assertEqual(budgets["Worker::Music"], 0x20000)
        self.assertEqual(budgets["Worker::Poll"], 0x8000)
        self.assertEqual(budgets["Worker::Extract"], 0x20000)
        routes = stack_rules.parse_route_handlers(os.path.join(ROOT, "server/src/routes.rs"))
        self.assertGreaterEqual(len(routes), 47)
        self.assertNotIn("server::handler", routes)
        self.assertIn("server::api::status::info", routes)
        self.assertIn("server::api::debug::internet", routes)
        self.assertIn("server::dav::get", routes)
        self.assertIn("server::install::http::post", routes)
        self.assertIn("server::auth::sign_in_script", routes)

    def test_classifies_nonblocking_worker_closures(self):
        cases = (
            (
                "<<app::platform::card::CardWatcher>::watch<<app::plat::Plat>::watch_card::{closure#0}>::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Card", "Worker::Card"),
            ),
            (
                "<<app::platform::standing::Standing>::pass<<app::plat::Plat>::errands::{closure#0}, <app::plat::Plat>::pass::{closure#0}>::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Standing", "Worker::Standing"),
            ),
            (
                "<<app::app::App>::delete_update::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Keep", "Worker::Keep"),
            ),
            (
                "<<app::app::App>::decline_update::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Keep", "Worker::Keep"),
            ),
            (
                "<<app::app::App>::install_update::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Lane", "Worker::Lane"),
            ),
            (
                "<<app::nav::lane::Lane<app::app::Outcome>>::start_as<<app::app::App>::pass_leaving::{closure#1}>::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Server", "Worker::Server"),
            ),
            (
                "<<app::app::App>::delete_download::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Lane", "Worker::Lane"),
            ),
            (
                "<<app::nav::titles::launch::retro::NotedJumps>::pump::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Keep", "Worker::Keep"),
            ),
            (
                "<app::nav::link::install::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Lane", "Worker::Lane"),
            ),
            (
                "<app::nav::files::work::install::{closure#2} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Lane", "Worker::Lane"),
            ),
            (
                "<app::nav::jobs::options::resume::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("Lane", "Worker::Lane"),
            ),
            (
                "<<server::install::Installer>::start_cleanup::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                ("InstallQueue", "Worker::InstallQueue"),
            ),
        )
        for symbol, expected in cases:
            self.assertEqual(stack_rules.classify_closure(symbol), expected)

    def test_sevenz_single_thread_check_passes_and_catches_regressions(self):
        real = os.path.join(ROOT, "server/src/archive/sevenz.rs")
        self.assertEqual(stack_rules.check_sevenz_single_thread(real), [])
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH, exist_ok=True)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        missing = os.path.join(SCRATCH, "missing.rs")
        with open(missing, "w", encoding="utf-8") as handle:
            handle.write("let mut r = ArchiveReader::new_with_memory_limit(s, p, k)?;\n")
        self.assertTrue(stack_rules.check_sevenz_single_thread(missing))
        multi = os.path.join(SCRATCH, "multi.rs")
        with open(multi, "w", encoding="utf-8") as handle:
            handle.write("let mut r = ArchiveReader::new(s)?;\nr.set_thread_count(4);\n")
        self.assertTrue(stack_rules.check_sevenz_single_thread(multi))


class AnalysisChecks(unittest.TestCase):
    def test_clean_synthetic_elf_passes(self):
        disasm = """
00100000 <main_fn>:
  100000: e24dd040 sub sp, sp, #64
  100004: eb000010 bl 10004c <spawn_fn>
0010004c <spawn_fn>:
  10004c: e24dd020 sub sp, sp, #32
  100050: eb000010 bl 100098 <pthread_create>
00100098 <pthread_create>:
  100098: e24dd010 sub sp, sp, #16
  10009c: eb000010 bl 1000e4 <threadCreate>
001000e4 <threadCreate>:
  1000e4: e24dd010 sub sp, sp, #16
  1000e8: eb000010 bl 100130 <svcCreateThread>
00100130 <svcCreateThread>:
  100130: ef000008 svc 0x00000008
00100200 <archive_rename>:
  100200: eb000010 bl 100280 <archive_utf16path>
  100204: e04dd003 sub sp, sp, r3
00100280 <archive_utf16path>:
  100280: e3530b01 cmp r3, #1024
00100300 <poll_closure>:
  100300: e24dd080 sub sp, sp, #128
"""
        funcs = elf_read.parse_disasm(disasm)
        names = {
            0x100000: "app::main",
            0x10004C: "app::plat::thread::spawn",
            0x100098: "pthread_create",
            0x1000E4: "threadCreate",
            0x100130: "svcCreateThread",
            0x100200: "archive_rename",
            0x100280: "archive_utf16path",
            0x100300: "<<app::plat::Plat>::start::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
        }
        errors, report = check_stacks.analyze(
            funcs=funcs,
            addr_to_name=names,
            all_by_name={},
            budgets=sample_budgets(),
            route_handlers=set(),
            elf_stacksize=0x40000,
            rsf_stacksize=0x40000,
            cia_stacksize=0x40000,
            coders=1,
        )
        self.assertEqual(errors, [])
        self.assertEqual(len(report), 2)

    def test_catches_music_dyn_decoder_overflow_and_frame_ceiling(self):
        disasm = """
00100000 <music_root>:
  100000: e24dd90a sub sp, sp, #40960
  100004: eb000010 bl 10004c <player_open>
0010004c <player_open>:
  10004c: e24dd080 sub sp, sp, #128
  100050: e12fff33 blx r3
00100098 <mp3_open>:
  100098: e24dd90a sub sp, sp, #40960
"""
        funcs = elf_read.parse_disasm(disasm)
        names = {
            0x100000: "<app::music::start::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
            0x10004C: "<server::music::player::Player>::open_from",
            0x100098: "<server::music::mp3::Mp3 as server::music::decode::Decoder>::open",
        }
        errors, _ = check_stacks.analyze(funcs, names, {}, sample_budgets(), set(), coders=1)
        joined = "\n".join(errors)
        self.assertIn("stack budget exceeded: Music", joined)
        self.assertIn("frame too large", joined)

    def test_the_panic_hook_keeps_a_small_frame(self):
        disasm = """
00100000 <keep>:
  100000: e24ddd12 sub sp, sp, #1152
"""
        names = {0x100000: "app::crash::keep::<app::plat::bare::rest, app::plat::bare::add_panic>"}
        errors, _ = check_stacks.analyze(elf_read.parse_disasm(disasm), names, {}, sample_budgets(), set(), coders=1)
        self.assertIn("frame too large: app::crash::keep", "\n".join(errors))

    def test_catches_http_route_handler_budget_overflow(self):
        disasm = """
00100000 <conn_root>:
  100000: e24dd904 sub sp, sp, #16384
  100004: eb000010 bl 10004c <router_dispatch>
0010004c <router_dispatch>:
  10004c: e24dd904 sub sp, sp, #16384
  100050: e12fff33 blx r3
00100098 <big_handler>:
  100098: e24dd904 sub sp, sp, #16384
"""
        funcs = elf_read.parse_disasm(disasm)
        names = {
            0x100000: "<server::net::hire::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
            0x10004C: "server::router::dispatch",
            0x100098: "server::api::status::info",
        }
        errors, _ = check_stacks.analyze(funcs, names, {}, sample_budgets(), {"server::api::status::info"}, coders=1)
        self.assertTrue(any("stack budget exceeded: Connection" in err for err in errors), errors)

    def test_catches_unclassified_closure_and_stacksize_mismatch(self):
        disasm = """
00100000 <unknown_closure>:
  100000: e24dd020 sub sp, sp, #32
"""
        funcs = elf_read.parse_disasm(disasm)
        names = {
            0x100000: "<app::brand_new::worker::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
        }
        errors, _ = check_stacks.analyze(
            funcs, names, {}, sample_budgets(), set(), elf_stacksize=0x20000, rsf_stacksize=0x10000, cia_stacksize=0x8000, coders=1
        )
        joined = "\n".join(errors)
        self.assertIn("unclassified FnOnce<()> closure", joined)
        self.assertIn("__stacksize__ in ELF", joined)
        self.assertIn("StackSize in app.rsf", joined)
        self.assertIn("StackSize in CIA ExHeader", joined)

    def test_a_part_of_the_stack_that_a_register_tells_counts_with_its_bound(self):
        path = "00100000 <a>:\n  100000: e24dd010 sub sp, sp, #16\n  100004: eb000010 bl 100100 <b>\n  100008: e04dd003 sub sp, sp, r3\n00100100 <b>:\n  100100: e3530b01 {}\n"
        names = {0x100000: "archive_rename", 0x100100: "archive_utf16path"}
        for bound, by, size in (("cmp r3, #1024", {}, 16 + 2056), ("cmp r3, #2048", {}, 16), ("mov r3, #1024", {}, 16), ("cmp r3, #1024", {0x100100: "other"}, 16), ("cmp r3, #1024", {0x100000: "x"}, 16)):
            funcs = elf_read.parse_disasm(path.format(bound))
            self.assertEqual(check_stacks.build_callgraph(funcs, names | by, {}, set())[0][0x100000], size, bound)
            errors, _ = check_stacks.analyze(funcs, names | by, {}, sample_budgets(), set(), coders=1)
            self.assertEqual(any("dynamic SP allocation" in error for error in errors), size == 16, bound)

    def test_catches_unallowlisted_recursion_and_dynamic_sp_and_rogue_spawner(self):
        disasm = """
00100000 <rec_a>:
  100000: eb000010 bl 100048 <rec_b>
00100048 <rec_b>:
  100048: ebffffec bl 100000 <rec_a>
00100090 <bad_alloca>:
  100090: e04dd003 sub sp, sp, r3
001000d0 <rogue_thread>:
  1000d0: eb000010 bl 100118 <pthread_create>
  1000d4: eb000010 bl 100160 <svcCreateThread>
  1000d8: eb000010 bl 1001a0 <std_spawn>
00100118 <pthread_create>:
  100118: e12fff1e bx lr
00100160 <svcCreateThread>:
  100160: ef000008 svc 0x00000008
001001a0 <std_spawn>:
  1001a0: e12fff1e bx lr
"""
        funcs = elf_read.parse_disasm(disasm)
        names = {
            0x100000: "app::bad::rec_a",
            0x100048: "app::bad::rec_b",
            0x100090: "app::bad::alloca_user",
            0x1000D0: "app::bad::rogue",
            0x100118: "pthread_create",
            0x100160: "svcCreateThread",
            0x1001A0: "std::thread::spawn<app::bad::h, ()>",
        }
        all_syms = {
            "std::thread::spawn<app::bad::f, ()>": [(0x100200, "t")],
            "<std::thread::lifecycle::spawn_unchecked<app::bad::g, ()> as core::ops::FnOnce<()>>::call_once": [
                (0x100210, "t")
            ],
        }
        errors, _ = check_stacks.analyze(funcs, names, all_syms, sample_budgets(), set(), coders=1)
        joined = "\n".join(errors)
        self.assertIn("unallowlisted recursion SCC", joined)
        self.assertIn("dynamic SP allocation in app::bad::alloca_user", joined)
        self.assertIn("disallowed pthread_create caller: app::bad::rogue", joined)
        self.assertIn("disallowed svcCreateThread caller: app::bad::rogue", joined)
        self.assertIn("disallowed std::thread::spawn caller: app::bad::rogue -> std::thread::spawn<app::bad::h, ()>", joined)
        self.assertIn("disallowed std::thread spawn symbol linked: std::thread::spawn<app::bad::f, ()>", joined)
        self.assertIn("spawn_unchecked<app::bad::g", joined)

    def test_tail_call_vtable_shim_catches_overflow_in_gnu_and_llvm_syntax(self):
        for branch_line in (
            "  100000:\tea000003 \tb\t100010 <mdns_body>",
            "  100000: ea000003     \tb\t0x100010 <mdns_body> @ imm = #0x8",
        ):
            disasm = f"""
00100000 <mdns_shim>:
{branch_line}
00100010 <mdns_body>:
  100010: e24dd904 sub sp, sp, #16384
  100014: eb000002 bl 100020 <mdns_leaf>
00100020 <mdns_leaf>:
  100020: e24dd904 sub sp, sp, #16384
"""
            funcs = elf_read.parse_disasm(disasm)
            names = {
                0x100000: "<<server::mdns::Responder>::start::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
                0x100010: "server::mdns::run_body",
                0x100020: "server::mdns::run_leaf",
            }
            budgets = sample_budgets() | {"Worker::Mdns": 0x8000}
            errors, _ = check_stacks.analyze(funcs, names, {}, budgets, set(), coders=1)
            self.assertTrue(any("stack budget exceeded: Mdns" in err for err in errors), errors)
            self.assertTrue(any("top frames: server::mdns::run_body=16384B" in err for err in errors), errors)

    def test_reexported_http_routes_injected_and_unresolved_routes_fail(self):
        disasm = """
00100000 <conn_root>:
  100000: e24dd904 sub sp, sp, #16384
  100004: eb000010 bl 10004c <router_dispatch>
0010004c <router_dispatch>:
  10004c: e24dd904 sub sp, sp, #16384
  100050: e12fff33 blx r3
00100098 <probe_internet>:
  100098: e24dd904 sub sp, sp, #16384
001000e0 <dav_get>:
  1000e0: e24dd040 sub sp, sp, #64
"""
        funcs = elf_read.parse_disasm(disasm)
        names = {
            0x100000: "<server::net::hire::{closure#0} as core::ops::function::FnOnce<()>>::call_once::{shim:vtable#0}",
            0x10004C: "server::router::dispatch",
            0x100098: "server::api::debug::probe::internet",
            0x1000E0: "server::dav::get::get",
        }
        routes = {"server::api::debug::internet", "server::dav::get", "server::api::missing::nope"}
        errors, _ = check_stacks.analyze(funcs, names, {}, sample_budgets(), routes, coders=1)
        joined = "\n".join(errors)
        self.assertIn("stack budget exceeded: Connection", joined)
        self.assertIn("HTTP route handler resolved to zero ELF symbols: server::api::missing::nope", joined)
        self.assertNotIn("server::api::debug::internet", [e for e in errors if "zero ELF" in e])
        self.assertNotIn("server::dav::get", [e for e in errors if "zero ELF" in e])

    def test_worst_stack_cycle_safe_deterministic_and_linear(self):
        # Cycle A <-> B with exit A -> L must give full cycle + exit from both X -> A and Y -> B.
        frames = {1: 10, 2: 10, 3: 100, 4: 200, 5: 500}
        calls = {1: {3}, 2: {4}, 3: {4, 5}, 4: {3}}
        names = {1: "X", 2: "Y", 3: "A", 4: "B", 5: "L"}
        dp = check_stacks.build_stack_dp(frames, calls, names)
        self.assertEqual(check_stacks.worst_stack(1, frames, calls, names, stack_dp=dp)[0], 810)
        self.assertEqual(check_stacks.worst_stack(2, frames, calls, names, stack_dp=dp)[0], 810)

        # Chain of 30 connected 2-node SCCs (2^30 paths without condensation) runs in O(V+E).
        chain_frames = {i: 16 for i in range(60)}
        chain_names = {i: f"f{i}" for i in range(60)}
        chain_calls = {}
        for k in range(30):
            a, b = 2 * k, 2 * k + 1
            chain_calls[a] = {b} | ({2 * (k + 1)} if k + 1 < 30 else set())
            chain_calls[b] = {a} | ({2 * (k + 1)} if k + 1 < 30 else set())
        total, _ = check_stacks.worst_stack(0, chain_frames, chain_calls, chain_names)
        self.assertEqual(total, 60 * 16)

    def test_main_rejects_stripped_or_empty_elf(self):
        shutil.rmtree(SCRATCH, ignore_errors=True)
        os.makedirs(SCRATCH, exist_ok=True)
        self.addCleanup(shutil.rmtree, SCRATCH, True)
        elf_path = os.path.join(SCRATCH, "empty.elf")
        hdr = bytearray(52)
        struct.pack_into("<4s5B7xHHIIIIIHHHHHH", hdr, 0, b"\x7fELF", 1, 1, 1, 0, 0, 2, 40, 1, 0, 0, 0, 0, 52, 32, 0, 40, 0, 0)
        with open(elf_path, "wb") as handle:
            handle.write(hdr)
        buf = io.StringIO()
        with (
            mock.patch("elf_read.read_nm", return_value=({}, {})),
            mock.patch("elf_read.read_objdump", return_value=""),
            contextlib.redirect_stdout(io.StringIO()),
            contextlib.redirect_stderr(buf),
        ):
            rc = check_stacks.main(["--elf", elf_path, "--root", ROOT])
        self.assertEqual(rc, 1)
        err_text = buf.getvalue()
        self.assertIn("no functions parsed", err_text)
        self.assertIn("app::main symbol missing", err_text)
        self.assertIn("__stacksize__ symbol missing", err_text)
        self.assertIn("zero thread roots checked", err_text)

        buf2 = io.StringIO()
        one_fn = "00100000 <main_fn>:\n  100000: e12fff1e bx lr\n"
        with (
            mock.patch("elf_read.read_nm", return_value=({0x100000: "app::main"}, {})),
            mock.patch("elf_read.read_objdump", return_value=one_fn),
            contextlib.redirect_stdout(io.StringIO()),
            contextlib.redirect_stderr(buf2),
        ):
            rc2 = check_stacks.main(["--elf", elf_path, "--root", ROOT])
        self.assertEqual(rc2, 1)
        self.assertIn("no direct function calls parsed", buf2.getvalue())


if __name__ == "__main__":
    unittest.main()
