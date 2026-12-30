# loandash: loan risk dashboard

[All parts](../DIAGRAMS.md)

## loandash: loan risk dashboard: what is in it

![loandash: loan risk dashboard: what is in it](../reference/loandash/00-map.svg)

**Trade-off:** The analysis stays in Python, so the Rust window needs a working Python beside it.

## Opening a file

![Opening a file](../reference/loandash/10-run.svg)

**Trade-off:** The window stays responsive, and the only contract between the two languages is the JSON.

## Two kinds of input file

![Two kinds of input file](../reference/loandash/11-paths.svg)

**Trade-off:** Scoring needs the training file in the same folder, and its rates are predictions, not results.
