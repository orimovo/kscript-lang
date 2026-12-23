# Integer math

Run the [example](main.kscript) and [integration tests](../../tests/mathlib.rs) from the repository root.

```sh
cargo run --locked -- run examples/mathlib/main.kscript --locked
cargo test --locked --test it mathlib::
```

To reuse the [library](packages/integer-math/src/index.kscript), copy `packages/integer-math` into your project, add the dependency from [kscript.json](kscript.json) and run `kscript lock main.kscript`. The package needs no host permissions or dependencies.

```kscript
import "orimovo/integer-math" as integers

echo integers.gcd(b: -84, a: 30)   // 6
echo integers.lcm(12.9, -18.4)     // 36
echo integers.factorial(5)         // 120
echo integers.factorialText(21)     // 51090942171709440000
```

## Migrating from the C# library

The [original tests](https://github.com/orimovo/kscript/blob/6e7ff4127702ed66397373fea0394cd889768e38/KScript.Tests/IntegerMathLibraryTests.cs) cover ten successful calls and six errors. Pass numbers directly. The original accepts numeric strings such as `"15"` where the port requires a number. Both truncate fractional inputs toward zero.

- `gcd` and `lcm` return nonnegative, integer-valued floats. Each operand and the result must be within ±9,007,199,254,740,991. Both functions validate both operands even when one is zero.
- `factorial` returns an exact signed 64-bit integer for 0 through 20. The original supports arbitrary-precision results through 170. Use `factorialText` for exact decimal digits from 0 through 170. Keep calculations that need larger numeric results on the original engine.
- Invalid ranges and excessive LCM results throw `Argument` and report `KS_THROW` if uncaught. Invalid text arguments produce `KS_TYPE` in place of `Type`. All six original failures exit with code 3.

## Reproduce the expected output

Set `REFERENCE` to a separate, built copy of KScript at `6e7ff4127702ed66397373fea0394cd889768e38`. These commands run the [original caller](reference/main.kscript) beside a temporary copy of the original library. The [recorded output](reference/output.txt) also covers 20!, 21! and 170!.

```sh
work=$(mktemp -d)
cp -R "$REFERENCE/libraries/integer-math" "$work/"
cp examples/mathlib/reference/main.kscript "$work/"
"$REFERENCE/KScriptApp/bin/Release/net11.0/KScript" "$work/main.kscript" > "$work/output.txt"
diff -u examples/mathlib/reference/output.txt "$work/output.txt"
```
