"""Quick entry point for the offline test suite.

Kept for backwards compatibility (the README has always advertised
`python _functest.py`): it delegates to the runner in `tests/`.

    python _functest.py                 # offline checks
    python _functest.py --quiet         # only failures + summary
    python _functest.py tests.test_codec  # one module
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from tests.run_all import main  # noqa: E402

if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
