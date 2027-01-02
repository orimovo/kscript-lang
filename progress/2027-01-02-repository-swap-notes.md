# Notes for the repository swap

The C# repository, `orimovo/kscript`, is to be renamed `kscript-csharp` and archived, and this one is to take its name. The owner decided that this comes after the 1:1 proof. Nothing has been renamed or tried. These notes are by reading, and GitHub's own redirect rules are taken from its documentation.

## What a redirect does not cover

| Where | What happens | Repair |
| --- | --- | --- |
| `.github/workflows/docs.yml`, three conditions on `github.repository` | The site deployment is skipped without a failure | Compare `github.repository_id`, which a rename keeps. Safe before |
| `.github/workflows/reference.yml`, `tools/site_releases.py`, `site/_components/releases.kscript`, links to `blob/master` | They mean the C# repository and would reach this one | `kscript-csharp`, on the day |
| Installed C#: its updater, `lib add`, locked libraries, the `$schema` of new projects, the install line | `orimovo/kscript` is its own address and default library repository | A last C# release that names `kscript-csharp`, before the archive |
| kscript-libraries: a `source:` string in the language-cost action, and `tools/publisher_key.sh` | They name this repository where nothing is redirected or a value is written | On the day |

## What rests on the redirect

The install scripts, `src/update.sh`, `src/releases.rs`, `src/make/deploy.rs`, the site's scripts and tools, and `tests/installer/smoke.py`, which tells the two repositories apart by `kscript-lang/`. Every installed release from 0.2.0 asks for `orimovo/kscript-lang`. **Nobody may ever create a repository of that name again, a fork included.** Whether `raw.githubusercontent.com` redirects decides whether these releases can still update, and only a trial on throw-away repositories can say. The trial also has to fetch by a `source:` string like the language-cost one, which is taken to have no redirect until tried. An old release that cannot update today for a reason of its own is listed as broken before the swap.

## Safe before the swap

- `github.repository_id` in `docs.yml`.
- The repository's name in one place for the installers and tools.

## On the day

1. Stop the merge queue and releases.
2. Rename the C# repository to `kscript-csharp`.
3. Rename this one to `kscript`.
4. Change what names either one, here, in kscript-libraries and in the places that use KScript.
5. Check a fresh install, an update from an old release, one CI run and the site.
6. Archive the C# repository.

Back: rename both back. The archive comes last, so that it never has to be undone.

The library signing key, its tags and package addresses are in kscript-libraries and name neither repository. No release here carries a signature or an attestation bound to one.
