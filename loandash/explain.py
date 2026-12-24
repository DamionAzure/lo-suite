"""Plain-language notes about results that could be misread."""
from math import sqrt


def band_notes(rows, predicted):
    """rows: [label, borrowers, actual rate %], riskiest first; predicted: rate % per band."""
    notes = ["Bands are ranked by PREDICTED risk; the bars show what ACTUALLY happened."]
    odd = []
    for i in range(len(rows) - 1):
        (_, n1, r1), (_, n2, r2) = rows[i], rows[i + 1]
        if r2 <= r1:
            continue
        d1, d2 = round(n1 * r1 / 100), round(n2 * r2 / 100)
        pooled = (d1 + d2) / (n1 + n2)
        z = (r2 - r1) / 100 / sqrt(pooled * (1 - pooled) * (1 / n1 + 1 / n2))
        verdict = "likely chance" if z < 2 else "more than chance usually explains"
        odd.append((z, f"Band {i + 2:02} beat Band {i + 1:02}: {d2} vs {d1} defaults "
                       f"(predicted {predicted[i + 1]:.1f}% vs {predicted[i]:.1f}%), {verdict}."))
    if not odd:
        notes.append("Actual rates never rise from one band to the next safer one.")
    else:
        odd.sort(key=lambda item: -item[0])
        notes += [text for _, text in odd[:3]]
        if len(odd) > 3:
            notes.append(f"{len(odd) - 3} smaller out-of-order pairs not listed.")
    return notes


def small_group_notes(rows, minimum=30):
    return [f"'{label[3:]}' has only {n} borrowers, so its rate is unreliable."
            for label, n, _ in rows if n < minimum]
