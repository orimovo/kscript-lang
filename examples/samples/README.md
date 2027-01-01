# The C# samples, in native KScript

Each file here is the file of the same path in `samples/` of [orimovo/kscript](https://github.com/orimovo/kscript), written for native KScript with the same behaviour and the same checks. [The inventory](../../plans/samples.md) says which are converted and where they differ.

A test file needs `kscript/test`. Some programs need other libraries, which their imports name:

```sh
kscript lib add kscript/test
kscript test programs/tests/planner.test.kscript
```

A sample is not rewritten to hide a difference. Where native still differs, the sample stays as it should work and the files in [tests/samples/gaps](../../tests/samples/gaps/batch-1.json) name it.
