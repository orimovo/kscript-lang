# Catalogue package worker balance

In Windows runs 52491206286, 52495610049 and 52496044228 the default
worker spent 216, 184 and 186 seconds in scripts. The interfaces and
documents workers each spent at most 84 seconds. Move static files to
interfaces and HTTP answers and file I/O to documents on the existing
package matrix. Keep each script intact, including its original arguments,
and keep new scripts on default.

Run python3 -B tools/test_ecosystem.py to check worker assignments and
matrix coverage. The new regression failed before the move and passed
afterwards. Compare hosted Windows, macOS and Linux times separately.
