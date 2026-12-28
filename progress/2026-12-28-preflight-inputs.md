# Preflight input comparison

The test archives retain all test inputs. Native CI profiles and the soak
and docs executables can also survive a tests-only merge. All of them keep
workflow files, compiler sources, build scripts, documentation, catalogue
pins and unknown paths in the key. Publication still builds independently.

Replayed the merge at 62dc36f1 against Scurry beta 11. The second parent
matched for binary inputs and failed for archive inputs as expected.
A source change such as the one merged into 03adc33a still forces a rebuild.
Run the profile and archive tests with
`python3 -B -m unittest discover -s tools -p test_ci_profile.py` and
`python3 -B -m unittest discover -s tools -p test_archives.py`.
Hosted times are pending.
