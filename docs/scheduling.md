# Scheduling

Do things at calendar times or at an interval, with one command that keeps running. Scheduling builds on [queues](queues.md): set up the packages and `kscript-services` as described there.

## Run tasks at calendar times

Put them in `schedule.kscript`, beside `kscript.json`. `kscript make schedule` writes a first one. With `--every 15m` its task runs that often: a time that divides its hour or day, such as `1m`, `5m`, `15m`, `1h`, `6h` or `1d`.

```
import "kscript/job" as job
import "kscript/schedule" as schedule
import "./jobs.kscript" { Digest }

fn cleanUp() { echo "Cleaning" }

fn main(words?: list<string>): int => schedule.run(words, [
    schedule.job(Digest->prepare(kind: "daily"), cron: "0 7 * * mon-fri", zone: "Europe/London"),
    schedule.job(Digest->prepare(kind: "hourly"), every: 1h, name: "hourly"),
    schedule.call("clean-up", cleanUp, cron: "*/10 * * * *")
])
```

```sh
kscript lib add kscript/schedule
kscript schedule --service /srv/app/bin/kscript-services
```

| Command | What it does |
| --- | --- |
| `kscript schedule` | Keeps running, does what is due and says so. Ctrl-C ends it |
| `kscript schedule once` | Does what is due and ends, for cron or a systemd timer |
| `kscript schedule list` | Shows each task and when it is next, also one with `every`. Changes nothing |
| `kscript schedule run clean-up` | Does one task now |

`schedule.job` puts a job in its queue, and [`kscript worker`](queues.md#run-the-jobs) does it. `schedule.call` runs a function in the scheduler itself, for short work. Many servers can run the same scheduler: each time goes to one of them.

`schedule.run` needs `kscript/schedule` 0.1.0-rc.2. The next time of an `every` task needs 0.1.0-rc.4 and `kscript-services` 0.1.0-rc.24. While you develop, `--service local` uses [a queue of the project](queues.md#the-local-queue).

### What the command does

| About | Rule |
| --- | --- |
| File | `schedule.kscript` beside the nearest `kscript.json`, from any folder below it. Without one the error shows a first one |
| Options | Those of `kscript run`: `--service`, `--read`, `--locked` and so on. It has no rights that `kscript run schedule.kscript` would not have |
| Rounds | Its `main` ends with exit code 75 about every 15 minutes. The command starts it again at once, with a new [step budget](security.md) and the file as it is by then |
| Failure | In the first round it ends the command. A later one is shown and tried again after 10 seconds |
| Stop | Ctrl-C and SIGTERM end it at once, also in the middle of a `schedule.call` function, which then runs again after its `lease`. `schedule.stop()` lets it finish first |
| Exit code | 0 done or ended by `schedule.stop()`, 1 a task failed in `once` or `run`, 2 wrong words, 3 a KScript error, 130 stopped from outside |
| Where | In the developer command. The small production command has none, see below |

While you develop a site, `kscript serve --with-scheduler` keeps the scheduler beside it, with the rights of the site. It starts again after a saved file and ends with the site. It does not go with `--locked`. With [`--with-worker`](queues.md#run-the-jobs) the queued jobs run too.

### On a server

Build the file. It then needs no `kscript` command.

```sh
kscript build schedule.kscript --out scheduler
./scheduler --service /srv/app/bin/kscript-services
```

```
[Service]
ExecStart=/srv/app/scheduler --service /srv/app/bin/kscript-services
Restart=always
RestartSec=10
SuccessExitStatus=75
```

Keep `RestartSec`. Without it systemd gives up after five quick starts, for example while the store is away.

Or start `./scheduler once --service …` every minute from the system's timer.

## Queue a job at an interval

`->schedule` on a job queues it at most once per interval.

```kscript service
import "kscript/job" as job
import "kscript/queue" as queue
import "kscript/worker" as worker

queue Reports {}

job Summary(queues: [Reports]) {
    title: string

    fn handle(item: Summary): bool {
        echo "Writing {item.title}"
        return true
    }
}

let queued = Summary->schedule(title: "Daily summary", every: 24h)
if queued != null { echo "Queued job {queued}" }

let outcome = worker(queue: Reports, jobs: [Summary], maxIdlePolls: 1) { }
echo "{outcome.status}"
```

Run it with the provider.

```sh
kscript run main.kscript --service /srv/app/bin/kscript-services --locked
```

The first call queues a job straight away. Later calls return `null` until the interval has passed **and** the previous job has finished. So runs never pile up.

Start the script often with your system's timer (cron, a systemd timer or Task Scheduler), or give the job to [`kscript schedule`](#run-tasks-at-calendar-times). The interval decides whether a new job is queued.

## Repeat one text job in your own loop

`queue.runSchedule` checks again and again in one process.

```kscript service
import "kscript/queue" as queue

let count = queue.runSchedule("reports", "summary", "generate-summary", everySeconds: 3600)
echo "Queued {count} jobs"
```

This works with plain text jobs, so read them with `queue.reserve` or a `queue.worker`. The arguments are the queue, a task name and the payload.

| Option | Default | Range |
| --- | --- | --- |
| `everySeconds` | required | 1 to 2,592,000 (30 days) |
| `maxAttempts` | 3 | 1 to 100 |
| `pollMilliseconds` | 1000 | 10 to 1000 |
| `maxTicks` | 3600 | 1 to 86400 |

It returns after `maxTicks` checks or when the queue is stopped. With the defaults that is about an hour, so have a service manager restart it. `--deadline` can stop the whole run after up to 900 seconds.

`queue.schedule(queueName, task, payload, everySeconds:)` is the single check behind it. It returns the new job ID or `null`.

## Delay one job instead

For "do this once, later", delay the dispatch. No schedule is needed.

```
Summary->dispatch(title: "Reminder", delay: 2h)
```

The longest delay is 30 days.

## Rules to know

- Each queue and task has one schedule record. A job uses its own name as the task, so two schedules of the same job on the same queue share that record.
- A queued, running, delayed or failed job blocks the next one. Clear a failed job with `queue.retryFailed`, `queue.forgetFailed` or `queue.pruneFailed`.
- A changed interval applies after the next successful queueing.
- A late check queues one job, not the missed ones.
- A job can run twice if a worker crashes. Make the work safe to repeat.
- `queue.stop(name)` halts `runSchedule` until you call `queue.resume(name)` and start it again. A direct `schedule` call is not blocked.

## Permissions

Scheduling needs the same `"service": true` grants and `--service` flag as [queues](queues.md). Without them the call fails with `KS_GRANT`.

Reference: [kscript/schedule](https://kscript.orimovo.co.uk/docs/lib/schedule/), [kscript/queue](https://kscript.orimovo.co.uk/docs/lib/queue/) and [kscript/job](https://kscript.orimovo.co.uk/docs/lib/job/).
