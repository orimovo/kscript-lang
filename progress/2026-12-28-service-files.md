# Give a local service project files and another start program

Parity row 15-198. A service that is set up by a file, such as nginx or
Prometheus, needed an image of its own.

`kscript run` now takes `files` (a path in the container and a text file of the
project) and `entrypoint` for a service. Each file is copied into the private
folder of the run and mounted read-only. Hidden names, links, paths outside the
project and large files are refused before anything starts, and the plan shows
for each service which file goes where and the words of its `entrypoint`.

`tests/managed_run.rs` covers the copy, its mode, the start words and each
refusal. The `service(files:, entrypoint:)` arguments of `kscript/run` come in
kscript-libraries. Until a catalogue has them, no released library sends either
field. Deployments to other places do not take them. Not run against a real
Docker.
