# A queue file of its own for an environment

Parity row 15-117. `config({jobs: "NAME"})` of a launch setup makes
`--service local` keep its jobs in `NAME.sqlite`, for `run`, `serve`, `worker`,
`schedule` and `queue`. It takes a name only, never a path or an address.

Each name has a folder `queue-NAME` for the copy of `kscript-services` and its
settings, so a program of one environment does not read those of another. The
small files that the service keeps beside itself are apart for each name too.
The other stores are shared.

`worker`, `schedule` and `queue` evaluate the launch setup to read the name, so
they need the `kscript.command-deploy.lock` of a run. `tests/local_service.rs`
covers it with a stand-in for the service. Connections, order and failed jobs
per environment are not part of this.
