"""
Tiny dependency-free test harness.

No pytest: the project must be testable on a bare Windows box with just the
runtime requirements installed (`pip install -r requirements.txt`).

Usage inside a test module:

    def run(h):
        h.section("codec")
        h.eq("packet is 64 bytes", len(pkt), 64)
        h.check("firmware accepts click", codec.firmware_accepts(pkt, 119))
"""

import math
import traceback


class Harness:
    def __init__(self, verbose=True):
        self.verbose = verbose
        self.passed = 0
        self.failures = []          # (name, detail)
        self.skips = []             # (name, why)
        self._section = ""

    # --- structure -----------------------------------------------------------
    def section(self, title):
        self._section = title
        if self.verbose:
            print(f"\n--- {title} ---")

    def _label(self, name):
        return f"{self._section}: {name}" if self._section else name

    # --- assertions ----------------------------------------------------------
    def check(self, name, cond, detail=""):
        label = self._label(name)
        if cond:
            self.passed += 1
            if self.verbose:
                print(f"  ok   {name}")
            return True
        self.failures.append((label, detail or "condition is false"))
        print(f"  FAIL {name}" + (f" -- {detail}" if detail else ""))
        return False

    def eq(self, name, got, want, detail=""):
        return self.check(name, got == want,
                          f"got {got!r}, want {want!r}"
                          + (f" ({detail})" if detail else ""))

    def ne(self, name, a, b):
        return self.check(name, a != b, f"both are {a!r}")

    def near(self, name, got, want, tol):
        ok = got is not None and abs(got - want) <= tol
        return self.check(name, ok, f"got {got!r}, want {want!r} +/-{tol}")

    def between(self, name, got, lo, hi):
        ok = got is not None and lo <= got <= hi
        return self.check(name, ok, f"got {got!r}, want in [{lo}, {hi}]")

    def truthy(self, name, got):
        return self.check(name, bool(got), f"got {got!r}")

    def falsy(self, name, got):
        return self.check(name, not got, f"got {got!r}")

    def raises(self, name, exc, fn, *a, **kw):
        try:
            fn(*a, **kw)
        except exc as e:
            self.passed += 1
            if self.verbose:
                print(f"  ok   {name} (raised {type(e).__name__})")
            return True
        except Exception as e:            # wrong exception type
            self.failures.append((self._label(name),
                                  f"raised {type(e).__name__}: {e}, "
                                  f"expected {exc.__name__}"))
            print(f"  FAIL {name} -- raised {type(e).__name__}, "
                  f"expected {exc.__name__}")
            return False
        self.failures.append((self._label(name), f"did not raise {exc.__name__}"))
        print(f"  FAIL {name} -- did not raise {exc.__name__}")
        return False

    def no_raise(self, name, fn, *a, **kw):
        try:
            result = fn(*a, **kw)
        except Exception as e:
            self.failures.append((self._label(name),
                                  f"raised {type(e).__name__}: {e}\n"
                                  + traceback.format_exc()))
            print(f"  FAIL {name} -- raised {type(e).__name__}: {e}")
            return None
        self.passed += 1
        if self.verbose:
            print(f"  ok   {name}")
        return result

    def skip(self, name, why):
        self.skips.append((self._label(name), why))
        print(f"  skip {name} ({why})")

    # --- result --------------------------------------------------------------
    def report(self):
        total = self.passed + len(self.failures)
        print("\n" + "=" * 68)
        print(f"passed {self.passed}/{total}   failed {len(self.failures)}   "
              f"skipped {len(self.skips)}")
        if self.skips:
            print("\nskipped:")
            for name, why in self.skips:
                print(f"  - {name}: {why}")
        if self.failures:
            print("\nFAILURES:")
            for name, detail in self.failures:
                print(f"  - {name}: {detail}")
            print("\nRESULT: FAILED")
            return 1
        print("\nRESULT: OK")
        return 0


def approx(a, b, tol=1e-6):
    return a is not None and b is not None and math.isclose(a, b, abs_tol=tol)
