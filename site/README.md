# KScript site

[main.kscript](main.kscript) generates the homepage and error page with [native components](_components/home.kscript). The documentation is `kscript docs --export` from the [kscript/docs library](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-docs), configured by [docs.json](docs.json). The [builder](../tools/docs_site.py) runs both, adds the shared styles and fonts, checks every link and stages a static web root. The host needs no runtime and the builder needs no Python packages.

## Build and preview

Use Python 3.10 or newer and the repository's Rust toolchain. The documentation needs a catalogue that contains `kscript/docs`. Fetch the one `catalogue.json` pins, or point `KSCRIPT_CATALOG` at a local catalogue file.

```sh
python3 -B tools/catalogue.py fetch --output target
export KSCRIPT_CATALOG="$PWD/target/kscript-libraries-v1.json"
cargo build --locked --features docs --bin kscript
python3 -B tools/docs_site.py
python3 -B tools/test_docs_site.py
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/site
```

Open [the home page](http://127.0.0.1:8000/) and [the documentation](http://127.0.0.1:8000/docs/). To use a prebuilt CLI instead of the Cargo build, set `KSCRIPT_CLI` to its absolute path. Builds and previews work offline once the catalogue is local. The browser loads the local search index on demand. The current language is English.

## Change the content

Update the introduction in [the README](../README.md) or a chapter under [docs](../docs/guide.md). A new chapter also needs a line in `CHAPTERS` in [docs_guide.rs](../src/docs_guide.rs), and the [drift test](../tests/docs_drift.rs) fails until it has one. Generated pages (libraries, built-ins, commands, errors, settings) need no edit: they come from the code. The renderer escapes raw HTML, rejects unsafe links and turns relative Markdown links into page links.

[docs.json](docs.json) lists the options `kscript docs --config` accepts. The builder adds the stylesheets, favicon and fonts from [assets](assets) to each documentation tree. After editing a KScript component or intentionally updating the library pin, run `python -B tools/docs_site.py --refresh-lock` and review [the graph lock](kscript.lock). Normal builds refuse changed source and adapter bytes.

The design uses the original KScript site's artwork, compiled styles, fonts and browser interactions from [6b94f615](https://github.com/orimovo/kscript/tree/6b94f61531e3e1a9a5a8638a9534600756ecf137/site), adapted to native components and static delivery. See the [source licence](assets/LICENSE.txt) and the licences for [Nunito Sans](assets/fonts/OFL-NunitoSans.txt) and [JetBrains Mono](assets/fonts/OFL-JetBrainsMono.txt). Current homepage charts use the [Linux comparison](../docs/performance-2026-12-16.md#http).

## Relation to `kscript docs`

The site and the developer CLI render the same chapters and reference with the same library, so the site is `kscript docs --export` plus the homepage. The [parity inventory](../docs/docs-parity.md) lists what differs from the old Python builder and from the C# docs site. The old builder's Markdown pipeline and its `requirements.txt` are gone.

## Package and host

The [documentation workflow](../.github/workflows/docs.yml) builds pull requests and merge groups without uploading. A push to main, and a release tag `vX.Y.Z`, uploads a `kscript-docs-<ref>` artifact holding the static web root. A tag also stages an independent copy under `docs/X.Y.Z/`. The artifact of the latest push supplies `docs/versions.json`, so the version picker lists every earlier release. The deploy job is off unless the repository variable `DOCS_DEPLOY` is `true`, and it has no target, credentials or host until a reviewed change adds them.

Before changing kscript.orimovo.co.uk, test on a staging host with the artifact mounted at the web root.

1. Serve directory indexes and return `404.html` with HTTP 404 for unknown paths. Set the proper MIME types for HTML, JavaScript, CSS, fonts, images and JSON. Retain security headers and revalidate current files when switching revisions.
2. Serve the latest pages at `/docs/` and preserve each archived `/docs/X.Y.Z/` when replacing the current build. Archived copies keep their own `versions.json`, so older releases list only the versions that existed then.
3. Verify the home page, `/docs/`, `/docs/guide/`, a deep section link, search, downloads and an archived version. Keep the previous web root and routing configuration together for rollback.

## Deploy

The site ships as one read-only nginx image: the verified web root, the frozen `/docs/X.Y.Z/` sets and `404.html`. [kscript/docs-site](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-docs-site) plans the deploy over [kscript/server](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-server). [environments.kscript](environments.kscript) holds only `staging` and `production`, which inherits staging with `parent:`. It names no host.

| Variable | Holds | Where it lives |
| --- | --- | --- |
| `KSCRIPT_DOCS_HOST` | Web host DNS name | environment variable `docs-staging`, `docs-production` |
| `KSCRIPT_DOCS_USER` | Non-root SSH account | environment variable |
| `KSCRIPT_DOCS_FOLDER` | Absolute project folder | environment variable |
| `KSCRIPT_DOCS_DOMAIN` | Public domain for the smoke test | environment variable |
| `KSCRIPT_DOCS_REGISTRY`, `KSCRIPT_DOCS_IMAGE` | Where the image lives. Both environments use the same pair | environment variable |
| `KSCRIPT_DOCS_DIGEST` | `sha256:` of the pushed image | set by the workflow |

A missing, empty or invalid variable stops with `KS_DOCS_ENV_MISSING` or `KS_DOCS_ENV_INVALID` before any connection, and there is no default host. Plans, `site/deploy/*.lock` and logs hold the names only.

Destination values print in Actions step headers when they are variables. In a public repository store `KSCRIPT_DOCS_HOST`, `_USER`, `_FOLDER` and `_DOMAIN` as environment secrets instead, which the workflow reads first.

Restrict `docs-staging` and `docs-production` to `main` and protected `v*` tags, add a tag ruleset and disable self-review. A tag run uses the tagged workflow file.

Secrets (GitHub environment secrets): `DOCS_SSH_KEY`, `DOCS_SSH_KNOWN_HOSTS` and, for `docs-staging`, `DOCS_REGISTRY_TOKEN`. Also set the variable `DOCS_REGISTRY_USERNAME` and the repository variable `DOCS_DEPLOY` to `true` to switch the jobs on.

Flow, on a push to main or a release tag:

1. `site` builds the web root, restores earlier releases from their archives and, on a tag, packs `kscript-docs-X.Y.Z.tar.gz`.
2. `release-archive` attaches that archive to the release. An existing asset is never replaced. `versions.json` records its SHA-256, and a later build fails if the digest differs.
3. `docs-staging` builds the image, runs it read-only as UID 65532, smoke tests it, pushes it, deploys it and runs `tools/docs_smoke.py` against the domain.
4. `docs-production` waits for the reviewers of the `docs-production` environment, then deploys the **same digest** and runs the same checks.

Run the pieces locally with `python3 -B tools/docs_deploy.py plan --env staging`, `python3 -B tools/docs_smoke.py --base http://127.0.0.1:8080` and `python3 -B tools/test_docs_deploy.py`. After the catalogue pin moves to a release that contains `kscript/docs-site`, refresh `site/deploy/` with `KSCRIPT_LIBRARIES_ROOT=<kscript-libraries checkout> python3 -B tools/docs_deploy.py refresh` and review the diff.

The receiver on the host approves each image digest exactly (see [kscript/server](https://github.com/orimovo/kscript-libraries/blob/main/providers/kscript-server/README.md)). Approve each new digest there before the deploy, or the receiver refuses it.
