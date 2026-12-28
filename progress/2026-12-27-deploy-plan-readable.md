# `deploy --plan` can be reviewed at a terminal

Parity row 15-042. At a terminal each step is numbered and its input is laid out over several lines; pipes and `--json` are unchanged. The CLI prints plans, so this cannot be a library.

Check: the unit test `a_plan_is_numbered_and_its_input_is_laid_out`. Not checked by hand on macOS or Windows.
