# Wakebouy (Vexlo)

A native Vexlo version of the live view in [Wakebouy](https://github.com/DamionAzure/Wakebouy): SEND / CONSUMED /
RECLAIMED events from the ADS observer API, an events-per-second graph, a stamp log and send-to-consume latency.

```
cargo run --release -p wakebouy-vexlo -- [region_id] [--capacity N]
```

The ADS library (ABI 4) is found by itself (see `../menu/README.md`); `ADS_LIB` overrides it. Regions are listed for you;
the Windows listing has not been run yet, so pass the id if none shows up.
Observing switches event recording on for that region until the region is destroyed.

| key | does |
| --- | --- |
| `1` `2` `3` | hide/show SEND / CONSUMED / RECLAIMED |
| `/` | filter by key, fn, verb or type |
| Up/Down, PgUp/PgDn, End, wheel | scroll the log |
| `p` / `c` | pause / clear |
| `[` `]` or Tab, `r`, `q` | switch region, rescan, quit |

**Not ported** from the original: the Python server and browser dashboard, hash-chained log files on disk, scrutiny
mode, and `wakebouy_cli`.

Tests: `cargo test -p wakebouy-vexlo` (set `ADS_LIB` to include the tests against the real library; without it they
pass without doing anything). Picture without a GPU: `cargo run -p wakebouy-vexlo --example wakebouy_shot -- out.ppm`.
