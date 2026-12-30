# loandash
A Rust (Vexlo) dashboard that runs a Python + SQL analysis of loan defaults.

Data: Kaggle "Give Me Some Credit", `cs-training.csv`.

## Architecture

### loandash: from CSV to dashboard

![loandash: from CSV to dashboard](docs/diagrams/flow.svg)

## Run
Copy this folder into your `lo-suite` checkout, next to `vexlo`. Needs Rust 1.85+, Python 3 and a GPU with Vulkan, Metal or DX12.

    pip install pandas scikit-learn
    cargo run --release -- path/to/cs-training.csv

Set the `PYTHON` environment variable to use a specific interpreter.
The script is found by its build-time location, so keep the folder where you built it.

The model (`model.py`) leaves out `age`. It is retrained on each run and tested on a random 20% holdout.

## Scoring new borrowers
Open a file whose `SeriousDlqin2yrs` column is blank, such as `cs-test.csv`, with `cs-training.csv` in the same folder. The ranked list is saved as `<name>-scored.csv`.
