# Export the measured cost compiler

The existing native growth job offers the Linux cost executables before
measurement, via Scurry beta.13. It does not add a compiler build. A consumer
must verify the exact source revision, hosted job and attempt, build identity,
receipt, archive digest and installed files. A different toolchain, target or
runner image is a miss. The catalogue stays with each test run.

Run python3 -B -m unittest discover -s tools -p test_cost_exchange.py.
The identity, executable set and workflow order tests passed locally.
Confirm a real upload and cross-repository restore from Actions separately.

A different KSCRIPT_CATALOGUE_PUBLIC_KEY changes the compiled trust policy
and must miss. The regression failed before binding this input and now passes.
