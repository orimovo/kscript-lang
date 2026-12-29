# Test functions are for the application

A function of `kscript/test` or `kscript/client` that reaches the test runner is now refused to packages, directly or as a value, by what it does and not by its name. Test: `test_abilities::a_package_calls_nothing_of_the_test_runner`.

The assertions, such as `equal` and `fails`, reach nothing of the runner and stay open to packages.

Not checked: the library tests against this branch at the time of writing, Windows and macOS.

The client of web services now holds only the two operations that it uses for a test, apart from the right of `kscript/test`. A unit test compares both rights with the operations that the compiler accepts.
