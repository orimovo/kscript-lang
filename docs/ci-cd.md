# CI/CD from the first commit

[Plan](../README.md) · [Roadmap](roadmap.md) · [Performance](performance.md)

Prevent known failures from reaching users and make new failures cheap to diagnose. The existing [CI workflow](https://github.com/orimovo/kscript/blob/master/.github/workflows/ci.yml) provides a reference for affected tests, samples and merge checks. Build a new pipeline for this toolchain. All times below are proposed p95 targets, measured separately from queue delay.

## Active checks

Two Linux workers measure alternating compiler and runtime growth cases.
Each runtime case keeps all three backend comparisons together. Worker zero
also measures deployed applications. Download both growth-0 and growth-1
artifacts for the complete report. Local runs measure all cases by default.

Run `python3 -B tools/conciseness.py --check --report target/conciseness-ci.md` to reproduce the [application length check](status.md#migration-size-check). The quick job fails when any paired native application exceeds 110% of its original source length. Download the `example-comparison` artifact for the two sources and the excess count. Additions to the library inventory and unpaired applications need separate review.

The [workflow](../.github/workflows/ci.yml) runs on main, queue pushes, changes to the queue policy, merge groups and manual requests. Its `ci-ok` job checks the results of the quick checks, the Rust tests on three operating systems and the Ubuntu 24.04 [release budgets](performance.md). The organization ruleset and the shared Mergify queue (`.mergify.yml`) require `ci-ok`. A failed or cancelled job fails it. So does a skipped one, unless the job was left out for the reason that `ci-ok` names. A check on a direct push reports a failure after the push.

Expand [package-x64](../.github/workflows/ci-package-x64.yml) for Linux and Windows builds, installers, growth, attack tests and library compatibility. The library service builds alongside the Linux CLI. Compatibility needs only the developer build and service revision. [package-arm64](../.github/workflows/ci-package-arm64.yml) keeps separate Linux and Windows eligibility. [package-apple-silicon](../.github/workflows/ci-package-macos.yml) starts native checks alongside the cross-builds. [benchmarks](../.github/workflows/ci-benchmarks.yml) includes performance, profiling and soak checks. Each group reports its child results to `ci-ok`. Missing results fail the gate, and library compatibility must report a positive check count. Grouping adds no waiting job.

The [profile job](performance.md#pull-request-profiles) compares compiler and VM instruction counts with the PR base. It runs alongside both Linux performance jobs and feeds the same `ci-ok` result. Its summary shows the functions that account for the largest increases. Download the `instruction-profiles` artifact to inspect either side of a regression.

Linux x64 runs the same budgets in parallel for the GNU host and static production configuration. Use `python3 -B tools/performance.py` and `python3 -B tools/performance.py --target x86_64-unknown-linux-musl` with both Rust targets installed. CI adds `--parallel-builds` to compile the production and allocation-meter binaries in separate target directories at the same time. Both builds must succeed and exit before sampling starts. CI checks that the static production installer and CLI have no dynamic interpreter before publishing. The job reports observed values and ceilings in the Actions summary. One slow sample cannot fail a timing check. A wrong result or an exceeded allocation budget fails the run without a retry. The quick job tests the decision logic with deliberately failing measurements.

The [optional C# workflow](../.github/workflows/reference.yml) preserves the original inventory and selected comparisons for manual use. Required CI verifies the pinned KScript packages and the VM and standalone behaviours. The [installer tests](../tests/installer/smoke.py) run on prebuilt ZIPs with an isolated PATH. They exercise upgrades, rollback, invalid archives and integrity checks.

For deployments use isolated build directories. Select with `kscript lib get --omit=local` in CI when formatting is required. Use `kscript lib get --omit=dev,local,ci` in a separate production staging directory and compile with `--env prod --locked`. Never copy an entire Cargo target directory into a release. A previous build may have left developer executables in it.

### Which run tests what

Push the branch and read its run. The full suite is not needed on your own machine.

| Run | Starts | Covers | Jobs | Runner minutes | Answer after |
| --- | --- | --- | ---: | ---: | ---: |
| [Branch tests](../.github/workflows/branch.yml) | Every push to a branch without an open PR | Repository checks, lint and every Rust test on Linux | 8 | pending | pending |
| Branch tests, some tests | By hand, with names | Only the Linux tests whose name holds one of the words | 2 | 2 | 2 min |
| [PR checks](../.github/workflows/quick.yml) | Each PR update | Repository checks, formatting, Clippy, meter, binary unit tests, CLI, diagnostics and directly matched test modules | 3 | pending | target 3 min |
| Full CI | Queue commit, main, merge group, queue policy PR or manual run | All platforms, packages, budgets and soak. The queue also checks the site and [library tests](#the-library-tests-before-a-merge) | varies | pending | pending |

```sh
gh workflow run branch.yml --ref BRANCH                                    # the quick run
gh workflow run branch.yml --ref BRANCH -f tests="memory:: named_imports::"  # only these tests
gh workflow run ci.yml --ref BRANCH                                        # everything
gh run list --branch BRANCH --limit 5                                      # find the run
gh run watch RUN_ID --exit-status                                          # wait for it
gh run view RUN_ID                                                         # names each failed test
```

| Question | Answer |
| --- | --- |
| What fails | The failed test's name is on the run's page and in `gh run view`. `gh run view RUN_ID --log-failed` has the output |
| An older branch | It needs these workflow files. Merge main into it first |
| Is a commit tested twice | Not on a branch with a PR: the branch run asks for the PR's CI run and stops. The push just before a PR is opened may be tested by both, once per PR |
| A PR that conflicts with main | GitHub starts no CI run for it, so the branch run tests it |
| A new push | Cancels the older run of the same branch and kind |
| Left out | `main`, `mergify/*` and `release/*`. Documents are not left out, because tests read them |
| Before you queue a PR | Review the change and wait for `ci-quick`. Directly matched tests are a preview. The full suite remains mandatory |
| Is a quick run enough to merge | No. Only [ci.yml](../.github/workflows/ci.yml) can report `ci-ok` |
| A job that did not run | The full gate refuses an unexpected skip. The library tests must report how many passed |
| Manual verification | Run full CI on the branch to investigate ahead of the queue. The queue tests its own candidate |

`ci.yml` and `branch.yml` run the same steps from [tests.yml](../.github/workflows/tests.yml), so a new check goes there once.

### Documents only

A documentation or site PR gets an early site build. Every queue candidate gets the full platform checks and the site build, including tests that read documents. Only the existing trusted main or release paths can deploy.

The queue candidate's site is built once, by the `site` job of `ci.yml`, which `ci-ok` requires. [docs.yml](../.github/workflows/docs.yml) skips its own build on the queue's draft PR.

### The library tests before a merge

A change to the language can break every library while all tests here pass. The `libraries` job of `ci.yml` runs the libraries' own tests against the change, on Linux. It fails only for what the change breaks. The libraries themselves are released when they pass with the [latest main](#decision-libraries-are-tested-with-kscript-lang-main).

| Question | Answer |
| --- | --- |
| Which tests | [test_packages.sh](https://github.com/orimovo/kscript-libraries/blob/main/tools/test_packages.sh) and [test_services.sh](https://github.com/orimovo/kscript-libraries/blob/main/tools/test_services.sh) on kscript-libraries main, so a test they gain runs here too. [ecosystem.py](../tools/ecosystem.py) goes on after a failure and names each broken package |
| In which jobs | The libraries choose four parts, `packages`, `deaths`, `queues` and `rest`. On Linux these use four, three, six and seven runners respectively. Service lanes prepare Redis separately and report time to the first check. Named lanes take the scripts listed in [ecosystem.py](../tools/ecosystem.py). The default lane runs everything else, including new tests. Redis checks stay with their launcher. Each service job starts private stores. The state lane takes the project matrix and the projects lane takes the remaining project cases. Both lanes and the generator lane each run four local slots that pull named cases from the script’s own `--list`, preserving the original database arguments. The worker death test runs as a whole to keep its aggregate assertions. Windows and macOS each run the complete package list in standalone compatibility runs. |
| What a job says | Each test as it starts, and again with its time as it ends, then the ten slowest. A test above 2 minutes is a warning in the run. A job that stops at its limit has the name of the test that ran |
| A test that fails now and then | It runs once more. If it passes then, the run shows a warning and passes. After three failures in one job nothing else in it is repeated |
| For which changes | Every queue commit and manual full CI run. Outside these runs, any that can reach a library, including `src/`, the build files and `examples/`. Not documents, tests, tools or the site. The list is in [ci_platforms.py](../tools/ci_platforms.py), and a path it does not know runs them |
| What it builds | Queue jobs take the CLI from `package-linux-dev` as soon as it is ready. Linux attack workers prepare while the minimal and developer CLIs build. The static installer and Windows builds run in parallel and remain required. Standalone compatibility builds one Linux CLI alongside the service. All jobs use the same revision of libraries main. All sixteen service jobs share one binary from this run. Preflight binds the isolated service to its file paths, modes and bytes and Rust 1.95.0. Workspaces, local dependencies, symlinks, custom build scripts and Cargo configuration fall back to the full libraries revision. The tests still use the selected main revision. The six soak checks use a separate release CLI with the fast musl target. The pinned toolchain, build commands and lockfile are part of the source fingerprint. Both producers still publish attempt-specific artifacts to their consumers. Each job verifies the service revision belongs to libraries main before running code. A partial retry uses the original build attempt |
| What it costs | Allow 40 minutes for a queue job and 60 minutes for a standalone job, including a second run after a failure. The pull request that changes these jobs has their measured times |
| A branch without a PR | `gh workflow run branch.yml -R orimovo/kscript-libraries -f compiler=BRANCH` |
| A change that the libraries must follow | Change the libraries first, so that they work with both compilers, then merge here |
| When the libraries are broken with compiler main | A job with a failure builds the commit without the change and runs its part again with it, on a clean copy of the libraries. What fails there the same way is a warning, not a failure: a script by its first code, its exit status and its last lines of output, without paths, times and long numbers, and a test case by its name and code. A script that says something else the second time, such as for a network fault, is not excused. A list that ends early is never excused. ⚠️ A script that is red on main hides any new fault in it until it is repaired. The nightly runs of [compatibility.yml](../.github/workflows/compatibility.yml) stay red, and each opens or updates an issue for the compiler's owner |

### Line coverage

[coverage.yml](../.github/workflows/coverage.yml) measures which lines the Rust tests run, every Monday and by hand with `gh workflow run coverage.yml --ref BRANCH`. It takes about 30 runner minutes. Its summary lists the files below 85% and every refusal that no test reached. It gates nothing: of 38 deliberate mistakes only 5 failed a test, and most of the others were in lines that did run.

### What the merge queue tests

A reviewer sets `ready-to-land` or comments `@mergifyio queue`. One exception (27 December): the compatibility job's catalogue raise queues itself, when `github-actions[bot]` opened it from a `fix/raise-catalogue-` branch and it changes only `catalogue.json`. Nobody reads the new library code first; `ci-quick`, `ci-ok` and the `do-not-merge` label still apply. The local [configuration](../.mergify.yml) overrides the shared default queue rule by name. The GitHub Actions check `ci-quick` controls entry. The queue creates one candidate at a time and requires GitHub Actions `ci-ok` on that candidate before merging. The full workflow listens to the push under `mergify/merge-queue/`, including when the queue creates no draft PR. A PR changing the policy itself runs both stages because Mergify reads the rules already on main.

[Preflight](../.github/workflows/prebuild.yml) compiles separate host and default test archives for Linux, macOS and Windows on each same-repository source PR head targeting main, including drafts. Skip Preflight on the reserved `mergify/merge-queue/` prefix. The queue push still runs full CI, including Intel verification. It looks up the original PR head, the second parent of the queue commit. The Windows and macOS parallel suites can also restore their own archives. The site job reuses the debug CLI with its level-one wrapper, then runs all site tests and regenerates the site. The instruction profiler builds the base and candidate concurrently and waits for both. A new push cancels the previous build. These builds have read-only access and never gate a merge. Count them separately when measuring total runner minutes.

PR jobs read Cargo dependencies from the corresponding main job. The pinned rust-cache action includes the writer's job ID in its default key, so readers with a different ID use `shared-key` with the writer's full prefix. Cargo validates those dependencies and compiles the PR sources. This cache never decides whether a finished binary is suitable for reuse.

The Mergify queue and manual branch runs can reuse a successful PR build for the current head. Scurry checks the source tree, provenance, archive digest, runner image and [build key](../tools/archive_key.py). Archives exclude `progress`, `site` and three top-level project notes, `PROGRESS.md`, `SCRATCHPAD.md` and `SUGGESTIONS.md`. The current checkout still runs the document checks. The native profile, soak and site CLI binaries also exclude `tests` because those Cargo builds do not compile tests. The archive always includes tests and fixtures. Keep guides and README files in the key because several Rust tests embed them. On a miss the producer compiles locally. On main, Scurry requires a successful same-repository Preflight completed before the merge. The PR head, GitHub test merge and actual merge must match on all build inputs, including workflows, tooling, catalogue pins and every new top-level path. Only GitHub-hosted test jobs may consume those artifacts. Release candidates build independently. All tests, including offline checks, still run on the candidate.

On a single-parent push to main, Scurry can reuse a successful Preflight build only if the PR head, tested merge and pushed commit have identical trees. The parent must match the previous main and the PR base. Ambiguous PRs, changed inputs and missing evidence cause a local build. Every test still runs.

When Mergify closes an unmerged queue draft, Scurry checks the live draft and run again before cancelling the original CI push for its exact branch and commit. Reopened drafts, replacements, reruns and merged drafts are left alone. A state change between the final read and GitHub accepting cancellation remains possible.

Preflight groups its 25 runner jobs by target. The Linux and Windows x64 groups include their [test archives](../.github/workflows/prebuild-archive.yml) alongside the [native profiles](../.github/workflows/prebuild-package.yml). Linux x64 also builds the static CLI, library service, soak compiler and site CLI. Linux and Windows ARM64 each build the minimal and developer profiles. Apple Silicon groups its native archives with both Linux cross-builds. Intel macOS retains the separate `package-intel` workflow. Grouping adds no runner or dependency between jobs.

Standalone compatibility looks for the last successful scheduled or manual run on main. Each producer checks its exact input fingerprint, the hosted job's upload receipt, run attempt, main ancestry, artifact digest and executable list. The CLI includes the checkout tree, runner image, architecture and Rust toolchain. The isolated service includes the staged service, workflow and build tools, Cargo configuration and pinned Rust version. A miss builds locally. The current run publishes its own artifacts for the workers in either case. The pinned release check never requests reuse.

Standalone compatibility runs the main, plain and database fixtures in parallel. Each fixture compares the build, native and VM targets in one job. The main job also checks compiler authority, and the database job builds and runs the seed application. Every job is required.

Standalone compatibility tests build their own release-mode host with 64 codegen units, optimisation level 1 and LTO off. These settings apply only to the test CLI. The embedded image keeps its own profile, native tests still use rustc -O, and packaging and release jobs keep their existing settings.

The [CI build commands](../tools/ci_profile.py) use Debian 12 on Linux, with ThinLTO for the Linux and Windows x64 developer CLI. Linux x64 CI uses four codegen units and size optimisation (z) to fit the developer setup and its catalogue under the 32 MiB download limit. Read-only Intel macOS and Windows ARM64 developer package checks use the release profile with optimisation level 1, LTO off and 64 codegen units. They check functionality, not optimised performance or size. Apple Silicon keeps 16 codegen units and LTO off. Linux ARM64 uses the full developer optimisation on the PR, main and release candidates. Apple Silicon workers cross-compile Intel PR and CI profiles in parallel with the x86_64-apple-darwin target. The Preflight key includes that target and the Xcode and SDK versions. A native Intel worker packages and executes the smaller production profile as soon as it is ready, then waits for the developer profile from the same attempt. Partial retries rebuild any missing profile locally. Intel releases still build natively. The queue verifies the catalogue again, repackages the binaries and runs the existing installer, preview and compatibility checks. Intel macOS and Windows ARM64 each run both profile checks on the PR and again on the queue or manual branch run. Two Linux Preflight jobs cross-compile the Apple Silicon profiles with the pinned Zig linker. Both suites run natively on macOS.

When a PR merges before Preflight succeeds, main builds locally. On Linux and Windows ARM64, production and developer jobs start together. Each first tries its own verified profile. On a miss the job restores its profile's Cargo dependencies, builds and packages the CLI, and can refresh those dependencies on a push to main. Both Windows packages must succeed. On Linux the developer job uses Scurry to wait for the production installer from the same run, then installs and exercises both on Debian 12. A failed or missing producer fails CI.

Manual full CI on main can reuse its own Linux and Windows x64 minimal and developer executables. Only GitHub-hosted manual runs on main without a release candidate may read or populate this cache. A hit requires the exact commit, build command, flags, toolchain, platform and runner image. The worker checks the receipt and SHA-256 digest and installs only the expected executables. A miss builds locally. Every run still fetches the pinned catalogue, packages the binaries and checks the installers and applications. Only local builds are saved, after their required artifacts are uploaded. This cache never supplies releases.

Linux ARM64 Preflight can reuse the developer binaries from a successful push to main. After both archives pass installation on Debian 12, that job stores the three developer executables for two days. The PR checks the workflow, run attempt, hosted producer and upload receipt, SHA-256 and exact executable list. The key covers the toolchain, image, flags and Git tree outside progress notes, the same three project notes and site translations. A miss runs the full build. The PR saves its usual Scurry artifact either way. Release candidates always build their own binaries.

Package workers start after platform selection. They prepare dependencies before waiting for exact artifacts from the same workflow run. The installer can package developer tools while the production archive is being prepared. Each OS waits only for its own binaries. On retries Scurry requires the matching producer jobs to have succeeded. All producers and consumers remain required by `ci-ok`.

Each transfer carries only the expected executables for its profile. A failed lookup, mismatched setting or malformed bundle falls back to a local build. No release job consumes PR binaries. Separate candidate builds retain their release optimisations and signed release builds still require the publisher key.

On ordinary pushes to main, all ten Windows host workers prepare while the archive producer checks Preflight. On other events and for release candidates, they wait off-runner for the producer to finish and try the download directly. Filtered runs and failed transfers retain their local test path. Other frontend workers start alongside their archive producers. Workers prepare the toolchain, catalogue, checkout layout and any meter tests before waiting for their own archive. Each archive belongs to one run attempt. Partial reruns try a direct download for the current attempt and rebuild locally when necessary. The default suite uses eleven Linux workers, sixteen macOS workers and sixteen Windows workers in full CI. Unfiltered branch runs still use three on Linux. The [partitioner](../tools/host_shards.py) uses [three-run averages](../tools/default_times.tsv) to balance the current list of tests and reserves time for the second worker's meter checks and the last worker's examples and formatter checks. For unbatched Linux, macOS and Windows runs the planner applies [push timings](../tools/default_push_times.tsv) to account for the cost of compiling native programs separately. The same planner handles a local rebuild. Each worker checks that JUnit records every assigned case exactly once. Within each weighted shard, the next free nextest slot takes a long case first. Project rules for exclusive tests take precedence. Workers never skip their own tests based on another runner’s progress.

Manual CI and the release candidate use separate concurrency groups even when both are dispatched on main. Starting either leaves the other running.

Workers waiting for host or default test archives and x64, Apple Silicon or Intel packages check again after 10 and 20 seconds when the artifact is still missing. Scurry then checks every 30 seconds, except for Linux Scurry host workers which check every 45 seconds to limit GitHub API traffic on cold builds. These checks only affect how soon the workers see a published artifact. All provenance, layout and inventory checks still apply.

Full and unfiltered branch jobs build a nextest archive per platform and feature set. When building locally, main refreshes each platform’s Cargo cache from one archive producer. Windows uses the host suite. On pushes and manual dispatches to main without a separate candidate, GitHub-hosted Windows producers also cache locally compiled host and default nextest archives for the exact revision, image, toolchain, settings and layout. They never promote Preflight bundles. Linux and macOS use the default suite because Scurry normally bypasses the host dependency cache. Preflight and the archive producers [select the same pinned compiler](../tools/archive_toolchain.sh) before restoring dependencies. Windows lint selects the same compiler with Clippy and rustfmt before restoring dependencies. The Cargo cache key includes the RUSTUP_TOOLCHAIN environment variable even when rustc reports the same version. The Linux and macOS host producers use [Scurry](../.config/scurry.yml). Eight Linux workers prepare the same checkout during compilation. On a main merge that matches the PR archive inputs, ten macOS host workers prepare early. Otherwise they start after the host archive job. The sixteen macOS default workers always follow their own archive job. This keeps the default workers from occupying the Macs their producer needs. When archives are disabled, the skipped producer still allows local builds. The same Linux verifier checks all ten macOS host receipts in both cases. It saves only their timings to the macOS history cache. All macOS tests still execute on macOS. The active nextest inventory must match the successful worker reports exactly. The archive key includes the actual revision, paths, Rust version, catalogue, lockfile and configuration. History carries durations across commits and never replaces test execution. Batched macOS jobs use their own timing history so that grouped compilation costs do not change placement on ordinary pushes. Rerun the entire workflow to start a new Scurry attempt. The other consumers check revision, toolchain and paths and fall back to local builds for missing or incompatible archives. Full CI reuses the same archives for the offline catalogue checks on two Linux workers and one macOS worker. The first Linux worker also checks starter upgrades.

⚠️ A merge by hand with admin rights skips the queue and `ci-ok`. Of the last 66 merged PRs, 62 match their tested tree and four were merged by hand: #298, #299 and #300 before their CI run ended, and #305 behind main.

⚠️ Do not add Mergify [scopes](https://docs.mergify.com/configuration/scopes) while this rule is in place. With scopes Mergify may merge a PR that is behind main without a new run.

### Test run time

CI runs tests with [cargo-nextest](https://nexte.st), installed by [tools/nextest.py](../tools/nextest.py) at a pinned version and SHA-256, so test binaries run in parallel. [.config/nextest.toml](../.config/nextest.toml) runs timing-sensitive tests alone.

The shared host test archive builds only the `kscript` CLI at Rust optimisation level 1, with debug assertions and overflow checks enabled. The Windows test CLI skips local ThinLTO to reduce compile time. [The compiler wrapper](../tools/host_test_rustc.rs) passes all other targets through unchanged. This does not change release or default builds.

In the unoptimised Windows default archive, the large-value, field-rule, tagged-enum and struct-union tests link their native probes once per test. Each original script still runs on the VM. Each probe runs as a separate process with the same flags, and a control checks that loading the executable fits the budget. Linux and macOS, local runs without `KSCRIPT_TEST_BATCH_PROBES`, main and optimised runs keep the individual builds for these tests. In the macOS and Windows host archives, the in-place update cases group only their explicit `--native` builds and keep each `--fast` build separate.

The scheduler budget test runs its three backends concurrently while they wait for input. Each has its own process and pipes. The CPU-bound loops run serially and all backends finish before the next case changes the project.

In each host shard the two documentation checks share one site export. The first process locks the job's temporary directory and publishes the site by renaming it after a successful export. Either test can run alone. The quickstart and library descriptions run alongside the export. Without `KSCRIPT_TEST_DOCS_DIR` each check creates and removes its own site.

`KSCRIPT_TEST_NO_OPT=1` makes a debug build of `kscript` compile native programs without `rustc -O`. A release build ignores it. CI sets it for every run, release candidates included. [Catalogue compatibility](../.github/workflows/compatibility.yml) runs optimised tests every Sunday. A manual dispatch leaves them out unless you clear `catalogue_only`.

On Linux, Windows and macOS, `optimised-native` builds separate default and host nextest archives once. Scurry assigns each active test in the archive to one of twelve default or eight host workers. It starts with [measured estimates](../tools/optimised_times.tsv) from [attempt 1](https://github.com/orimovo/kscript-lang/actions/runs/52326998624/attempts/1), then uses the median of up to five verified timings per test, OS and suite. Producers can restore the frontend dependency cache. Scurry caches only timing data across runs. `native-verify` compares all successful JUnit results to the discovered inventory before saving new timings. Rerun the whole workflow after the one-day artifacts expire.

CI fails on a compiler or Clippy warning. Each platform runs formatting and all-feature Clippy. Three existing Linux workers share eight partial feature checks. The signed catalogue worker runs its test first, then checks the empty feature set even if the test failed. The two other workers check the fast-build combinations and the remaining tool features. Each failure blocks CI. `KSCRIPT_TEST_DENY_WARNINGS` makes a debug build of `kscript` compile native programs with `rustc -D warnings`, so the tests stop at one. A release build ignores it.

⚠️ A fault that appears only in an optimised native program can reach a release if it lands after the last weekly run. That job does not block a release. Before a cut that changes native code generation, dispatch Catalogue compatibility on `main` with `catalogue_only` unchecked and check `native-verify`. A failed run that includes these tests has [its own issue](../.github/workflows/compatibility-publish.yml), which only a passing run that includes them closes. A weeknight pass does not.

In [release.yml](../.github/workflows/release.yml), `package` runs alongside the candidate CI after the compatibility gate. `publish` needs packaging, compatibility and candidate CI to succeed. A failed candidate can leave workflow artifacts, never a tag or release.

### Library catalogue

| Run | Catalogue | Command |
| --- | --- | --- |
| PR and main CI, offline | Stand-in packages each test builds for itself with [`Catalogue` and `stand_in`](../tests/support/builder.rs) | The catalogue tests with `KSCRIPT_CATALOG` unset. With a release named, the same tests run against it, which is how the compatibility job compares the stand-ins with the real libraries |
| PR and main CI, full | The release in [catalogue.json](../catalogue.json) | `python3 -B tools/catalogue.py fetch --output target`, then `cargo nextest run` with `KSCRIPT_REQUIRE_RELEASED_CATALOGUE=1` |
| [Compatibility](../.github/workflows/compatibility.yml), nightly, on demand and before a release | Pinned, newest `catalog/*` and libraries main | Read-only, so the release can call it. [Its results workflow](../.github/workflows/compatibility-publish.yml) opens or updates one issue on failure (a second one for runs with the optimised native tests) and opens a PR that raises `catalogue.json` to the release it tested. [New library catalogue](../.github/workflows/catalogue-watch.yml) looks every 15 minutes for a release newer than the pin and starts this run without the optimised tests. GitHub sends the results workflow no event for a run that the workflow token started, so the watch dispatches it for that run once it has ended. The raise also locks `site/` again, in a job that may only read |
| [Ecosystem](../.github/workflows/compatibility.yml) (`ecosystem` job), nightly (all three OSes) and [before a merge](#the-library-tests-before-a-merge) | This compiler and kscript-libraries main | Runs the libraries' own test lists to the end ([tools/ecosystem.py](../tools/ecosystem.py)), writes a table of broken packages with the failing check and first diagnostic code to the step summary, uploads `ecosystem.json` and fails the job |

Mark a test that runs real library code with `support::needs_released_catalogue!()`. Never pin a kscript-libraries commit or action. `tools/check.py` refuses one.

#### catalog/750.1 was raised by hand

One approved exception (25 December) to raising the tag through the compatibility job's pull request. The job stayed red, so it opened none.

| | |
| --- | --- |
| Evidence | The [attack application](../tests/attacks/app/data.kscript) passed its address to `kscript/auth`. 724.2 requires that argument and 750.1 refuses it (`KS_TYPE`). The application without it is refused by 724.2 (`KS_MANIFEST`, `KS_MISSING`) |
| Rule | Raise the tag through the compatibility job's pull request |
| Tried | No single application fits both catalogues. Skipping the sign-in attacks was not an option |
| Smallest change | One branch with the pin and the new application, each in its own commit |
| Compatibility | A tree from before this change cannot run its attacks against 750.1 |
| Regression test | `tests/attacks/attacks.py` with `--service`: the address comes from `http.origin`, and reading a session, signing in and changing something refuse other addresses |

Planned, not built: the job opens its pull request also when it is red, held from merging, so the repair goes on that branch.

### Decision: libraries are tested with kscript-lang main

**Agreed (29 December).** The user decided that the libraries are always tested with the latest kscript-lang main. It replaces the decision of 25 December that they are released when they pass with the newest KScript release ([record](https://github.com/orimovo/kscript-libraries/blob/main/progress/2026-12-25-independent-release.md)).

| Before | Now |
| --- | --- |
| The newest release decides a library change | Main decides it. The newest release is [only reported on](https://github.com/orimovo/kscript-libraries#tested-with-kscript-main) |
| `needs-newer-kscript.txt` lets main decide until the next release | Gone |
| A catalogue does not say what it was tested with | It records the full commit as `testedCompiler` |

**What a released KScript gets.** It keeps the catalogue that its own release names. A newer catalogue can hold libraries that need main. Setup refuses the whole catalogue (`KS_CATALOG_INCOMPATIBLE`) if its `http`, `io`, `net`, `process`, `redis` or `service` adapter is not one that the release has reviewed. Other libraries that need main fail when an application is checked or locked. The next release ends that.

**Security.** Main is unreleased code. The digest table and the digest checks before signing are unchanged. A job that builds or runs the compiler gets no signing key and no write token.

## Translate the docs

`python3 -B tools/docs_translate.py --pieces FILE --locales site/locales` fills in the docs translations that are missing, in the release job after the docs are generated and before `docs/<version>` is published. It reads the pieces the docs build found, keys each by the SHA-256 of its language, kind and English text (the key the existing `locales/<lang>/<group>.json` files use), and sends only the pieces with no translation, each English text once.

| Control | Rule |
| --- | --- |
| Model | One pinned constant, `gpt-6-luna` (OpenAI's cheapest current text model on 17 December 2026). No fallback to a larger model |
| Cost | OpenAI Batch API (half price), many pieces per request, an identical system prompt on every request for prompt caching, reasoning off, `store: false` |
| Dry run | The plan (counts, estimated tokens and dollars) is printed first. Over `--max-items` or `--max-usd` it stops with a `cap` diagnostic before anything is sent. `--dry-run` stops after the plan |
| Retries | A rejected or missing piece is resubmitted once, in one later batch, and never again. Rerunning waits for a batch already paid for and never resubmits an exhausted piece |
| Validation | Placeholders (tags and code) must match the source exactly. Empty, echoed English, the wrong script or an extra tag is rejected and never written. Accepted pieces are written atomically to `locales/<lang>/<group>.json` |
| No key | Without `OPENAI_API_KEY` it prints the missing counts (`--report FILE` lists every key), exits 0 and the pages fall back to English |
| Where it runs | Only from the release workflow on a release or tag push to main, never on `pull_request`, `pull_request_target` or fork code, with a minimal `permissions:` block. The org-level `OPENAI_API_KEY` is not visible to forks; without it the step skips cleanly |
| Output safety | Every `<` must be a placeholder, numbered tags must nest as in the source, `text` pieces refuse quotes, backslashes, control characters and script URLs, and output over 4x the source plus 200 characters is refused. Redirects and environment proxies are off, so the key goes only to `api.openai.com`. Uploaded batch files are deleted after reading |
| Privacy | Only docs text, with markup and code replaced by placeholders, is sent. The key goes only to `api.openai.com` and is never printed. Counts only in logs. Model output is data and goes only to the locale JSON |

Failed keys: a piece the model answers badly on both tries goes in `<locales>/denylist.json` (for this model and prompt only) and is never paid for again until the model or the prompt changes. Run `python3 -B tools/docs_pieces.py pieces DOCS --output pieces.json` first to list the pieces, and `docs_pieces.py apply DOCS --locales DIR --langs fr,de --output OUT` afterwards to write `OUT/<lang>/` with English where a piece has no translation, plus a report of the missing keys.

In `docs.yml` the `translate` job runs only for a release tag `vX.Y.Z` on this repository whose commit is on main or is exactly main plus its version bump ([checked](../tools/require_released_commit.sh)), never for a pull request, merge group, fork or branch push, with `contents: read` and `actions: read` only. `OPENAI_API_KEY` is given to one step. The job downloads the site job's artifact, restores the earlier translations (`site/locales` in the repository, then the `kscript-docs-locales` artifact of the latest trusted release run, which carries any unfinished batch, and the next run reads that batch before it sends anything. A run is trusted only if it is a push or dispatch of `docs.yml` in this repository on a `vX.Y.Z` branch name that is also a tag at that very commit, and the commit is on main), translates what is missing, and uploads `kscript-docs-locales` and `kscript-docs-i18n-<tag>` (the English docs with a language menu, plus `<lang>/` for each language that is at least half translated, for `docs/` and `docs/X.Y.Z/`). The step summary lists the missing counts per language and warns for each. It deploys nothing.

The `deploy` job sends the built site to [its environments](../site/README.md#package-and-host) with `kscript deploy`. It is off unless the repository variable `DOCS_DEPLOY` is `staging` or `true`. Staging takes a push to main. Production takes a release tag that passed the check above, pushed or dispatched. Each runs in its GitHub environment, `staging` or `production`. The host, key and known hosts are secrets of that environment and reach one step. `python3 -B tools/test_site_deploy.py` checks that the job grants exactly what the locked plan asks for.

`python3 -B tools/test_docs_translate.py` and `tools/test_docs_pieces.py` cover the plan, dedupe, the cap, partial results, retries and validation with a fake provider. The real API is never called in tests.

## Cut a release

1. Open [Actions → Cut release](https://github.com/orimovo/kscript-lang/actions/workflows/cut-release.yml) and select **Run workflow** on `main`. Choose `patch`, `minor`, `major` or a higher version without the `v` prefix. Explicit versions can end in `-alpha.1`, `-beta.2` or `-rc.3`. A patch after `0.2.0-rc.3` selects `0.2.0`.
2. Leave **dry-run** checked first. Review the commit, proposed version and five-file diff in the run summary. This read-only job checks both Cargo manifests, both lock entries, the installer pins and tag availability. It skips packaging and publication.
3. To publish, run again from the same `main` with the explicit reviewed version and clear **dry-run**. The workflow stages a temporary branch, runs the full compiler CI suite on that commit and builds both profiles on Linux, macOS and Windows for x64 and ARM64. All six runners must pass installation checks.

The [publisher](../tools/publish_release.sh) reconstructs the version change from the original commit, checks the candidate tree, reserves a fresh tag and checks 31 asset digests (24 programs, the six [runtimes of packaged apps](desktop.md#build-for-other-systems) and the editor extension) plus `SHA256SUMS` before opening the GitHub prerelease. All releases remain previews, including versions without a suffix. After downloading and checking every file, it opens a pull request into `main` from the tested commit's `release/kscript-*` branch. It never writes to `main`, which takes changes only through a pull request.

GitHub starts no workflow for a tag that a workflow made, so the last job of **Cut release** starts [docs.yml](../.github/workflows/docs.yml) on the new tag. It is the only release job with `actions: write`. If the release job fails after publishing, or you ran `release.yml` by hand, start it yourself: `gh workflow run docs.yml --ref vX.Y.Z`. A version with a suffix, such as `-rc.1`, has no documentation set.

Finish the release by hand. Merge the pull request with the `gh pr merge` command in its description, which refuses a head other than the tested commit. Use a merge commit (not squash or rebase, so the tag stays in history). Until then the installer and `kscript update` stay on the previous release, and [the next cut is refused](../tools/require_merged_releases.sh) while any `v*` tag is missing from `main`. The repository setting **Allow GitHub Actions to create and approve pull requests** must be on. GitHub may not start pull request checks for a pull request opened by a workflow; the same commit has already passed CI in the release run.

If the run fails with **Release pull request not opened**, the release is already published. Do not cut it again: push a `release/` branch at the named commit and open the pull request yourself. For a recovery PR, run `gh workflow run ci.yml --ref release/BRANCH` with the exact release branch and wait for `ci-ok` before the manual merge commit. Keep this branch out of the squash queue. If the release branch was moved, treat it as tampering. If the run fails after publishing but before that step (the download or checksum checks), verify the published assets first.

Keep `main` unchanged during a live cut. If it moves, inspect the two commits in the run summary, the temporary branch and the release state. Before tag creation, choose **Run workflow** on current `main` for a fresh cut. **Re-run jobs** keeps the old commit. If a tag already exists, keep it intact. Inspect any draft or public assets and choose a higher unused version for a replacement. A change to `main` during publication can leave a verified preview available by tag while the installer stays on its previous version. The separate [Prebuilt KScript workflow](../.github/workflows/release.yml) only packages the current version on `main` with successful push CI and an unused tag.

[install.sh](../install.sh) and [install.ps1](../install.ps1) name two kinds of release, and [cut_release.py](../tools/cut_release.py) writes both. Never edit them by hand.

| Line | Names | A candidate release | A final release |
| --- | --- | --- | --- |
| `version=` | The newest final release. The only line that older updaters read, so it never names a candidate | Leaves it | Sets it |
| `candidate=` (install.sh), `$candidate` (install.ps1, the newest only) | One candidate for each number without a final release | Adds or replaces its number's line | Removes its own and older lines |
| `pinned_tag=`, `pinned_sha256=` | The library catalogue of the final release | Leaves them | Sets them |
| `candidate_tag=`, `candidate_sha256=` | The library catalogue that `--rc` installs | Sets them | Leaves them |

Use Python 3.11 or newer for the local release checks. Run `python3 -B tools/cut_release.py --version=patch` to print a proposal, and `python3 -B -m unittest discover -s tools -p 'test_*release.py'` for the planner and Linux publication tests. The tests use temporary repositories and a simulated GitHub CLI.

## Library and executable boundaries

The [installer smoke suite](../tests/installer/smoke.py) builds a locked full-stack server twice with an empty PATH. The second build has `kscript/graph` installed but unused. CI compares the file lengths and checks the SHA-256 digests on Linux and Windows. macOS re-signs each executable. The suite checks for complete library sources in executables and for editor and SQLite markers in the server and production CLI. These checks supplement the feature and archive checks. They cannot detect every possible dependency.

For reviews, measure the production CLI, developer CLI, standalone program and any selected service provider separately. Check what the default Cargo graph links and what the process actually loads. Keep package-specific protocols, authentication policy, HTML and scheduler behaviour outside the core. Record the size delta, peak resident memory and repeated workload results before accepting changes to a host primitive.

## First engineering change

Before accepting a compiler feature, add a pinned toolchain, committed dependency lock, one local check runner, CI workflows and an always-required aggregate result for the exact candidate revision. Start with Markdown links, fenced JSON, schema fixtures and a trivial positive and negative language case as soon as parsing exists. Add each gate with its subsystem. Unimplemented features have explicit roadmap entries and cannot be advertised as verified.

| Trigger | Parallel work | Target and decision |
| --- | --- | --- |
| Save or local quick check | Incremental parse, affected type checks, formatter and nearest fixtures | Under 2 seconds warm for editor diagnostics and 10 seconds for focused checks |
| Every PR including drafts | Validate changes, formatting, docs, lock, secrets, manifest, workflow syntax and schema drift | First useful failure within 60 seconds on warm runners |
| PR code changes | Compile once per target and profile, run affected unit, negative, integration, editor, package and short fuzz cases in parallel | Required feedback within 5 minutes warm, 10 minutes cold |
| Merge queue | Rebuild the actual merge result, run full deterministic suite, backend parity and OS smoke tests | Required within 15 minutes warm, block promotion on failure. The job limit is 25 minutes because cold Windows runs take about 15 |
| Nightly and toolchain changes | Long fuzzing, sanitizers, concurrency stress, all platform combinations, clean offline rebuilds, benchmark and migration suites | Report within 60 minutes initially, assign failures and block affected releases |
| Release candidate | Full matrix on candidate, signed builds, clean installs, upgrade and rollback, provenance, policy and performance checks | Every supported target must pass before promotion |

## Pipeline mechanics

- Implement a single versioned runner with `quick`, `affected`, `full` and `release` modes. Print exact local replay commands. For the Rust prototype include formatting, lint with warnings denied, locked workspace tests and documentation examples. Keep GitHub Actions wrappers thin.
- Start cheap independent jobs immediately. Cancel stale PR revisions and work dependent on a failed build. Continue independent diagnostic jobs. Never cancel an in-progress publication. Group failures by root cause.
- Select tests by changed module and reverse dependencies. Grammar, type registry, shared runtime, compiler flags, lockfile, workflow, test selector or unknown paths trigger broader coverage. Missing base or stale graph runs full checks. Docs-only changes still validate examples, references and generated contracts.
- Cache by OS, architecture, toolchain, profile, feature flags and lock digest. Bind build artifacts to the exact inputs of each build. Never promote untrusted PR caches into privileged jobs. Shard by recorded duration and run periodic cold builds to detect hidden inputs.
- CI and docs restore `Swatinem/rust-cache`, and only pushes to main save it, so PR and merge-queue runs never write a cache. Every step sets `cache-bin: 'false'`: otherwise a saving job deletes `rustc` and `cargo` from the Cargo `bin` that jobs on one runner machine share (`tools/check.py` enforces it). Compatibility pushes to main share one concurrency group, so only the newest pending run starts.
- Hosted macOS workers in `tests.yml` can share raw downloads under the runner's temporary directory. The key covers the architecture, catalogue pin and download scripts. Only default shard 1 on a push to main can save, after both downloads pass verification. Candidate checkouts bypass this cache. Every reader checks the nextest archive digest before extraction and fetches fresh publisher checksums for the catalogue, editor, index and signature. Missing assets fall back to HTTPS. Invalid bytes fail the job. This cache never supplies services, unpinned tags or release builds.
- Closing or merging a PR cancels its queued and running runs ([cancel-closed.yml](../.github/workflows/cancel-closed.yml)). A new push cancels older CI and docs runs of the same PR or of main. Compatibility and release runs are never cancelled in progress.
- The released-catalogue host suite uses eight Linux workers, ten Windows shards and ten macOS workers. Linux also runs two offline catalogue partitions in full CI or three on branches. One macOS worker runs the complete offline catalogue selection in full CI. The default suite uses 16 shards on Windows, 16 on macOS, 11 on Linux and three on Linux branches. The other workspace crates still run on default shard 2, examples and formatter tests on the last shard. Lint and parallel-execution tests run separately on every platform. Linux retains the starter upgrade and signed catalogue tests. Main preserves the individual native compilations. All packaging, installation, growth and attack jobs remain required.
- `package-attacks` and `package-macos` run the [attack suite](../tests/attacks/attacks.py): hostile traffic over loopback against an application made with `kscript build` and started from a folder with only that file and `public/`, and the same cases on `kscript serve`. Apple Silicon runs the two targets concurrently on one runner. They have separate application directories and loopback ports. The final report still compares each case across targets. Windows runs the build and VM cases on separate workers in `package-windows-attacks`. Both workers check the minimal CLI and report their own results. Linux runs the build, static and VM targets independently alongside both native entry points. `package-install` runs the samples of the home page with the packaged CLI. The compatibility `ecosystem` job adds SQL and sign-in cases with the real provider. Every case also checks that the same process still serves. The one that waits half a minute for the host to end a stopped client runs beside the others, on a server of its own. A case marked `known` may fail for the reason it names, and says so when it passes. The top of that file has the command to run it locally.
- `soak` runs [soak.py](../tools/soak.py): one application built with `--native`, `--fast` and as a static file, each started alone in a container of 28 MB (the smallest that works), the last two also in 128 MB, and the VM in 128 MB. Each must first refuse a budget of its container's whole limit. Every round sends it more than it holds (recursion, captured values, lists, bytes and others at 80 MB each), 96 slow clients and ordinary requests beside them. It fails when the system ends the process, when memory at rest keeps growing, when an ordinary request fails or takes over 10 s, or when small requests still take over 1 s once a round is over. A shared runner may hold up one or two of those in a quarter of the rounds. CI builds the compiler once and runs each of the six on a runner of its own (`--only KIND:MB`, one matrix leg each). Locally: `python3 -B tools/soak.py check KSCRIPT`, on Linux with Docker.
- Linux builds the Apple Silicon release binaries (`macos-binaries`) with the pinned Zig linker from [macos_cross.py](../tools/macos_cross.py), in CI and releases alike. Both profiles build in parallel. CI uses the faster developer link settings while release candidates keep full optimisation. Both `package-macos` jobs download the same production and developer executables. One Mac checks the preview, packages, installation, guide and uninstall while another runs the attack suite. Intel macOS releases still build natively.
- `frontend` and the `package` jobs run on [runner-warden](https://github.com/orimovo/runner-warden) when the repository variable for that OS is set: `WARDEN_LINUX` (`home-ci-linux`), `WARDEN_WINDOWS`, `WARDEN_MACOS`. Unset, they use GitHub's runners. Fork PRs, merge groups and queue candidates always use GitHub-hosted machines. Before setting a variable, the org runner group must allow public repositories and runner-warden must serve this repo (`setup --allow-public`), or jobs queue with no runner. `performance` and `profile` stay on `ubuntu-24.04`, since their budgets are measured there.
- A queued change, a push to main, a release candidate and a manual full run use Linux, Windows and macOS.
- Generate a machine-readable expected check list before execution. A final job always compares required jobs, collected test counts, shard IDs and candidate digest. Missing, cancelled, stale, unexpectedly skipped or empty required runs fail. Explicitly record justified non-applicable work.
- Track p50/p95 queue, execution, first actionable failure, cache hits, false negatives, flaky tests and escaped defects by subsystem. Investigate repeated misses, rebalance shards and optimise hot paths before increasing budgets.

## Required regression matrix

| Change | Positive case | Negative or boundary case |
| --- | --- | --- |
| Grammar or call binding | Bare flags, optional groups and inferred handles | Two choices, ambiguous positional word, incomplete syntax, exact diagnostic span |
| Native type | Compiler and runtime normalise the same value | Invalid literal, malformed dynamic input, overflow and redaction |
| Editor or agent contract | Hover, rename, completions, JSON schemas and docs agree | Wrong caret location, excluded group member, stale edit or secret leakage |
| VM, optimiser or native backend | Compare output, side effects, status and locations across modes | Overflow, exceptions, cancellation, cleanup and permission checks |
| Packages | Offline locked restore and declared export | Changed digest, missing grant, conflict, unexpected hook and private import |
| Web or data | Authenticated request, migration and rendered page | Cross-user access, invalid input, unsafe output and failed transaction |
| Distribution | Clean install, run, compile, serve and uninstall | Wrong architecture, corrupt archive, interrupted upgrade, unavailable isolation |

For each fixed bug first capture a failing regression, then demonstrate the fix. Keep deterministic seeds, minimal reproducers and sanitised logs. Never silently retry to green. A temporary quarantine needs an owner, issue, expiry and equivalent coverage. Security, correctness and release blockers cannot be quarantined away.

## Test the checks

Seed a failing assertion, missing shard, stale digest, broken Markdown link, malformed manifest and incompatible package grant in disposable test fixtures. Assert the intended stage fails, the final result blocks merge and no publishing job starts. Exercise the docs-only route and unknown-change fallback. Compare affected selection to full runs and treat missed failures as selector defects.

## Release and recovery

1. Use read-only untrusted PR jobs, pinned actions, restricted runners and separate protected signing jobs with short-lived credentials. Never expose production secrets to project tests.
2. Build once per candidate and target from locked inputs. Record source revision, toolchain, checksums, SBOM and attestations. Compare unsigned payloads from independent builds and investigate divergence.
3. Test the exact signed archives on clean hosts, including native execution, example service health, editor compatibility, restricted permissions and offline restore. A cross-compile alone does not count.
4. Promote the verified digests to preview, canary and stable channels. Gate each transition on health, crash rate, latency and install success against the previous stable baseline. Freeze promotion on a correctness or security regression.
5. Restore the last verified channel manifest on failure, verify clean installs again and notify maintainers. Preserve immutable artifacts and incident evidence. Revoke compromised builds. Require a tested recovery plan for irreversible data migrations.

Publish a per-target result table with pass, fail, unavailable and skipped clearly distinguished. A green CI run is separate from confirmed publication and a successful installed smoke test.

## Service packaging and security checks

The [library pipeline](https://github.com/orimovo/kscript-libraries/blob/main/.github/workflows/libraries.yml) builds the optional services and registry commands for x64 and ARM64 on Linux, macOS and Windows. The Linux application job uses a private PostgreSQL socket, SQLite and loopback HTTP. The compiler job builds the dual Linux x64 host templates and checks the selected runtime, offline execution, missing grants and static linkage. Preserve the production size and timing budgets when adding a host operation.

A separate reviewer examines changes to authority, package selection and sensitive data. Regression cases cover shadowed boolean decisions, permission changes, contract tampering, service timeout and account-store replacement. Review [registry trust requirements](https://github.com/orimovo/kscript-libraries/blob/main/registry/README.md) before provisioning a signing key. Signing is optional for the preview. The default installer still checks SHA-256 digests.

### Temporary test artifacts

After successful CI, [cleanup](../.github/workflows/artifact-cleanup.yml) removes only the named test transfers from that run. To repeat a successful suite, rerun all jobs together. Failed suites keep transfers until expiry for retries. Timing reports, diagnostics, release files and dependency caches are outside cleanup.

All Scurry actions use `@latest`. The compatibility job checks out `refs/tags/latest`. The tag follows the most recently published beta or stable release without a KScript PR. This trusts Scurry release publishers for every invocation, including cleanup with Actions write access. A rerun may use a newer revision. Check the resolved commit in the job log when comparing runs.

Preflight keeps the latest successful open PR head for up to two days. Cleanup keeps a merged head until the matching main run succeeds or retention expires. Closed unmerged and superseded builds remain eligible for cleanup. The [Scurry cleanup action](https://github.com/orimovo/scurry/blob/latest/cleanup/action.yml) reads GitHub metadata with the rules configured on main. Set `dry-run: true` to preview changes to the allowlist. It never downloads PR code or artifacts.

### Reusing the cost compiler

The scheduled or manually dispatched performance workflow on main exports the
three Linux CLI executables from its native growth build. Scurry exchange ties
them to the compiler commit, toolchain, runner image, musl template target,
features and effective build flags. The read-only Libraries cost job can
reuse that exact host for three days. It runs its own catalogue measurements
even on a hit. Missing access or a mismatch leaves the local build enabled.
The bundle never supplies a signed release.
