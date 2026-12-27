# The release cut reads literal pins only

The 0.18.0 dry run stopped with `install.sh needs exactly one catalogue pin`: `--rc` copies the candidate pin with `pinned_tag=$candidate_tag`, which the pattern also matched. It now takes literal values only. A new test cuts a final release and a candidate from the repository's own files, where the earlier tests used a fixture without those lines.

Checked on Linux: `python3 -B -m unittest discover -s tools -p test_cut_release.py`, which fails without the change, and `python3 -B tools/check.py`.
