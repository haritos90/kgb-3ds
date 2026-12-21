"""Tests the presses of the Remote control tab's script, server/web/index/remote.js, under node.

The stand-in page and its steps are test_web_remote.py's.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import re
import unittest

from test_web_remote import leaves, run


def posts(snap):
    """Each press request's lines, split into words."""
    return [[line.split(" ") for line in request["body"].split("\n")] for request in snap["asked"] if request["method"] == "POST"]


def pressed(snap):
    """What every press request said, without numbers and times."""
    return [" ".join(words[1:-1]) for batch in posts(snap) for words in batch]


def middle(pixel, scale, start):
    """A point in the middle of console `pixel` shown at `scale`."""
    return start + (pixel + 0.5) * scale


class WebRemotePressing(unittest.TestCase):
    def test_a_point_on_the_bottom_screen_is_its_console_pixel_at_every_scale(self):
        corners = [(0, 0), (319, 0), (0, 239), (319, 239), (160, 120), (1, 238)]
        scales = [0.5, 2 / 3, 1, 1.25, 1.5, 2, 2.5, 3, 4, 5]
        spots, wanted = [], []
        for scale in scales:
            box = {"left": 17.25, "top": 40.5, "width": 320 * scale, "height": 240 * scale}
            for x, y in corners:
                spots.append([box, middle(x, scale, 17.25), middle(y, scale, 40.5)])
                wanted.append([x, y])
            spots += [[box, 17.25, 40.5], [box, 17.25 + 320 * scale, 40.5 + 240 * scale], [box, -5, 9000]]
            wanted += [[0, 0], [319, 239], [0, 239]]
        self.assertEqual(run([("show", "remote"), ("spots", spots)])[0], wanted)

    def test_a_key_goes_down_then_up_and_the_browsers_repeat_is_ignored(self):
        steps = [("show", "remote"), ("key", ["keydown", "KeyA"]), ("advance", 10), ("key", ["keydown", "KeyA", False, True])]
        steps += [("advance", 10), ("key", ["keyup", "KeyA"]), ("advance", 10), ("snap", None)]
        got = run(steps)[0]
        self.assertEqual(pressed(got), ["d A", "u A"])
        numbers = [int(words[0]) for batch in posts(got) for words in batch]
        self.assertEqual(numbers, sorted(set(numbers)))

    def test_every_key_of_the_map_reaches_the_console(self):
        codes = ["KeyA", "KeyB", "KeyX", "KeyY", "KeyL", "KeyR", "KeyQ", "KeyE", "Enter", "Backspace", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"]
        steps = [("show", "remote")]
        for code in codes:
            steps += [("key", ["keydown", code]), ("advance", 5), ("key", ["keyup", code]), ("advance", 5)]
        got = run(steps + [("snap", None)])[0]
        words = ["A", "B", "X", "Y", "L", "R", "ZL", "ZR", "START", "SELECT", "UP", "DOWN", "LEFT", "RIGHT"]
        self.assertEqual(pressed(got), [line for word in words for line in ("d " + word, "u " + word)])

    def test_shift_gives_zl_zr_and_the_circle_pad_fully_tilted(self):
        steps = [("show", "remote"), ("key", ["keydown", "KeyL", True]), ("advance", 5), ("key", ["keyup", "KeyL"]), ("advance", 5)]
        steps += [("key", ["keydown", "ArrowUp", True]), ("advance", 5), ("key", ["keydown", "ArrowRight", True]), ("advance", 5)]
        steps += [("key", ["keyup", "ArrowUp"]), ("advance", 5), ("key", ["keyup", "ArrowRight"]), ("advance", 5), ("snap", None)]
        got = run(steps)[0]
        self.assertEqual(pressed(got), ["d ZL", "u ZL", "c 0 156", "c 156 156", "c 156 0", "c 0 0"])

    def test_a_drag_is_a_touch_its_moves_gathered_then_a_lift(self):
        steps = [("show", "remote"), ("rect", {"left": 0, "top": 0, "width": 640, "height": 480})]
        steps += [("point", ["pointerdown", "bottom", 7, 1, 1]), ("advance", 5)]
        for at in range(1, 6):
            steps += [("point", ["pointermove", "bottom", 7, 1 + 20 * at, 1 + 10 * at]), ("advance", 8)]
        steps += [("point", ["pointermove", "bottom", 7, 101, 51]), ("advance", 100), ("point", ["pointerup", "bottom", 7, 101, 51]), ("advance", 10)]
        got = run(steps + [("snap", None)])[0]
        self.assertEqual(pressed(got), ["t 0 0", "t 10 5", "t 20 10", "t 30 15", "t 40 20", "t 50 25", "l"], "the same pixel again is not sent")
        batches = posts(got)
        self.assertEqual([len(batch) for batch in batches], [1, 5, 1], "moves wait 50 ms to go together")
        self.assertEqual([int(words[-1]) for words in batches[1]], [0, 8, 16, 24, 32], "at their own pace")

    def test_the_top_screen_takes_no_touch(self):
        steps = [("show", "remote"), ("point", ["pointerdown", "top", 1, 5, 5]), ("advance", 100), ("point", ["pointerup", "top", 1, 5, 5])]
        got = run(steps + [("advance", 100), ("snap", None)])[0]
        self.assertEqual(posts(got), [])

    def test_a_second_finger_on_the_screen_is_not_a_second_touch(self):
        steps = [("show", "remote"), ("point", ["pointerdown", "bottom", 1, 5, 5]), ("advance", 5)]
        steps += [("point", ["pointerdown", "bottom", 2, 300, 300]), ("advance", 5), ("point", ["pointerup", "bottom", 2, 300, 300])]
        steps += [("advance", 5), ("point", ["pointerup", "bottom", 1, 5, 5]), ("advance", 5), ("snap", None)]
        self.assertEqual(pressed(run(steps)[0]), ["t 2 2", "l"])

    def test_a_button_held_by_a_finger_and_a_key_goes_up_when_both_let_go(self):
        steps = [("show", "remote"), ("point", ["pointerdown", "A", 3, 0, 0]), ("advance", 5), ("key", ["keydown", "KeyA"]), ("advance", 5)]
        steps += [("point", ["pointerup", "A", 3, 0, 0]), ("advance", 5), ("snap", None), ("key", ["keyup", "KeyA"]), ("advance", 5), ("snap", None)]
        held, gone = run(steps)
        self.assertEqual((pressed(held), pressed(gone)), (["d A"], ["u A"]))

    def test_the_button_row_presses_each_key(self):
        words = ["L", "ZL", "ZR", "R", "UP", "DOWN", "LEFT", "RIGHT", "SELECT", "START", "Y", "X", "B", "A"]
        steps = [("show", "remote")]
        for n, word in enumerate(words):
            steps += [("point", ["pointerdown", word, n, 0, 0]), ("advance", 5), ("point", ["pointerup", word, n, 0, 0]), ("advance", 5)]
        got = run(steps + [("snap", None)])[0]
        self.assertEqual(pressed(got), [line for word in words for line in ("d " + word, "u " + word)])

    def test_a_held_control_looks_pressed_until_finger_and_key_let_go(self):
        steps = [("show", "remote"), ("point", ["pointerdown", "A", 3, 0, 0]), ("key", ["keydown", "KeyA"]), ("snap", None)]
        steps += [("point", ["pointerup", "A", 3, 0, 0]), ("snap", None), ("key", ["keyup", "KeyA"]), ("snap", None)]
        both, key, none = run(steps)
        self.assertEqual((both["held"], key["held"], none["held"]), (["A"], ["A"], []))

    def test_the_circle_pad_tilts_as_far_as_its_rim_under_a_drag_and_returns_when_let_go(self):
        steps = [("show", "remote"), ("rect", {"left": 60, "top": 60, "width": 80, "height": 80}), ("point", ["pointerdown", "pad", 4, 100, 100])]
        for x, y in [(120, 100), (180, 100), (100, 60), (70, 130)]:
            steps += [("advance", 60), ("point", ["pointermove", "pad", 4, x, y])]
        steps += [("advance", 60), ("snap", None), ("point", ["pointerup", "pad", 4, 70, 130]), ("advance", 10), ("snap", None)]
        tilted, back = run(steps)
        self.assertEqual(pressed(tilted), ["c 78 0", "c 156 0", "c 0 156", "c -110 -110"], "from where it was pressed, a radius is full tilt")
        self.assertEqual((tilted["knob"], pressed(back), back["knob"]), ("translate(-19.743589743589745%, 19.743589743589745%)", ["c 0 0"], "translate(0%, 0%)"))

    def test_a_drag_on_the_circle_pad_is_let_go_with_the_rest(self):
        steps = [("show", "remote"), ("rect", {"left": 0, "top": 0, "width": 80, "height": 80}), ("point", ["pointerdown", "pad", 4, 40, 40])]
        steps += [("point", ["pointermove", "pad", 4, 40, 0]), ("advance", 60), ("key", ["keydown", "Escape"]), ("advance", 5), ("snap", None)]
        steps += [("point", ["pointermove", "pad", 4, 80, 40]), ("advance", 3_000), ("snap", None)]
        gone, quiet = run(steps)
        self.assertEqual(pressed(gone), ["c 0 156", "c 0 0"])
        self.assertEqual(posts(quiet), [], "the drag ended with Escape")

    def test_a_lost_request_goes_again_with_the_same_numbers(self):
        steps = [("posted", {"lost": True}), ("show", "remote"), ("key", ["keydown", "KeyA"]), ("advance", 5), ("key", ["keyup", "KeyA"])]
        steps += [("advance", 1_900), ("snap", None), ("advance", 200), ("snap", None)]
        first, again = run(steps)
        self.assertEqual(posts(first), [[["1", "d", "A", "0"]]])
        self.assertEqual(posts(again), [[["1", "d", "A", "0"], ["2", "u", "A", "5"]]], "after two seconds, the same numbers")

    def test_a_refused_press_says_why_for_three_seconds(self):
        for code, said in [("console_only", "web_remote_console_only"), ("touch_held", "web_remote_touch_held"), ("too_large", "failed 413")]:
            status = 413 if code == "too_large" else 409
            steps = [("posted", {"status": status, "text": f'{{"code":"{code}"}}'}), ("show", "remote"), ("key", ["keydown", "KeyA"])]
            steps += [("advance", 5), ("key", ["keyup", "KeyA"]), ("advance", 2_900), ("snap", None), ("advance", 200), ("snap", None)]
            shown, gone = run(steps)
            self.assertEqual((shown["said"], gone["said"]), (said, ""), code)
            self.assertEqual(pressed(shown) + pressed(gone), ["d A", "u A"], "a refused press is not sent again")

    def test_a_held_key_keeps_the_console_hearing_and_nothing_held_is_quiet(self):
        steps = [("show", "remote"), ("key", ["keydown", "KeyA"]), ("advance", 1_000), ("snap", None)]
        steps += [("key", ["keyup", "KeyA"]), ("advance", 3_000), ("snap", None)]
        held, quiet = run(steps)
        self.assertEqual(pressed(held), ["d A", "k", "k"], "every 400 ms, within the console's one second")
        self.assertEqual(pressed(quiet), ["u A"])

    def test_blur_and_escape_let_go_of_everything(self):
        hold = [("key", ["keydown", "KeyA"]), ("key", ["keydown", "ArrowUp", True]), ("point", ["pointerdown", "bottom", 1, 5, 5]), ("advance", 5)]
        for letting in [("blur", None), ("key", ["keydown", "Escape"])]:
            steps = [("show", "remote"), *hold, ("snap", None), letting, ("advance", 5), ("snap", None), ("advance", 3_000), ("snap", None)]
            _, gone, quiet = run(steps)
            self.assertEqual(pressed(gone), ["u A", "c 0 0", "l"], letting[0])
            self.assertEqual(posts(quiet), [], "nothing held: no keep-alive")

    def test_leaving_the_tab_sends_no_press_and_lets_go_on_the_console(self):
        steps = [("show", "remote"), ("key", ["keydown", "KeyA"]), ("advance", 5), ("show", "files"), ("snap", None)]
        steps += [("key", ["keydown", "KeyB"]), ("key", ["keyup", "KeyA"]), ("advance", 3_000), ("snap", None)]
        left, after = run(steps)
        self.assertEqual(len(leaves(left)), 1, "the console lets go of what the page held")
        self.assertEqual(posts(after), [], "nothing while another tab shows")

    def test_a_batch_keeps_to_the_consoles_limits(self):
        steps = [("posted", {"status": 204, "after": 500}), ("show", "remote"), ("point", ["pointerdown", "bottom", 1, 0, 0]), ("advance", 1)]
        for at in range(1, 151):
            steps += [("point", ["pointermove", "bottom", 1, 2 * (at % 320), 2 * (at // 320)])]
        got = run(steps + [("point", ["pointerup", "bottom", 1, 0, 0]), ("advance", 2_000), ("snap", None)])[0]
        bodies = [request["body"] for request in got["asked"] if request["method"] == "POST"]
        self.assertTrue(all(len(body.encode()) <= 1024 and body.count("\n") < 64 for body in bodies), [len(body) for body in bodies])
        self.assertEqual(pressed(got), ["t 0 0"] + [f"t {at} 0" for at in range(1, 151)] + ["l"])
        self.assertGreater(len(bodies), 3)

    def test_the_shoulders_are_drawn_with_the_keys_that_press_them(self):
        html = run([("show", "remote"), ("html", None)])[0]
        shoulders = re.findall(r'<button class="b" data-k="(L|R|ZL|ZR)">(.*?)</button>', html)
        self.assertEqual(shoulders, [("L", "L"), ("ZL", "ZL<kbd>Q</kbd>"), ("ZR", "ZR<kbd>E</kbd>"), ("R", "R")])

    def test_the_console_typing_is_marked(self):
        header = {"slowed": False, "dark": False, "watchers": 1, "consoleOnly": 2}
        typing, plain = run([("show", "remote"), ("marks", header), ("marks", {**header, "consoleOnly": 1})])
        self.assertIn("web_remote_typing", typing)
        self.assertNotIn("web_remote_typing", plain)

    def test_the_console_scanning_is_marked(self):
        header = {"slowed": False, "dark": False, "watchers": 1, "consoleOnly": 4}
        scanning, plain = run([("show", "remote"), ("marks", header), ("marks", {**header, "consoleOnly": 1})])
        self.assertIn("web_remote_scanning", scanning)
        self.assertNotIn("web_remote_scanning", plain)



if __name__ == "__main__":
    unittest.main()
