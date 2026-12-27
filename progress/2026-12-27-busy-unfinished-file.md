# A write beside a delete of its folder

On Windows, a write of `name/new` while another call deleted `name` could report `KS_CLEANUP` although nothing was left behind, and `two_calls_at_once_end_like_one_after_the_other` failed once on main. Removing the unfinished file now looks again while Windows calls it busy, for at most a second, and then keeps the write's own answer. A file that stays in its folder is still `KS_CLEANUP`. One whose folder is moved meanwhile goes along, as before.

The cause was read from the code and was not reproduced. The new Windows test holds the file open without delete sharing. Checked on Linux: the `disk::` tests, Clippy and `python3 -B tools/check.py`. The Windows test runs in CI only.
