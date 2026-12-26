# Bunch A2: money, addresses and other everyday values

16 rows done in kscript-libraries [#217](https://github.com/orimovo/kscript-libraries/pull/217) and [#221](https://github.com/orimovo/kscript-libraries/pull/221). Land those first. No compiler change.

| Rows | Package |
| --- | --- |
| 01-095, 02-023, 02-025, 02-029, 02-031, 07-080, 15-067 | `kscript/money` |
| 02-058, 02-059, 02-067 | `kscript/url` |
| 02-051, 02-052, 02-060 | `kscript/country` |
| 02-065 | `kscript/color` |
| 04-068 | `kscript/units` |
| 02-119 | `kscript/random` `uuidFor` |

| Still open | Needs |
| --- | --- |
| 02-028 | Compiler: all currencies in `money` |
| 02-061, 02-062 | Compiler: `check:` in type rules (A14). `money.isIban` and `money.isCard` are there for it |
| 02-069 | Compiler: unicode domains in `email` |
| 02-087 | Compiler: rules on money, fraction, email, list, duration and own types |
| 02-089 | Compiler: a constant as a rule limit |
| 02-098 | Compiler: rules where a type is used |
| 02-102 | Compiler: unquoted addresses, emails, ids, versions, paths |
| 09-007 | `kscript/orm`, after its open pull requests. How money is stored is asked |

Checks: each package's `src/*.test.kscript` and README examples on the 0.17.0 release build, macOS.
