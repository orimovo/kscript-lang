Windows ARM developer Preflight 161388235802 passed both installs before a
sharing violation in the fixture destructor. Job 161372448480 also reported
WinError 32 for a temporary CLI. Apply the existing bounded Windows wait to
the test root only. During Python packaging retry only sharing violations
while removing the temporary verification directory. Verification, installation,
rollback and any persistent error still fail the job.
Run python3 -B -m unittest discover -s tools -p test_dist.py and python3 -B
tools/dist.py --production with a prebuilt minimal CLI. Three Python tests
and 16 installer tests passed locally on macOS ARM. The new locked-file
fixture requires Windows.
