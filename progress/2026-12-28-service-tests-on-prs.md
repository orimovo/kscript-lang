# Library service tests on pull requests that touch services

Before this, a pull request ran no test of kscript-libraries. A fault in how
the host runs a service showed only in the merge queue.

- `quick.yml` asks `tools/service_touched.py` whether a pull request changes the
  host's side of a service, a worker or a job, or what runs these tests. Only
  then it builds the host and the libraries' service and runs
  `compatibility.yml`, as the queue does: every test and example of libraries
  main, with the same comparison against the base.
- `ci-quick` is as it was. The new jobs show on the pull request and do not
  hold it back from the queue.
- A change elsewhere in the compiler can also reach a service. The queue still
  runs the library tests for those.

Checks: `python3 -B tools/check.py`, with `tools/test_service_touched.py`.
