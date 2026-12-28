# Keep each runner busy until its last test

The default frontend and weighted Windows host shards give long cases priority
in nextest's local queue. The same case inventory, project isolation rules and
JUnit accounting apply to an archive and to a local build. Workers do not
transfer test ownership across runners.

The compatibility jobs for generators and projects take the named cases from
each script and feed four local slots. The base compiler runs the same named
checks on a failure. The worker death count still runs in one invocation.
Several scripts move from the default and examples lanes to rooms and mail.

Checked locally with `python3 -B -m unittest discover -s tools -p test_ecosystem.py`
(41 tests) and `python3 -B -m unittest discover -s tools -p test_host_shards.py`
(8 tests). A three-case nextest 0.9.154 fixture passed from source and an
archive. Libraries cb40e9f lists 32 generator and 17 project cases. Hosted
timings and executable coverage across platforms remain to be checked.
