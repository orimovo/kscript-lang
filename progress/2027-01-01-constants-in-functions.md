# Constants of any literal inside a function

Gap R-1 of the converted C# samples, decided by the design owner on 1 January 2027. First of two changes.

- A top-level `const` holding a duration, money or handle literal, or a fenced block, is now visible inside a `fn`, and can be an `export const`.
- A function that reads another name of the script body is told why and where it is made, not "Unknown name".
- The editor did not see any top-level `const` inside a function, plain numbers included. Completion, hover and go to definition now do, and a duration, money or handle constant is no longer shown as `any`.
- Fixed on the way: `name.field` of such a constant inside a function read a local that does not exist.

## Second change: lists, maps, structs and sets

Each such constant is made by a hidden function (`src/compiler/constants.rs`), chosen over a new instruction by the design owner. Its type is what compiling its own value gives, so `check` answers the same inside and outside a function. A constant names only constants written above it or imported ones. A scalar constant can still be read above its line at the top level, as before.

Each value is made once in a run and kept ([suggestion 11](../SUGGESTIONS.md#11-build-a-list-map-or-struct-constant-once)): two instructions, `Cached` and `Keep`, in the interpreter, the generated code of built programs and the image format.

Checks: `constants_in_functions::`, `language::`, `refinements::` and neighbouring modules.

## `check` rule B: operations on constants

An operation whose operands are all constants and that always fails is now an error of `check`, with the run-time code. Tests and one example that raised errors with `1 / 0` or `[1][4]` now write the value so that it is left to run time. ⚠️ Programs that compiled before can now be refused: this goes in the release note.
