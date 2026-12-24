"""Predict default risk. Models are compared on training data, then tested once."""
import numpy as np
import pandas as pd
from sklearn.ensemble import HistGradientBoostingClassifier
from sklearn.impute import SimpleImputer
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import roc_auc_score, roc_curve
from sklearn.model_selection import cross_val_score, train_test_split
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

TARGET = "SeriousDlqin2yrs"
LATE = ["NumberOfTime30-59DaysPastDueNotWorse",
        "NumberOfTime60-89DaysPastDueNotWorse",
        "NumberOfTimes90DaysLate"]
SEED = 42


def features(raw):
    """Clean the inputs the same way for training and scoring."""
    df = raw.copy()
    df[LATE] = df[LATE].mask(df[LATE] >= 96)  # special codes
    no_income = df["MonthlyIncome"].isna() | (df["MonthlyIncome"] == 0)
    df.loc[no_income, "DebtRatio"] = np.nan
    # age is left out: lending rules restrict how it can be used
    return df.drop(columns=[TARGET, "age", "Unnamed: 0"], errors="ignore")


def train(raw):
    labelled = raw.dropna(subset=[TARGET])
    X, y = features(labelled), labelled[TARGET].astype(int)
    X_train, X_test, y_train, y_test = train_test_split(
        X, y, test_size=0.2, stratify=y, random_state=SEED)

    models = {
        "Logistic regression": make_pipeline(
            SimpleImputer(strategy="median", add_indicator=True),
            StandardScaler(), LogisticRegression(max_iter=2000)),
        "Gradient boosting": HistGradientBoostingClassifier(
            learning_rate=0.05, max_leaf_nodes=15, min_samples_leaf=100,
            random_state=SEED),
    }
    cv = {name: cross_val_score(m, X_train, y_train, cv=5, scoring="roc_auc").mean()
          for name, m in models.items()}
    name = max(cv, key=cv.get)
    prob = models[name].fit(X_train, y_train).predict_proba(X_test)[:, 1]

    auc = roc_auc_score(y_test, prob)
    fpr, tpr, _ = roc_curve(y_test, prob)
    # Ten equal-sized groups, riskiest first
    order = np.argsort(-prob, kind="stable")
    bands, predicted = [], []
    for i, idx in enumerate(np.array_split(order, 10), 1):
        actual = y_test.to_numpy()[idx]
        label = f"Band {i:02}" + (" riskiest" if i == 1 else " safest" if i == 10 else "")
        bands.append([label, len(idx), float(actual.mean() * 100)])
        predicted.append(float(prob[idx].mean() * 100))
    top = np.array_split(order, 10)[:2]
    caught = y_test.to_numpy()[np.concatenate(top)].sum() / y_test.sum()
    return {"name": name, "cv": cv, "auc": float(auc), "ks": float(np.max(tpr - fpr)),
            "tested": len(y_test), "top20_share": float(caught * 100), "bands": bands, "predicted": predicted,
            "model": models[name], "X": X, "y": y}


def score(training, new):
    """Rank borrowers with unknown outcomes, riskiest first."""
    result = train(training)
    X, y = result["X"], result["y"]
    # The model has been tested; now let it learn from every labelled row
    model = result["model"].fit(X, y)
    ids = new["Unnamed: 0"] if "Unnamed: 0" in new else np.arange(1, len(new) + 1)
    scored = pd.DataFrame({
        "id": np.asarray(ids),
        "default_probability": model.predict_proba(features(new)[X.columns])[:, 1],
    }).sort_values("default_probability", ascending=False, kind="stable")
    scored["risk_band"] = np.arange(len(scored)) * 10 // len(scored) + 1
    result["average"] = float(y.mean() * 100)
    return scored, result
