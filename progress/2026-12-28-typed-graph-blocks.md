# Typed graph blocks (04-005)

A block given to `graph.Graph<City, Road>` is converted by the compiler through two functions of the library (`src/compiler/generic_blocks.rs`), with completion (`src/editor/generic_blocks.rs`). `kscript check` tries the plain line spellings so that a bad node or edge is reported on its line; the runtime check is what holds. Needs kscript/graph 0.4.0; with an older release the type mismatch is reported as before.

Not covered: a block kept in a variable first, and text to number conversion, which parsed values do not have either.
