# Welcome page

```sh
kscript check web.kscript --locked
kscript test
kscript run web.kscript --serve --read data --listen 127.0.0.1:8080 --locked
```

Open [the welcome page](http://127.0.0.1:8080/) in a browser. Change `data/name.txt` and refresh. The server reads that file on each page request. Keep only public data in this directory.

The HTML components in `_components/` escape names. The test in `home.test.kscript` checks that markup stays text. To check the other routes from a second terminal, run

```sh
curl -I http://127.0.0.1:8080/health
curl -d hello http://127.0.0.1:8080/echo
```

Stop with Ctrl+C. After reviewing edits to imports or imported files, run `kscript lock web.kscript`. Commit the project-local packages, source, manifest and lock together.
