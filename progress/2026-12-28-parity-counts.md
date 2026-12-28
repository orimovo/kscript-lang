# Parity totals are counted by a script

`tools/parity_counts.py` recounts the table in [plans/parity](../plans/parity/README.md) and the header of each area file from the rows. Without `--write` it lists what is out of date and exits 1. With `--write` it updates the files, including a merge conflict made only of totals. It stops without writing on any other conflict or on a row with no state. No existing check changed.

Check: `python3 -B tools/check.py`, which runs tools/test_parity_counts.py with the other tool tests. On `main` at 225677a6 the table total was off by one in Works and Partly against its own rows; the script corrected it.
