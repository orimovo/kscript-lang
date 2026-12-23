# 23 December · `kscript deploy` can build, push and upload (unreleased, `host` builds; security-sensitive)

A provider can plan several commands: build an image, push it, upload files, then tell the server ([rules](../docs/packages.md#plans-with-several-steps)). `--exec` is given once for each program. New markers `${part:}`, `${temp:}` and `${digest:}`. The production CLI is unchanged: it has no `deploy`.

The site has [two targets](../site/README.md#package-and-host), staging and production, and a `deploy` job in `docs.yml` that stays off until `DOCS_DEPLOY` is set. ⚠️ A push no longer cancels a running documentation workflow of an earlier push, as that one can be deploying.

| | |
| --- | --- |
| Pair | kscript-libraries `feat/deploy-container-sites`: `kscript/server` 0.3.0, `kscript/docker` 0.4.0, `kscript/run` 0.5.0. Plans with steps need the compiler release after 0.13.0 |
| Order | This change, a release, the libraries, then the pin in `catalogue.json`. Until the pin moves the job stops with a clear error and one test in `test_site_deploy.py` skips |
| Checks | `cargo test --locked --all-features --test deploy_steps`, `cargo test --locked --all-features --bin kscript command_env`, `python3 -B tools/test_site_deploy.py`. The site image and the receiver also ran on local Docker with throwaway names |
| Not run | A real server, a registry push, Windows, and the workflow job itself |
| Left | Native release files in `/v/`: which version is `latest` is an open decision. A failing build shows only its exit code |
