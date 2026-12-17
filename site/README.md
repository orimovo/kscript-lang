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

The [documentation workflow](../.github/workflows/docs.yml) builds pull requests and merge groups without uploading. A push to main, and a release tag `vX.Y.Z`, uploads a `kscript-docs-<ref>` artifact holding the static web root. A tag also stages an independent copy under `docs/X.Y.Z/`. The artifact of the latest push supplies `docs/versions.json`, so the version picker lists every earlier release. The `image` job builds and tests the nginx image on a push. It pushes nothing and holds no secret.

Before changing kscript.orimovo.co.uk, test on a staging host with the artifact mounted at the web root.

1. Serve directory indexes and return `404.html` with HTTP 404 for unknown paths. Set the proper MIME types for HTML, JavaScript, CSS, fonts, images and JSON. Retain security headers and revalidate current files when switching revisions.
2. Serve the latest pages at `/docs/` and preserve each archived `/docs/X.Y.Z/` when replacing the current build. Archived copies keep their own `versions.json`, so older releases list only the versions that existed then.
3. Verify the home page, `/docs/`, `/docs/guide/`, a deep section link, search, downloads and an archived version. Keep the previous web root and routing configuration together for rollback.

## Deploy

The site ships as one read-only nginx image: the verified web root, the frozen `/docs/X.Y.Z/` sets and `404.html`. It is deployed with `kscript deploy ENV` and the [kscript/server](https://github.com/orimovo/kscript-libraries/tree/main/providers/kscript-server) provider, like any other KScript site. The destination is the environment config, so there are no variables, no GitHub environments and no secrets in this repository or its workflow. [deploy/examples](deploy/examples) holds `staging` and `production` with `.invalid` placeholders. Your real files are untracked (`.gitignore` keeps `site/deploy/` empty except `examples/`).

```sh
# once, with a developer CLI that has the catalogue
cd site/deploy && mkdir environments
cp examples/staging.kscript environments/        # then replace every value
kscript lib add kscript/server
kscript deploy --env staging --plan              # review: no variables, one executable (ssh)
kscript deploy --lock

# each release: build and push the image yourself, then put its digest in the file
kscript deploy --env staging --exec "$(command -v ssh)"
python3 -B ../../tools/docs_smoke.py --base https://YOUR-STAGING-DOMAIN --build "$(git rev-parse HEAD)"
# production: same with environments/production.kscript and its own key
```

| What | Where | Committed |
| --- | --- | --- |
| Host, user, folder, image digest | `site/deploy/environments/ENV.kscript` | no |
| SSH identity and known hosts | `/etc/kscript/ssh/ENV/` on the machine that deploys | no, never inline |
| Registry push login | your own `docker login` | no |
| Registry pull login, approved digests, receiver policy | on the host (`/etc/kscript/docker`, `/etc/kscript/server.json`) | no |

A malformed host, user, folder or digest, or a missing file, fails before any connection (a `Deployment` diagnostic or no target). A placeholder that is well formed, such as the all-zero example digest, plans but is refused by the receiver, which approves digests by hand. `--plan` never contacts the host. The command lock covers your environment files, so review it before `--exec`.

Flow:

1. `site` builds the web root, restores earlier releases from their archives and, on a tag, packs `kscript-docs-X.Y.Z.tar.gz`.
2. `release-archive` attaches that archive to the release. An existing asset is never replaced. `versions.json` records its SHA-256, and a later build fails if the digest differs.
3. `image` builds the image from that web root and smoke tests it read-only as UID 65532. It is not pushed.
4. You push and deploy as above. Approve each new digest on the receiver first.

Run the pieces locally with `python3 -B tools/docs_smoke.py --base http://127.0.0.1:8080`, `python3 -B tools/test_docs_pack.py` and `python3 -B tools/test_docs_environments.py`.
