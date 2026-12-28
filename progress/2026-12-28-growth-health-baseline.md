# Growth budget: starter fast request health

User decision: raise the budget to what was measured, trim later. `starter fast` `request health` goes from 205,299 to 225,861 instructions, the figure of `package-growth (0)` on ce18214c. No other figure or limit changed.

To trim, from the figures of runs on main (about ±300 between runs):

| Range | Change | Likely cause |
| --- | ---: | --- |
| 25 Dec baseline to d28e6581 (28 Dec 11:59) | +10,942 | not traced |
| 93416187..91b27795 | +5,700 | lang #580 keep-alive, or #583 session cookie |
| 91b27795..03adc33a | +2,900 | catalogue 1205.1 (lang #598) |
| a5e20480..512b3009 | +840 | catalogue 1231.1 (lang #644) |

`bytes` is +8.8% of its budget of +10% and will be the next to fail: 2,005,864 then, 2,122,208 by d28e6581, 2,182,552 now.
