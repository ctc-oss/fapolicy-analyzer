# Package filter compatibility fixtures

The [fapolicyd](https://github.com/linux-application-whitelisting/fapolicyd)
fixtures are by Steve Grubb and the fapolicyd contributors,
[GPL-3.0-or-later](../../../../LICENSE).

| Input | Upstream revision | Production cases |
|---|---|---:|
| filter-v2.0.3.conf | 28759345e0a1ae6e42f8c27b581619d1af538fe0 | 78 |
| filter-main.conf | 512ab879b74bbc633a92cd83181560b77f8317bc | 107 |

Each filter retains the active lines of its revision's
`init/fapolicyd-filter.conf` in order. `filter-cases.txt` contains the
`prod` rows from `src/tests/fixtures/filter-cases.txt` with escaped spaces
decoded. The first field indicates whether the case is present in both
revisions or was added on main. The last field is the upstream verdict,
with 1 for include and 0 for exclude. These are test inputs only.

Run `cargo test -p fapolicy-trust --test filter` to exercise both sets.
