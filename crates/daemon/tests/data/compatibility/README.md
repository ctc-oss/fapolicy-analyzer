# fapolicyd compatibility fixtures

Each `<tag>/fapolicyd.conf` is an unmodified copy of `init/fapolicyd.conf`
from [fapolicyd](https://github.com/linux-application-whitelisting/fapolicyd),
by Steve Grubb and the fapolicyd contributors, GPL-3.0-or-later.
See the [license](../../../../../LICENSE).

| Tag | Upstream commit | Active settings |
| --- | --- | ---: |
| v1.3 | baddd481bc645053cc7e90597588906710709269 | 16 |
| v1.5 | 5c2715819639fee0681b8c7a015dc4656a3cf4d7 | 19 |
| v1.6 | 2edb7ae726720d26b67460342f08b47430226b18 | 19 |
| v2.0.3 | 28759345e0a1ae6e42f8c27b581619d1af538fe0 | 20 |

`manifest.tsv` lists the expected active settings in source order. A dash
marks a key with no active assignment. The commented `ignore_mounts`
example is intentionally absent.

All four releases use the same synthetic `rules.d` example. The expected
compilation order is `2-specific.rules` followed by `10-default.rules`.
Reversing them would deny the example tool. This matches the numeric
ordering of upstream `init/fagenrules` with either `ls -1v` or `sort -V`.
The fixture test checks the inputs independently of the analyzer compiler.

Run `cargo test -p fapolicy-daemon --test compatibility` from the analyzer
workspace. Copy files into a temporary directory before testing writers.
