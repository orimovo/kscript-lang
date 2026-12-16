# KScript site

[main.kscript](main.kscript) generates the homepage, documentation and error page with [native components](_components/home.kscript). The [documentation layout](_components/docs.kscript) builds the navigation, contents and previous and next links. The site uses the optional `kscript/html` and `kscript/io` libraries. The [builder](../tools/docs_site.py) converts Markdown into chapter bodies and a search index, runs the locked KScript program in a temporary directory, checks the resulting links and stages a static web root. The host needs no runtime.

## Build and preview

Use Python 3.10 or newer and the repository's Rust toolchain. From the repository root, prepare an isolated copy of the same upstream libraries as [the workflow](../.github/workflows/docs.yml). Skip the clone and checkout if you already have a matching checkout and set `KSCRIPT_LIBRARIES` to its `libraries` directory. The default is a sibling `../kscript-libraries/libraries`.

```sh
git clone https://github.com/orimovo/kscript-libraries.git target/docs-libraries
git -C target/docs-libraries checkout --detach a410017039ec88333342e49b5c612d029a4a858c
export KSCRIPT_LIBRARIES="$PWD/target/docs-libraries/libraries"
cargo build --locked --features host --bin kscript
python3 -m venv target/docs-venv
. target/docs-venv/bin/activate
python -m pip install --require-hashes --only-binary=:all: -r site/requirements.txt
python -B tools/docs_site.py
python -B tools/test_docs_site.py
python -m http.server 8000 --bind 127.0.0.1 --directory target/site
```

Open [the home page](http://127.0.0.1:8000/) and [the documentation](http://127.0.0.1:8000/docs/). To use a prebuilt host-enabled CLI instead of the Cargo build, set `KSCRIPT_CLI` to its absolute path. Builds and previews work offline after preparing the dependencies. The browser loads the local search index on demand. The current language is English.

## Change the content

Update the introduction in [the README](../README.md) or a chapter under [docs](../docs/guide.md). Keep the README's separator after the repository badges. Every new chapter gets a route, navigation link and search entries. Add it to the README as well. The builder resolves relative Markdown links, rejects missing fragments and escapes raw HTML. Keep formatting, page structure and interactivity in the site components and browser assets.

After editing a KScript component or intentionally updating the library pin, run `python -B tools/docs_site.py --refresh-lock` and review [the graph lock](kscript.lock). Normal builds refuse changed source and adapter bytes. Only chapter input and static output directories are granted to the program. The search index, scripts and stylesheets are served from the same origin as each page.

The design uses the original KScript site's artwork, compiled styles, fonts, browser interactions and documentation layout from [6b94f615](https://github.com/orimovo/kscript/tree/6b94f61531e3e1a9a5a8638a9534600756ecf137/site), adapted to native components and static delivery. See the [source licence](assets/LICENSE.txt) and the licences for [Nunito Sans](assets/fonts/OFL-NunitoSans.txt) and [JetBrains Mono](assets/fonts/OFL-JetBrainsMono.txt). Current homepage charts use the [Linux comparison](../docs/performance-2026-12-16.md#http).

## Package and host

The [documentation workflow](../.github/workflows/docs.yml) checks pull requests and merge groups. Only a push to main can upload the `kscript-site-<commit>` artifact. It contains the static web root. There is no deployment job.

For a release, check out its verified tag and run `python -B tools/docs_site.py --version X.Y.Z` with the numeric version. The result also includes an independent copy under `target/site/docs/X.Y.Z/`. Archive that subtree with its assets and search index. A normal rebuild replaces the local staging directory. Keep previously published archives on separate storage.

Before changing kscript.orimovo.co.uk, test on a staging host with the artifact mounted at the web root.

1. Serve directory indexes and return `404.html` with HTTP 404 for unknown paths. Set the proper MIME types for HTML, JavaScript, CSS, fonts, images and JSON. Retain security headers and revalidate current files when switching revisions.
2. Serve the latest pages at `/docs/` and preserve each archived `/docs/X.Y.Z/` when replacing the current build.
3. Verify the home page, `/docs/`, `/docs/guide/`, a deep section link, search, downloads and an archived version. Keep the previous web root and routing configuration together for rollback.
