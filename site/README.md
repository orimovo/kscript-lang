# KScript site

[main.kscript](main.kscript) generates the homepage, the [download](_components/download.kscript), [releases](_components/releases.kscript) and [benchmarks](_components/benchmarks-page.kscript) pages and the error page with native components that share one [layout](_components/layout.kscript). The documentation is `kscript docs --export` from the [kscript/docs library](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-docs), configured by [docs.json](docs.json). The [builder](../tools/docs_site.py) runs both, adds the shared styles and fonts, checks every link and stages a static web root. The host needs no runtime and the builder needs no Python packages.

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

[docs.json](docs.json) lists the options `kscript docs --config` accepts. The builder adds the stylesheets (the original `docs-base.css`, then `docs-theme.css` and `native.css`), favicon and fonts from [assets](assets) to each documentation tree. After editing a KScript component or intentionally updating the library pin, run `python -B tools/docs_site.py --refresh-lock` and review [the graph lock](kscript.lock). Normal builds refuse changed source and adapter bytes.

The design uses the original KScript site's artwork, compiled styles, fonts and browser interactions from [6b94f615](https://github.com/orimovo/kscript/tree/6b94f61531e3e1a9a5a8638a9534600756ecf137/site), adapted to native components and static delivery. See the [source licence](assets/LICENSE.txt) and the licences for [Nunito Sans](assets/fonts/OFL-NunitoSans.txt) and [JetBrains Mono](assets/fonts/OFL-JetBrainsMono.txt). Current homepage charts use the [Linux comparison](../docs/performance.md#http).

## Homepage examples

Every example on the homepage is a file in [examples](examples), and the page shows the text of that file. Change the file and the page changes. [window.kscript](_components/window.kscript) reads and shows it, and [highlight.kscript](_components/highlight.kscript) colours it.

| Section | Files |
| --- | --- |
| Hero | `hello.kscript` |
| Scripts, data, web, desktop | `big-files.kscript`, `stars.kscript`, `todos.kscript`, `counter.kscript` |
| Components | The looks of `recipe-card.kscript`, and the last block of `page.kscript`, `window.kscript` and `print.kscript` |
| Tools | `greeting.test.kscript` |
| Linked, not shown | `todos-page.kscript`, the small server for `todos.kscript` |

[test_site_samples.py](../tools/test_site_samples.py) checks and runs all of them, and [test_docs_site.py](../tools/test_docs_site.py) checks that the page shows them.

```sh
KSCRIPT="$PWD/target/debug/kscript" python3 -B tools/test_site_samples.py
```

## Installers

The build copies [install.sh](../install.sh) and [install.ps1](../install.ps1) unchanged to `/install.sh` and `/install.ps1`, served as `text/plain`. They are as new as the deployed site: production changes on a release tag.

## Releases and downloads

The releases and download pages show what GitHub lists for the repository. [site_releases.py](../tools/site_releases.py) turns the release list (`--fetch` uses the `gh` CLI, `--input` a saved file) into plain files: `releases.txt`, `files-X.Y.Z.txt` and `notes-X.Y.Z.md`. It checks each tag, file name and note, and builds download links itself from the tag and name. `tools/docs_site.py --releases DIR` hands the folder to `main.kscript`, which renders the notes with `kscript/markdown` (at most 8,000 characters each). The build also writes the `latest` field of `/docs/versions.json` from the native releases. The C# version's releases ([orimovo/kscript](https://github.com/orimovo/kscript/releases)) are listed below them as earlier releases, so they never decide the latest one, and their notes are not translated. `/assets/releases.json` lists both, newest first. If that repository cannot be listed, the build goes on without them. Without `--releases` both pages still build and say that no release is listed. The documentation workflow fetches the list on every build.

### Files for editors

FlowIDE installs KScript from `/v/`. [site_versions.py](../tools/site_versions.py) downloads `SHA256SUMS` and `kscript-ide.vsix` of each release that has the extension, checks one against the other and fails the build on a mismatch. A release needs all six developer archives.

| Address | Answer |
| --- | --- |
| `/v/index.json` | `latest` is the newest native version. `versions` also lists the C# ones, so a FlowIDE from before native stays on C#. A newer FlowIDE leaves out versions above `latest` |
| `/v/X.Y.Z/`, `/v/latest/` | `SHA256SUMS`, `kscript-ide.vsix` and `languages/`. `kscript-vscode.vsix` here is the last C# one, for a FlowIDE from before native |
| `/v/X.Y.Z/kscript-OS-CPU-dev.zip` and the other programs | Redirect to the GitHub release. `/v/latest/` has no programs |
| `/v/` for C# | The server's own files, unchanged |

To take back a bad release, delete the GitHub release, keep its tag, and build again: the site drops the version and `latest` moves back. Deleting only the extension is not enough, because FlowIDE asks GitHub when the site does not answer. A copy FlowIDE already keeps stays usable offline. While no native release has the extension, the server's own index answers.

## Relation to `kscript docs`

The site and the developer CLI render the same chapters and reference with the same library, so the site is `kscript docs --export` plus the homepage. The [parity inventory](../docs/docs-parity.md) lists what differs from the old Python builder and from the C# docs site. The old builder's Markdown pipeline and its `requirements.txt` are gone.

## Translations

A release tag also runs the `translate` job of the [documentation workflow](../.github/workflows/docs.yml). [docs_pieces.py](../tools/docs_pieces.py) lists the text of the built pages, [docs_translate.py](../tools/docs_translate.py) fills in what has no translation with a pinned small OpenAI model, and `docs_pieces.py apply` writes `docs/<lang>/` with English wherever a piece is missing. Translations are `locales/<lang>/<group>.json`, keyed by the SHA-256 of the language, kind and English text, so they are reused and never paid for twice. Commit reviewed translations to `site/locales` to seed or override them. Without `OPENAI_API_KEY` the pages stay English and the job lists what is missing. `apply` adds the original site's header language menu (`details.lang-menu`, styled by `docs-theme.css`, names and labels from the original `lib/i18n.kscript` and `locales/*.json`) to every page, with links relative to the page, and writes the English pages with the menu to the output root (`--english`). A language is offered, with a tree and a menu entry, only when at least half of its pieces are translated (`--min-coverage`); the rest are listed as not offered. The external [docs-menu.js](assets/docs-menu.js) (the CSP allows `script-src 'self'`, no inline script) closes the menu on an outside click or Escape and saves the choice in the shared `orimovo_lang` cookie, as the original `site.js` did. A release tag's `deploy` job sends the trees with the site, if it is on.

## Compare with the old site

`node tools/site_diff.mjs` checks two running sites side by side: the status of each route, then a full-page screenshot of each at 1280 and 390 pixels wide, compared pixel by pixel (`--threshold`, default 2% of pixels), and, with `--old-root` and `--new-root`, the routes only one built folder has (information only, since the docs structure differs by decision; `--strict-routes` fails on them). It needs Node 20 and a Chromium headless shell in `CHROME` (Playwright's cache has one) and writes `report.md`, `report.json`, `routes.json` and the old, new and diff images, never to either site. Build the old site from a `git archive` copy, not the checkout: its build writes inside the repository.

```sh
node tools/site_diff.mjs --old http://localhost:8801 --new http://127.0.0.1:8802 \
  --routes /,/download,/releases,/benchmarks --out target/site-diff
node tools/site_diff.mjs --old http://127.0.0.1:8803 --new http://127.0.0.1:8802/docs --routes /,/guide/,/reference/ \
  --old-root OLD_DOCS_EXPORT --new-root target/site/docs --out target/docs-diff
```

## Package and host

The [documentation workflow](../.github/workflows/docs.yml) builds pull requests and merge groups without uploading. A push to main, and a release tag `vX.Y.Z`, uploads a `kscript-docs-<ref>` artifact holding the static web root. A tag also stages an independent copy under `docs/X.Y.Z/`. The newest artifacts of main and of a release supply `docs/versions.json`, so the version picker lists every earlier release. The `deploy` job is off until the owner sets it up.

| `DOCS_DEPLOY` | A push to main | A release tag |
| --- | --- | --- |
| unset | nothing | nothing |
| `staging` | staging | nothing |
| `true` | staging | production, with the translations of that release |

[deploy/environments.kscript](deploy/environments.kscript) names the two targets, and [nginx/nginx.conf](nginx/nginx.conf) goes into the image with the pages. [site_deploy.py](../tools/site_deploy.py) stages both with the built site and `kscript/server` from the pinned catalogue. After a change to the targets, or a new `kscript/server`, run `python3 -B tools/site_deploy.py --refresh-lock` with `KSCRIPT_CLI` and `KSCRIPT_CATALOG` set, and review the lock.

The native files under [`/v/`](#files-for-editors) are in the image. [site_deploy.py](../tools/site_deploy.py) stops when `/v/index.json` names a version without its files, or `/v/latest/` is another one. For production (`--native`) it also stops when there is no native index. The server keeps `v` (the C# release files) and `docs` (older versions) beside the deployment. nginx serves them read-only, and a deployment never writes them. The production target takes over from the C# site in the same folder: its two containers are stopped and kept under the name `NAME-before-kscript`, and start again if the first release fails.

What the owner sets up once for each target:

1. The receiver and a policy from [kscript/server](https://github.com/orimovo/kscript-libraries/blob/main/providers/kscript-server/README.md), and a key tied to that policy.
2. A read-only registry login on the server, in `/etc/kscript/docker`. The workflow's own token can push, so it is never sent there.
3. A GitHub environment, `staging` or `production`, with the secrets `DEPLOY_HOST`, `DEPLOY_SSH_KEY` and `DEPLOY_KNOWN_HOSTS`. ⚠️ Limit `staging` to the branch `main`. Limit `production` to tags `v*`, with a required reviewer and a ruleset on who may create such a tag. Without these limits anyone who can push a branch can write a workflow that reads the secrets.
4. A route from the edge proxy to the container on port 8080.

[nginx/nginx.conf](nginx/nginx.conf) serves it, as `/etc/nginx/conf.d/default.conf`: the web root at `/usr/share/nginx/html`, the server's `v/` and `docs/` folders at `/srv/files`. It keeps the original site's addresses: `/latest`, `/healthz`, the language redirects, and the C# docs addresses, which go to the native page on the same subject. [test_site_nginx.py](../tools/test_site_nginx.py) runs them under a real nginx; the documentation workflow requires it.

Before changing kscript.orimovo.co.uk, test on a staging host with the artifact mounted at the web root.

1. Serve directory indexes and return `404.html` with HTTP 404 for unknown paths. Set the proper MIME types for HTML, JavaScript, CSS, fonts, images and JSON. Retain security headers and revalidate current files when switching revisions.
2. Serve the latest pages at `/docs/` and preserve each archived `/docs/X.Y.Z/` when replacing the current build. Archived copies keep their own `versions.json`, so older releases list only the versions that existed then.
3. Verify the home page, `/docs/`, `/docs/guide/`, a deep section link, search, downloads and an archived version. Keep the previous web root and routing configuration together for rollback.

## Translating the site's pages

The home, download, releases, benchmarks and 404 pages are translated by the same release step as the docs (`tools/docs_pieces.py pieces|apply --site target/site`). Pieces are keyed like the docs' (group `site-<page>`), stored in `site/locales/<lang>/`, and written to `target/i18n/site/<lang>/` with the language menu, `/<lang>/` links and `hreflang` links for the offered languages.

| Where the words come from | How |
| --- | --- |
| The original site's `locales/*.json` | `python3 -B tools/site_locale_import.py --old-locales OLD/site/locales --site target/site --output site/locales` stores each translation where the English is unchanged (reviewed, in git), also for the words inside a link or a tab |
| Everything else | The release step's OpenAI translation, with the same checks and cost cap as the docs |

A language with under half its pieces translated is not offered.
