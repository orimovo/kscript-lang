# Native types

[Plan](../README.md) · [Language](language.md) · [Packages](packages.md)

A native type gives a value meaning. Preserve the [existing catalogue](https://github.com/orimovo/kscript/blob/master/docs/types.md) and its observable behaviour even if storage changes. Inventory package-provided types as well as the core registry. The examples below are a subset.

```kscript
let address: email = " Joan.Smith@Example.COM "
echo address.local       // Joan.Smith
echo address.domain      // example.com
let price = GBP19.99
let total = price * 3    // GBP59.97
let timeout = 5m + 30s
```

## One declaration for every consumer

Replace duplicated runtime and tooling rules with a versioned type descriptor modelled on the current [native registry](https://github.com/orimovo/kscript/tree/master/KScript.Core/Runtime/Natives). The parser, checker, runtime, optimiser, editor, schema generator and documentation consume that same contract.

1. Declare qualified identity, base type, literal forms and whether an expected type is required. Reserve core grammar tokens.
2. Specify parsing, normalisation order, validation, error location and canonical output. Fold pure deterministic literals at compile time. Apply equivalent checks at runtime to external or dynamic input.
3. Define equality, hashing, ordering, allowed text operations, iteration, operators and result types. Reject conflicting operator pairs. Preserve documented comparisons with normalised text.
4. Publish properties, methods, collection helpers, examples, completion items, encoding rules and secret handling. A text transformation that can invalidate a type returns text or revalidates.
5. Allow packages to contribute scoped types through data-only descriptors. Analysis must never execute downloaded code. Defer custom executable validation to a restricted runtime unless proven safe for constant evaluation.

## Compatibility fixtures

| Family | Required cases |
| --- | --- |
| email, handle, uuid, regex | Domain case, preserved local part, handle normalisation, malformed identifiers, regex flags and bounded execution |
| password | Explicit reveal only, redacted logging, debugger previews, traces, serialisation and validation errors |
| url, domain, ip, cidr, mac | Canonical round trips, IPv4 and IPv6, malformed ranges, equality and hashing |
| filePath, slashPath, slug, semver, mime, hex, base64 | Platform separators, encoding failures and representation stability |
| money, decimal, date, duration, color, country | Minor units, rounding, overflow, directed exchange rates, time boundaries and normalisation |

```kscript
type Username with [handle] {
    min: 3
    max: 20
    not: [@admin, @root]
    validate: not value.name->startsWith("_"), "Choose another username"
}
```

Test the base normaliser before constraints, including `@ADMIN`. Preserve refinements, joined types, factories and custom methods through interpreted and compiled execution. Validate editor filtering against the same descriptors. Passing a type check grants no file, network or database rights.

## Representation experiments

Benchmark integer minor units plus currency, packed colour, 128-bit UUIDs, address bytes and validated text with offsets. Reject any optimisation that changes precision, comparison, formatting or round trips. Specify widths, overflow and Unicode indexing before freezing binary interfaces.

Consider percentages, sizes, coordinates, distances, speed, temperature and weight after compatibility. Define dimensions, rounding and units first. Resolve `m` as minutes versus metres and decimal versus binary storage units. Reject impossible operations such as money plus distance.
