# Countant

A native Vexlo window onto a live [VarLed](https://github.com/DamionAzure/VarLed) region: every variable with its type
and value, a fading marker on whatever just changed, and a detail pane with a graph for numbers. It only reads.

```
cargo run --release -p countant-vexlo -- [region] [--key KEY]
```

The VarLed library is found by itself (see `../menu/README.md`); `VARLED_LIB` overrides it. With no region name it opens the first it finds.
`VARLED_KEY` works in place of `--key`. Countant counts as an attached program, so it keeps a region with an idle
timeout alive while it is open.

| key | does |
| --- | --- |
| Up/Down, PgUp/PgDn, Home/End, click, wheel | select |
| `/` | filter by name (Enter keeps, Esc clears) |
| `[` `]` or Tab | switch region |
| `p` / `r` / `q` | pause / rescan regions / quit |

Tests: `cargo test -p countant-vexlo` (set `VARLED_LIB` to include the tests against the real library; without it they
pass without doing anything). Picture without a GPU: `cargo run -p countant-vexlo --example countant_shot -- out.ppm`.
