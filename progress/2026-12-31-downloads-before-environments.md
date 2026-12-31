# Commands of a project with environments download what is missing

In 0.24.0-rc.1, `build`, `run`, `serve` and `env` of a project with environments
stopped on a computer with an empty store. Reading the environments loads
libraries, and that happened before the command was allowed to download.
`worker` and `schedule` never were: they start before that place.

- The download permission is now set before anything reads the project.
  `--offline`, `KSCRIPT_NO_DOWNLOADS`, `--locked` and the list of commands that
  may download are unchanged.
- The command libraries of a project are fetched together, so one line says how
  many, and one error names all that are missing.
- Without `/usr/bin/curl`, the help of `KS_CATALOG` names curl.

Regression: the last part of `tools/fresh_install.py` runs each command on such a
project with nothing held, against stand-in releases. It needs a setup built with
the publisher's key; the Fresh install workflow and the full run have one.

The Docker server recipe also needs curl in its build stage. That is a change in
kscript-libraries and is not part of this one.
