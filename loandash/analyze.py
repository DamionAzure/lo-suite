"""Read the Give Me Some Credit CSV, answer three questions with SQL, print JSON."""
import json
import sqlite3
import sys
from pathlib import Path

import pandas as pd

from explain import band_notes, small_group_notes
from model import score, train

COLUMNS = {
    "SeriousDlqin2yrs": "defaulted",
    "RevolvingUtilizationOfUnsecuredLines": "utilization",
    "NumberOfTime30-59DaysPastDueNotWorse": "late_30_59",
    "NumberOfTime60-89DaysPastDueNotWorse": "late_60_89",
    "NumberOfTimes90DaysLate": "late_90",
    "MonthlyIncome": "income",
}

QUESTIONS = {
    "Past late payments": """CASE
        WHEN late_30_59 IS NULL OR late_60_89 IS NULL OR late_90 IS NULL THEN '4. Unknown'
        WHEN late_90 > 0 THEN '3. 90+ days late'
        WHEN late_30_59 + late_60_89 > 0 THEN '2. 30-89 days late'
        ELSE '1. Never late' END""",
    "Credit usage": """CASE
        WHEN utilization IS NULL THEN '5. Missing'
        WHEN utilization <= 0.3 THEN '1. 0-30%'
        WHEN utilization <= 0.7 THEN '2. 30-70%'
        WHEN utilization <= 1.0 THEN '3. 70-100%'
        ELSE '4. Over 100%' END""",
    "Monthly income": """CASE
        WHEN income IS NULL THEN '5. Missing'
        WHEN income < 3000 THEN '1. Under 3k'
        WHEN income < 6000 THEN '2. 3k-6k'
        WHEN income < 10000 THEN '3. 6k-10k'
        ELSE '4. 10k+' END""",
}


def score_file(path, new):
    """For a file with no outcomes: learn from cs-training.csv beside it."""
    training = Path(path).with_name("cs-training.csv")
    if not training.exists():
        raise ValueError("No outcomes in this file. Put cs-training.csv in the same folder")
    scored, result = score(pd.read_csv(training), new)
    out = Path(path).with_name(Path(path).stem + "-scored.csv")
    scored.to_csv(out, index=False)

    rows = []
    for band, group in scored.groupby("risk_band"):
        label = f"Band {band:02}" + (" riskiest" if band == 1 else " safest" if band == 10 else "")
        rows.append([label, len(group), float(group["default_probability"].mean() * 100)])
    return {
        "headline": f"{len(scored):,} new borrowers scored | saved to {out.name}",
        "default_rate": result["average"],
        "model": (f"{result['name']}, tested on training data: AUC {result['auc']:.3f}. "
                  "Rates below are PREDICTIONS"),
        "sections": [{"title": "Predicted risk bands", "unit": "predicted default rate", "rows": rows,
                      "notes": ["These are model estimates: actual outcomes for this file are unknown."]}],
    }


def analyze(path):
    raw = df = pd.read_csv(path)
    missing = [c for c in COLUMNS if c not in df]
    if missing:
        raise ValueError("Missing columns: " + ", ".join(missing))
    if df["SeriousDlqin2yrs"].isna().all() and len(df):
        return score_file(path, raw)
    df = df[list(COLUMNS)].rename(columns=COLUMNS).dropna(subset=["defaulted"])
    if df.empty:
        raise ValueError("The file has no usable rows")
    late = ["late_30_59", "late_60_89", "late_90"]
    df[late] = df[late].mask(df[late] >= 96)  # 96 and 98 are special codes

    con = sqlite3.connect(":memory:")
    df.to_sql("loans", con, index=False)
    sections = []
    for title, case in QUESTIONS.items():
        rows = con.execute(
            f"SELECT {case} AS grp, COUNT(*), 100.0 * AVG(defaulted) "
            "FROM loans GROUP BY grp ORDER BY grp").fetchall()
        sections.append({"title": title, "unit": "default rate", "rows": rows,
                         "notes": small_group_notes(rows)})
    model = train(raw)
    sections.append({"title": f"ML risk bands on {model['tested']:,} unseen borrowers",
                     "unit": "default rate", "rows": model["bands"],
                     "notes": band_notes(model["bands"], model["predicted"])})
    summary = (f"{model['name']}: AUC {model['auc']:.3f}, KS {model['ks']:.3f}. "
               f"Riskiest 20% hold {model['top20_share']:.0f}% of defaults")
    average = float(df["defaulted"].mean() * 100)
    return {"headline": f"{len(df)} borrowers | {average:.2f}% defaulted", "default_rate": average,
            "sections": sections, "model": summary}


if __name__ == "__main__":
    try:
        print(json.dumps(analyze(sys.argv[1])))
    except Exception as e:
        sys.exit(f"{type(e).__name__}: {e}")
