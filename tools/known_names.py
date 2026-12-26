"""Tells by which of its names the rules know a function."""

import re
from collections import defaultdict


def texts(value):
    """Every text and pattern in the constant `value`."""
    if isinstance(value, (str, re.Pattern)):
        yield value
    elif isinstance(value, dict):
        yield from texts((*value, *value.values()))
    elif isinstance(value, (tuple, list, set, frozenset)):
        for each in value:
            yield from texts(each)


class Rules:
    """All that asks for a name: the constants of some modules, and `asked`, functions of a name."""

    def __init__(self, *modules, asked=()):
        self.asked = [each.search for each in self.held(modules) if isinstance(each, re.Pattern) and isinstance(each.pattern, str)] + [*asked]
        self.texts = {each for each in self.held(modules) if isinstance(each, str)}

    @staticmethod
    def held(modules):
        return texts([value for module in modules for key, value in vars(module).items() if key.isupper()])

    def say(self, name):
        """What the rules say of `name`, as the set of all that is true."""
        said = {(i, "asked") for i, is_one in enumerate(self.asked) if is_one(name)}
        said |= {(text, "is") for text in self.texts & {name}} | {(text, "starts") for text in self.texts if name.startswith(text)}
        # No rule looks for a plain word inside a name.
        return said | {(text, "has") for text in self.texts if "::" in text and text in name}

    def settle(self, names, every):
        """Puts into `names` the name of each function of which the rules say the most, and tells where another says more.

        `every` tells the places of each name, as `nm` does."""
        errors, at = [], defaultdict(set)
        for name, places in every.items():
            for addr, kind in places:
                if addr in names and kind in ("T", "t", "W", "w"):
                    at[addr].add(name)
        for addr, many in sorted(at.items()):
            if len(many) > 1:
                said = {name: self.say(name) for name in sorted(many)}
                names[addr] = max(said, key=lambda name: (len(said[name]), name == names[addr]))
                errors += [f"the rules know one function by two names: {names[addr]} and {name}" for name in said if not said[name] <= said[names[addr]]]
        return errors
