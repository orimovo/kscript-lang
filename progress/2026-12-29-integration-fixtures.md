Standalone comparison uses three independent Linux jobs by application. Each still compares build, native and VM. Database and seeding stay together. The compiler check runs once. The default command and package checks keep their existing selections.

The inventory test failed with the old matrix and passed with the split. Run `python3 -B -m unittest discover -s tools -p test_compatibility_matrix.py` and `actionlint .github/workflows/compatibility.yml`. Compare hosted case names and states before claiming an execution speedup.
