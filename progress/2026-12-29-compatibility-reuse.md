Standalone compatibility can reuse the previous successful main run's host and isolated service binaries. Only build outputs are reused. The run still tests each catalogue, every package lane and the Linux integration suite. A missing receipt or changed input rebuilds locally. The release path stays independent.

Check with `python3 -B -m unittest discover -s tools -p test_compatibility_host.py` and `actionlint -shellcheck='' .github/workflows/{compatibility,library-service,ci-package-x64,quick,release}.yml`. Hosted warm timings require two passing main runs with matching build inputs.
