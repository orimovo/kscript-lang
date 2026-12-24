# Plan: methods and generics on enums

- Added step 28 to the plan and its rules under language section 9. Plan only, nothing built.
- Probed on the current compiler: a `fn` in an enum and `enum R<T>` are both `KS_SYNTAX`.
- Check: `python3 -B tools/check.py`.
