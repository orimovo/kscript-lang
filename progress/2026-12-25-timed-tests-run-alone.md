# Two tests of many mistakes run alone

`mistakes::a_large_file_with_many_mistakes_takes_a_few_readings` failed once in the [catalogue check](https://github.com/orimovo/kscript-lang/actions/runs/51724157030): 0.40 seconds for one mistake, 3.14 for fifty, which is 7.7 times as long. The limit is 6.

| Build, macOS arm64, a load of 14 | One | Fifty | Ratio |
| --- | ---: | ---: | ---: |
| debug | 232 ms | 424 ms | 1.8 |
| release | 48 ms | 93 ms | 2.0 |

So the runner was busy during one half of the test. It and its neighbour that times itself run with nothing else now, as the three others in [nextest.toml](../.config/nextest.toml). The limits stay.
