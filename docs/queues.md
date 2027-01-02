# Queues and background jobs

A queue keeps work to do later, such as sending a receipt after a web request. You declare queues and typed jobs in KScript, and a small separate program, `kscript-services`, stores them.

Three libraries work together:

| Library | What it gives you |
| --- | --- |
| [kscript/queue](https://kscript.orimovo.co.uk/docs/lib/queue/) | `queue` blocks and the raw queue functions |
| [kscript/job](https://kscript.orimovo.co.uk/docs/lib/job/) | `job` blocks: a typed payload and its handler |
| [kscript/worker](https://kscript.orimovo.co.uk/docs/lib/worker/) | What `kscript worker` runs, and `worker` blocks for one job at a time |

## Set up

Add the packages in this order. Some are preview releases, so they need `@rc`.

```sh
kscript lib add kscript/service@rc
kscript lib add kscript/queue@rc
kscript lib add kscript/csv
kscript lib add kscript/convert
kscript lib add kscript/json@rc
kscript lib add kscript/job@rc
kscript lib add kscript/worker@rc
```

In `kscript.json`, add `"service": true` to the `kscript/queue`, `kscript/job` and `kscript/worker` entries. This lets them call the provider. Then refresh and lock.

```sh
kscript lib get
kscript lock main.kscript
```

For development, download the `kscript-services` file for your system from the [library releases](https://github.com/orimovo/kscript-libraries/releases) and save it beside `kscript`, as `kscript-services`. That is all: `--service local` gives each project a queue of its own.

## A first job

Save this as `jobs.kscript`.

```kscript service
import "kscript/job" as job
import "kscript/queue" as queue

type Pages with [int] { min: 1 }

export queue Reading(retries: 3, backoff: 30s) {}

export job PlanReading(queues: [Reading]) {
    title: string,
    pages: Pages

    fn handle(item: PlanReading): bool {
        echo "Planning {item.title}"
        return item.pages < 500
    }
}
```

And this as `main.kscript`.

```
import "kscript/job" as job
import "./jobs.kscript" as jobs

let id = jobs.PlanReading->dispatch(title: "Dune", pages: 412)
echo "Queued job {id}"
```

```sh
kscript run main.kscript --service local
kscript worker --service local
```

`dispatch` stores the job. `kscript worker` waits for jobs, runs `handle` and removes the job when it returns `true`. Without `--service` the run fails with `KS_GRANT`.

The compiler checks each dispatch. A wrong type is `KS_TYPE`, an unknown field is `KS_LABEL` and a broken limit such as `pages: 0` is `KS_REFINEMENT`.

## Run the jobs

While you develop a site, `kscript serve --with-worker` runs `kscript worker` beside it. In the folder of the project:

```sh
kscript serve --with-worker --service local
```

The worker gets the rights that you gave `serve` (`--read`, `--write`, `--edit`, `--read-env`, `--connect`, `--service`, `--exec`, `--app-data`) and no other. It takes up a saved change between two jobs, is started again after a saved file if it has ended, and ends with the site. With an environment that has services, it starts after them and after the migrations. It does not go with `--locked`. A built site and production have no such switch: run the worker as a program of its own.

`kscript worker` runs every job of a file that the main program imports. It never runs the main program itself, and no job that a package declares.

| Command | What it does |
| --- | --- |
| `kscript worker` | Keeps running and waits for jobs. Ctrl-C lets the running job finish, a second one stops at once |
| `kscript worker once` | Does the jobs that are ready and ends |
| `kscript worker list` | Shows the jobs and their queues. Asks no service |
| `--queue Mail,Reading` | Only these queues. The first one goes first |
| `--workers 4` | Up to 16 jobs at once, each worker in a process of its own |
| `--max-time 3600` | Ends after that many seconds, at least 1, between two jobs, with exit code 0 |
| `--json` | One JSON line for each job on standard output. Everything else goes to standard error. With `list`, one document |

| About | Rule |
| --- | --- |
| Rights | A handler has the rights that you give the command, such as `--read covers`. It never has more than the program itself would have |
| Settings | A handler has the [environment and settings](settings.md#choose-an-environment) of `kscript run main.kscript`, also with `--env staging`. No launch step or service starts. An environment `production` is refused: build the worker, with `kscript build worker --env production --out FILE` |
| A missing right | The worker ends with code 3 and names the flag. The job comes back when its `lease` is over, which uses one attempt |
| Each job | Has a [step budget](security.md) of its own. One that never ends fails, and the worker goes on |
| What it shows | The job, its number, the attempt and the type of an error. Never a field, and never the message of an error |
| The service is away | In the first round the command ends. Later it is tried again after 10 seconds |
| Your code | A change to a file of the project or to `kscript.json` is taken up between two jobs, with the same rights and lock checks as a start. While the files do not load, the worker says why and goes on as before |
| Exit code | 0 done, 1 a job failed in `once`, 2 wrong words, 3 a KScript error, 130 stopped from outside |

### On a server

Build the worker. It then needs no `kscript` command.

```sh
kscript build worker --out bin/worker
./bin/worker --service /srv/app/bin/kscript-services
```

| A built worker | Rule |
| --- | --- |
| Words | `once`, `list` and `--queue` as above, and `--log json` for `--json` |
| Jobs at once | One. It has no `--workers`: start several, such as `systemctl enable --now worker@1 worker@2` with the file below |
| Stopped by a signal | SIGTERM, SIGINT and Ctrl-C let the running job finish, then end it with exit code 0. A second signal ends it at once, and the job comes back when its `lease` is over |
| `--max-time 3600` | Ends after that many seconds, between two jobs |
| A turn fails | The first one ends the worker, unless a job ran out of steps or time. Later it says why and goes on, after 10 seconds when a job did not cause it. A missing right or too little memory ends it |

As `/etc/systemd/system/worker@.service`:

```
[Service]
ExecStart=/srv/app/bin/worker --service /srv/app/bin/kscript-services
Restart=always
RestartSec=10
KillMode=mixed
TimeoutStopSec=15min

[Install]
WantedBy=multi-user.target
```

`KillMode=mixed` sends the stop to the worker alone, so its service stays until the job has finished. `TimeoutStopSec` is the longest that systemd waits for that job.

On a server the queue has a place that you choose. Put `kscript-services` in a private folder, check it against the release checksum, and create `kscript-services.json` beside it (mode 0600 on macOS and Linux).

⚠️ On Linux `kscript-services` needs Debian 12 or newer, or Ubuntu 24.04 or newer. Ubuntu 22.04 does not work.

```json
{ "jobs": "/srv/app/data/jobs.sqlite" }
```

For another environment, such as staging, make another folder with its own `kscript-services.json` and name its program with `--service`. Each keeps its own connections, jobs and failed jobs.

### The local queue

| About `--service local` | Rule |
| --- | --- |
| Works with | `run`, `serve`, `worker`, `schedule` and `queue`. With `test`, each test file gets data of its own that is gone afterwards |
| Program | Only the `kscript-services` beside `kscript`, and only when it is the one of the installed library release. Nothing is downloaded, and nothing in the project can replace it |
| Data | Files in `.kscript/services` of the project folder. Only you can read it, and Git ignores it. Delete the folder to start again |
| A queue of its own | `config({jobs: "mail"})` in a block of `environments.kscript` makes its `run`, `serve`, `worker`, `schedule` and `queue` use `mail.sqlite`. It is a name of up to 40 small letters, digits and hyphens, never a path or an address. `database`, `shared`, `identity` and names that start with `kscript-services` are taken. The environment is chosen as for [`run`](settings.md#choose-an-environment), and `kscript deploy --lock` comes first. `kscript queue` takes no `--env`: for another environment than the one that is chosen without it, set `KSCRIPT_ENV=mail`, with a `.env.mail` file or `mail` under `environments` in `kscript.json`. `--service FILE` and a deployment do not use the name, and `run`, `serve`, `worker`, `schedule` and `deploy` say so. The program and its settings for that queue are in `queue-mail` |
| Accounts | A project with `kscript/auth` gets them too, in `identity.sqlite`. [`kscript serve` shows their mail](auth.md#sign-in-on-your-own-computer) |
| Has | A queue. A database when the project has `kscript/database`, a file or the [PostgreSQL that `.env` names](scaffolding.md#postgresql-on-your-machine). A cache when it has `kscript/shared`. Password hashing and the rest of `kscript/crypto` when it has `kscript/crypto` or `kscript/orm`. Accounts when it has `kscript/auth`. For mail and the rest write [your own configuration](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md) |
| Migrations | `serve` runs the new ones first. No other service and no other command does that by itself |
| Refused | In [`prod` and `production`](settings.md), whether `KSCRIPT_ENV`, `--env`, `.env` or a launch setup chooses it. In `build`. With an `--edit` folder that contains it. With accounts also `--listen-public` |

It gives a right only because you write it. Leave out `--service`, and a program has no queue.

## Look at a queue

`kscript queue` is a command of `kscript/queue`. It knows the queues that the main program imports.

```sh
kscript queue --service local
```

```
Queue    Ready  Delayed  Running  Failed
Reading  2      1        0        1
```

| Command | What it does |
| --- | --- |
| `kscript queue` | Counts the jobs of each queue |
| `kscript queue list [QUEUE]` | Shows the jobs that wait |
| `kscript queue failed [QUEUE]` | Shows the failed jobs and why |
| `kscript queue show ID` | Shows one job with its fields. The other commands never show a field |
| `kscript queue retry ID` or `retry --all` | Runs a failed job, or all of them, again |
| `kscript queue delete ID` or `delete --all` | Deletes a failed job, or all of them |
| `kscript queue clear QUEUE` | Deletes the jobs that wait, also the delayed ones. Not those that run or failed |

`clear` and `delete --all` first say how many jobs they would delete. Add `--yes` to do it. A list shows 100 jobs of a queue and says how to see the next ones. Add `--json` for a script. In production the command is refused, because it can read every job.

## Common tasks

### Delay a job or avoid duplicates

```
PlanReading->dispatch(title: "Emma", pages: 300, delay: 5m)
PlanReading->dispatch(title: "Emma", pages: 300, key: "plan-emma")
```

While a job with the same `key` is still outstanding, a repeat dispatch does not add another. If a job lists several queues, `on: Mail` picks one. The first in the list is the default.

### Jobs one after another

```
job.chain([Resize->prepare(id: 7), Publish->prepare(id: 7)])->send()
```

Each job is queued when the one before succeeded. One that fails for good stops the rest, and running it again goes on from there. Needs `kscript/job` 0.2.0-rc.11 and `kscript/worker` 0.2.0-rc.8 or newer.

### The running job, and giving up

```
let last = job.current()?.attempt == job.current()?.attempts
if card == "" { job.giveUp("no card number") }
```

`job.current()` has `id`, `attempt`, `attempts` and `queue`, and is null outside a worker. It needs `kscript-services` 0.1.0-rc.34, so a test that calls `->handle` of such a job runs with `--service local`. After `job.giveUp` the job is not tried again: it is in the failed list with your text.

### Stop an attempt that takes too long

```
job Fetch(queues: [Reading], timeout: 30s) {
    url: url
    fn handle(item: Fetch): bool { return fetch(item.url) }
    fn failed(item: Fetch, why: queue.Reason) { echo "gave up on {item.url}: {why.code}" }
}
```

| About | Rule |
| --- | --- |
| `timeout` | `kscript worker` and a built worker stop an attempt that takes longer, also one that only waits. It counts as a failed try with the reason `timeout`, so the next one comes after the `backoff`. It is shorter than the `lease` of each queue of the job, so no other worker starts the job meanwhile |
| `failed` | Runs once when the job has failed for good, whatever the reason. The job is already settled, so a `failed` that throws is only reported, and one that never ran is not run again |
| Time of `failed` | It has no time limit, only a [step budget](security.md). A worker that waits in it waits |
| Not covered | A `worker` block and `--jobs now` have no time limit and call no `failed`. Nor does a job whose worker was killed in its last attempt |
| Versions | Needs the KScript release after 0.19.0, `kscript/job` 0.2.0-rc.16 and `kscript/worker` 0.2.0-rc.11. On 0.19.0 and older `timeout` and `failed` do nothing, without an error |

### Run a job without a queue

`--jobs now` runs each job in the line that dispatches it. There is no service and no worker.

```sh
kscript run main.kscript --jobs now
```

| With `--jobs now` | With a queue |
| --- | --- |
| `delay` and `on` are checked and then ignored, and `key` is ignored | The job waits, and a second one with the same key is not added |
| One attempt | `retries` and `backoff` of the queue |
| An error of the handler, or `false`, stops the line that dispatched it | The worker shows it, the program goes on |
| The handler has the rights of this command | It has those of the worker |
| `dispatch` returns 0 | It returns the number of the job |
| `->schedule`, a chain, `job.batch` and `queue.enqueue` stop with an error that says what to do | They need a store |

It works with `run` and `test`, never with `serve`, `build` or in production (`KS_JOBS_NOW`). Only a `->dispatch(..)` in your own files runs a job. A library cannot start one, because it would do so with your rights.

### Run one job from your program

A `worker` block takes one job. Write it at the top level of your entry file, not inside a function.

```kscript service
import "kscript/job" as job
import "kscript/queue" as queue
import "kscript/worker" as worker

queue Reading {}

job PlanReading(queues: [Reading]) {
    title: string,
    pages: int

    fn handle(item: PlanReading): bool {
        echo "Planning {item.title}"
        return item.pages < 500
    }
}

for turn in 0..100 {
    let outcome = worker(queue: Reading, jobs: [PlanReading]) { }
    if outcome.status == worker.Status.idle => break
}
```

The block waits for work, then gives up after `maxIdlePolls` checks (default 240, 250 ms apart) and reports `idle`. To cap the whole run, add `--deadline SECONDS` (1 to 900).

The library calls the handler here, so the handler has only the library's rights. One that reads a file stops with `KS_GRANT`: run it with [`kscript worker`](#run-the-jobs).

### Retries and dead letters

| Outcome | Meaning |
| --- | --- |
| `done` | The handler returned `true` |
| `retried` | It returned `false`, threw, or the payload was invalid. It waits for `backoff`, or the next of the queue's `waits` |
| `deadLettered` | The last attempt failed and the queue has a `deadLetter` queue, or the job gave up or is past `retryFor` |
| `idle` | Nothing to do |

```
queue Dead {}
queue Reading(retries: 3, backoff: 30s, lease: 60s, deadLetter: Dead, labels: {team: "books"}) {}
```

`outcome.code` says why: `rejected`, `failed`, `threw`, `gaveUp` or `unclaimed`. The dead-letter record holds the payload, the attempt count, and the type and message of the error, so keep that queue as private as the first. Without `deadLetter`, the queue keeps the job as failed.

| Queue option | Default | Meaning |
| --- | --- | --- |
| `retries` | 3 | Attempts, 1 to 100 |
| `backoff` | 30s | Wait before a retry |
| `waits` | none | `[10s, 1m, 10m]`: a longer wait from try to try, the last one repeats |
| `retryFor` | none | `1h`: no try starts later than this after the first failure |
| `lease` | 60s | How long a taken job is reserved |
| `deadLetter` | none | Queue that receives failures |
| `labels` | none | Up to eight entries, copied into the dead letter |
| `driver` | `service` | The only choice. Where the jobs are kept is up to `kscript-services.json`: a file, PostgreSQL, or Redis and Valkey from `kscript-services` 0.1.0-rc.21 ([choose one](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md#where-jobs-are-kept)) |

### Look at failed jobs

[`kscript queue failed`](#look-at-a-queue) shows them. In a program:

```kscript more
for id in queue.failedIds("reading") {
    let failure = queue.inspectFailed("reading", id)
    if failure != null { echo "Job {id}: {failure?.attempts} attempts" }
}
```

`queue.retryFailed(name, id)` tries again, `queue.forgetFailed(name, id)` deletes, and `queue.pruneFailed(name, olderThan: 7d)` deletes old failures. Nothing deletes them automatically. `queue.stop(name)` pauses managed workers and `queue.resume(name)` allows new ones.

### Test without a queue

```kscript more
let sent = job.fake()->record(PlanReading, {title: "Dune", pages: 3}, delay: 5m)
assert(sent->count(PlanReading) == 1)
```

Put `assert` checks in a file ending `.test.kscript` and run `kscript test`. Use this to test the code that dispatches. It records the job and stores nothing.

To test the handler, call it. The data is checked as in a dispatch, and the handler has the rights of the test.

```kscript more
assert(PlanReading->handle({title: "Dune", pages: 412}))
```

| You want to test | Use |
| --- | --- |
| That a job is sent, with its fields | `job.fake()` |
| What the handler does | `PlanReading->handle({..})` |
| Both together | `kscript test --jobs now` |
| The real queue | `kscript test --service local` |

### Plain text queues

Without job blocks, `queue.enqueue` stores a string and `queue.reserve` takes it. Call `queue.ack(job)` when the work is done or `queue.retry(job, delaySeconds: 30)` to try again. See the [library reference](https://kscript.orimovo.co.uk/docs/lib/queue/).

## Limits and safety

| Rule | Detail |
| --- | --- |
| Delivery | At least once. A slow or crashed worker means a job can run twice, so make handlers safe to repeat |
| Job payload | Up to 8,000 characters and 32 fields. Raw queue payloads up to 64 KiB |
| Jobs per `worker` block | Up to 16 |
| Input from outside | Give a job that takes input from outside a `timeout:`, or start the worker with `--deadline` |
| Handlers | Have the rights of [`kscript worker`](#run-the-jobs), and in a `worker` block those of the library, so there they cannot read files or environment variables (`KS_GRANT`) |
| Secrets | Payloads are stored as plain text. Never put keys or passwords in them. A job cannot carry a `hidden` field |
| Access | `"service": true` allows every operation enabled in the provider. Use a separate provider for unrelated apps |

See also [Scheduling](scheduling.md), [Mail](mail.md) and [Security](security.md).
