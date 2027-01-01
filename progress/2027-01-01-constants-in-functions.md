# Constants of any literal inside a function

Gap R-1 of the converted C# samples, decided by the design owner on 1 January 2027. First of two changes.

- A top-level `const` holding a duration, money or handle literal, or a fenced block, is now visible inside a `fn`, and can be an `export const`.
- A function that reads another name of the script body is told why and where it is made, not "Unknown name".
- The editor did not see any top-level `const` inside a function, plain numbers included. Completion, hover and go to definition now do, and a duration, money or handle constant is no longer shown as `any`.
- Fixed on the way: `name.field` of such a constant inside a function read a local that does not exist.

Still open: lists, maps, structs, sets, names of other constants, circles, and naming the part of a `const` that is not constant in the message itself.

Checks: `cargo test --locked --features host,ide,fast-build --test it -- constants_in_functions::` and the neighbouring modules (476 tests).
