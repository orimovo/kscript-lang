# `lib add` writes the form that the project uses

`lib add` always wrote a folder into `libraries/`.

- A `kscript/` library becomes a line without `path`, from the store and without the network, unless the project keeps one in a folder. The same for what it brings along.
- What the store lacks is `KS_LIBRARY_MISSING`, naming `kscript update` and `kscript lib get`. It never falls back to a folder.
- `lib remove`, `lib why` and a bundle's new members now see lines without `path`.
- `lib update` calls a folder that is gone and that no published version brings back `absent`, not `current`.
- A build without the publisher's key, or a catalogue that lists no versions, writes folders as before.

Checks: `lib_add_writes_the_form_of_the_project_from_the_store`; the Fresh install workflow adds two libraries with the network cut.

`make app --api`, `--fullstack`, `--desktop` and `make auth` write the same form.

Not done: `make app --web` and `--issues` copy a reviewed project with its manifest, and `--issues` its lock, from kscript-libraries. They still write folders.

The steps of the `server.recipe` image, by hand on 31 December, without a container: a copy of a new `make app --fullstack` project without its cache, `kscript` alone, an empty home and store. `build main.kscript --env prod --locked` fetched the lists and 18 libraries and wrote the program. Not tried: the image itself, and the download of a released `kscript` in it.
