# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = [
#   "numpy==2.3.5",
#   "scipy==1.18.1",
#   "scikit-learn==1.10.0",
#   "lifelines==0.30.3",
#   "scoringrules==0.12.0",
# ]
# ///
"""Reference values for the stats crate, computed once with established packages.

Run from the repository root:

    uv run --script crates/stats/tests/fixtures/make.py

It writes reference.json beside this file. Every input is invented here from a fixed
seed, and stored with the values computed from it, so the Rust tests read both. Rerun
it only to add a case; a changed number means a package changed, and that is a review.
"""

import json
from importlib.metadata import version
from pathlib import Path

import lifelines
import numpy as np
import scipy
import scoringrules as sr
import sklearn
from lifelines import KaplanMeierFitter
from lifelines.utils import qth_survival_time
from scipy import optimize, stats
from sklearn.calibration import _sigmoid_calibration
from sklearn.isotonic import IsotonicRegression
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import brier_score_loss, log_loss, mean_pinball_loss

rng = np.random.default_rng(20261210)
out = {
    "made_by": "crates/stats/tests/fixtures/make.py",
    "packages": {
        name: version(name)
        for name in ["numpy", "scipy", "scikit-learn", "lifelines", "scoringrules"]
    },
}


def floats(a):
    return [float(x) for x in a]


def finite(v):
    return float(v) if np.isfinite(v) else None


def polish(theta, grad, hess):
    """A trust-region solve stops once the loss cannot fall further in floating point;
    a few plain Newton steps then bring the gradient down to rounding."""
    for _ in range(8):
        theta = theta - np.linalg.solve(hess(theta), grad(theta))
    assert np.max(np.abs(grad(theta))) < 1e-10, grad(theta)
    return theta


# ---------------------------------------------------------------------------
# Scores: Brier and log for named outcomes; pinball and the interval score for numbers.

outcome_cases = []
names = ["a", "b", "c"]
for k in [2, 2, 2, 3, 3, 3, 3]:
    p = rng.dirichlet(np.ones(k))
    labels = names[:k]
    y = labels[int(rng.integers(k))]
    probs = {n: float(v) for n, v in zip(labels, p)}
    outcome_cases.append(
        {
            "p": probs,
            "outcome": y,
            # Half the squared error summed over every outcome, as the kernel's ledger
            # does (issue #58): for two outcomes, (p - y) ** 2.
            "brier": float(
                brier_score_loss([y], [p], labels=labels, scale_by_half=True)
            ),
            "log": float(log_loss([y], [p], labels=labels)),
        }
    )

LEVELS = [0.1, 0.25, 0.5, 0.75, 0.9]
quantile_cases = []
for _ in range(6):
    centre, spread = rng.normal(10, 4), rng.uniform(1, 5)
    values = np.sort(stats.norm.ppf(LEVELS, centre, spread) + rng.normal(0, 0.3, 5))
    y = float(rng.normal(centre, spread * 1.5))
    pinball = np.mean(
        [mean_pinball_loss([y], [v], alpha=q) for q, v in zip(LEVELS, values)]
    )
    intervals = []
    for lo, hi in [(0, 4), (1, 3)]:
        alpha = 2 * LEVELS[lo]
        intervals.append(
            {
                "coverage": round(1 - alpha, 10),
                "score": float(sr.interval_score(y, values[lo], values[hi], alpha)),
            }
        )
    quantile_cases.append(
        {
            "points": [[q, float(v)] for q, v in zip(LEVELS, values)],
            "y": y,
            "pinball": float(pinball),
            "intervals": intervals,
        }
    )
out["scores"] = {"outcomes": outcome_cases, "quantiles": quantile_cases}

# ---------------------------------------------------------------------------
# Logistic regression: sum of log losses plus alpha / 2 times the squared weights, the
# intercept not penalised. Solved with scipy, and checked against scikit-learn.

n = 240
x = np.column_stack([rng.normal(0, 1, n), rng.uniform(0, 3, n), rng.binomial(1, 0.4, n)])
true_w, true_b = np.array([0.9, -0.7, 1.2]), 0.4
y = rng.uniform(size=n) < 1 / (1 + np.exp(-(x @ true_w + true_b)))


def logistic_fit(alpha):
    s = np.where(y, 1.0, -1.0)

    def loss(theta):
        z = x @ theta[1:] + theta[0]
        return np.sum(np.logaddexp(0, -s * z)) + 0.5 * alpha * theta[1:] @ theta[1:]

    def grad(theta):
        z = x @ theta[1:] + theta[0]
        r = -s * stats.logistic.cdf(-s * z)
        return np.concatenate([[r.sum()], x.T @ r + alpha * theta[1:]])

    def hess(theta):
        z = x @ theta[1:] + theta[0]
        w = stats.logistic.pdf(z)
        xa = np.column_stack([np.ones(len(z)), x])
        h = xa.T @ (xa * w[:, None])
        h[1:, 1:] += alpha * np.eye(3)
        return h

    res = optimize.minimize(
        loss, np.zeros(4), jac=grad, hess=hess, method="trust-exact", options={"gtol": 1e-12}
    )
    theta = polish(res.x, grad, hess)
    sk = LogisticRegression(alpha=alpha, tol=1e-12, max_iter=100000)
    sk.fit(x, y)
    assert np.allclose(sk.coef_[0], theta[1:], atol=1e-5), (sk.coef_, theta)
    assert abs(sk.intercept_[0] - theta[0]) < 1e-5
    return {"alpha": alpha, "intercept": float(theta[0]), "coefs": floats(theta[1:])}


out["logistic"] = {
    "x": [floats(row) for row in x],
    "y": [bool(v) for v in y],
    "fits": [logistic_fit(0.0), logistic_fit(1.0), logistic_fit(10.0)],
}

# ---------------------------------------------------------------------------
# Survival: Kaplan-Meier over reply delays, silence censored where reading stopped. And
# the timing fit: the chance of a reply inside the window, and the delay at fixed shares
# of the replies that came inside it.

n = 160
replies = rng.uniform(size=n) < 0.45
delay = rng.lognormal(np.log(6.0), 1.1, n)
read_until = rng.uniform(20, 90, n)
observed = replies & (delay <= read_until)
durations = np.round(np.where(observed, delay, read_until), 2)
kmf = KaplanMeierFitter().fit(durations, observed)
sf = kmf.survival_function_.iloc[:, 0]
window = 48.0
reply_by_window = 1 - float(kmf.predict(window))
knots = [float(durations[observed].min())]
for q in [0.1, 0.25, 0.5, 0.75, 0.9]:
    level = 1 - q * reply_by_window
    # A threshold this close to a step would make the test depend on rounding.
    assert np.min(np.abs(sf.values - level)) > 1e-9
    knots.append(float(qth_survival_time(level, sf)))
knots.append(float(durations[observed & (durations <= window)].max()))
levels = [0.88, 0.73, 0.62, 0.4]
assert all(np.min(np.abs(sf.values - s)) > 1e-9 for s in levels)
out["survival"] = {
    "durations": floats(durations),
    "observed": [bool(v) for v in observed],
    "timeline": floats(sf.index),
    "survival": floats(sf.values),
    # None where the curve never falls that far.
    "median": finite(kmf.median_survival_time_),
    "quantiles": [
        {"survival": s, "time": finite(qth_survival_time(s, sf))} for s in levels
    ],
    "window": window,
    "timing": {"reply": reply_by_window, "knots": knots},
}

# ---------------------------------------------------------------------------
# Calibration maps over shares of 40 runs from an overconfident forecaster.

CLIP = 1e-3
n = 300
raw = rng.integers(0, 41, n) / 40
logit = np.log(np.clip(raw, CLIP, 1 - CLIP) / (1 - np.clip(raw, CLIP, 1 - CLIP)))
truth = 1 / (1 + np.exp(-(0.6 * logit + 0.3)))
hit = rng.uniform(size=n) < truth

# Platt: soft targets, then the maximum-likelihood sigmoid on the logit of the share.
n_pos, n_neg = hit.sum(), (~hit).sum()
target = np.where(hit, (n_pos + 1) / (n_pos + 2), 1 / (n_neg + 2))


def platt_loss(ab):
    z = ab[0] * logit + ab[1]
    return np.sum(np.logaddexp(0, z) - target * z)


def platt_grad(ab):
    r = stats.logistic.cdf(ab[0] * logit + ab[1]) - target
    return np.array([r @ logit, r.sum()])


def platt_hess(ab):
    w = stats.logistic.pdf(ab[0] * logit + ab[1])
    return np.array([[w @ logit**2, w @ logit], [w @ logit, w.sum()]])


res = optimize.minimize(
    platt_loss, np.zeros(2), jac=platt_grad, hess=platt_hess, method="trust-exact", options={"gtol": 1e-12}
)
ab = polish(res.x, platt_grad, platt_hess)
big_a, big_b = _sigmoid_calibration(logit, hit)  # P = 1 / (1 + exp(A f + B))
assert abs(-big_a - ab[0]) < 1e-4 and abs(-big_b - ab[1]) < 1e-4, (big_a, big_b, ab)
grid = np.linspace(0, 1, 41)
out["platt"] = {
    "p": floats(raw),
    "y": [bool(v) for v in hit],
    "clip": CLIP,
    "a": float(ab[0]),
    "b": float(ab[1]),
}

iso = IsotonicRegression(y_min=0, y_max=1, out_of_bounds="clip").fit(raw, hit)
probe = np.concatenate([np.linspace(-0.1, 1.1, 49), [0.0125, 0.5, 0.9875]])
out["isotonic"] = {
    "p": floats(raw),
    "y": [bool(v) for v in hit],
    "at": floats(probe),
    "mapped": floats(iso.predict(probe)),
}

# Expected calibration error: ten equal bins, each weighted by its count.
bins = np.minimum((raw * 10).astype(int), 9)
ece = sum(
    (bins == b).sum() / n * abs(hit[bins == b].mean() - raw[bins == b].mean())
    for b in range(10)
    if (bins == b).any()
)
out["calibration_error"] = {"p": floats(raw), "y": [bool(v) for v in hit], "bins": 10, "value": float(ece)}

# ---------------------------------------------------------------------------
# Shrinking toward one anchor with weight 20 / (20 + scored forecasts).

shrink = []
for scored in [0, 1, 5, 20, 30, 120, 1000]:
    value, anchor = float(rng.uniform()), float(rng.uniform())
    w = 20 / (20 + scored)
    shrink.append({"value": value, "anchor": anchor, "scored": scored, "shrunk": w * anchor + (1 - w) * value})
out["shrink"] = shrink

# ---------------------------------------------------------------------------
# Resampling, percentile method. The Rust side draws from its own seeded generator, so
# these are matched to a tolerance, not to the last digit.

B = 400_000
runs = np.round(rng.gamma(2.0, 3.0, 40), 2)
boot = stats.bootstrap((runs,), np.mean, confidence_level=0.8, method="percentile", n_resamples=B, rng=rng)
out["bootstrap"] = {
    "values": floats(runs),
    "level": 0.8,
    "resamples": B,
    "low": float(boot.confidence_interval.low),
    "high": float(boot.confidence_interval.high),
}

# Paired gap: Brier scores of two behaviours on the same 60 forecasts.
truth = rng.uniform(0.1, 0.9, 60)
outcome = rng.uniform(size=60) < truth
weak = np.clip(truth + rng.normal(0, 0.25, 60), 0.01, 0.99)
strong = np.clip(truth + rng.normal(0, 0.08, 60), 0.01, 0.99)
brier_weak = (weak - outcome) ** 2
brier_strong = (strong - outcome) ** 2
gap = stats.bootstrap(
    (brier_weak, brier_strong),
    lambda a, b, axis: np.mean(a - b, axis=axis),
    paired=True,
    vectorized=True,
    confidence_level=0.9,
    method="percentile",
    n_resamples=B,
    rng=rng,
)
out["paired_gap"] = {
    "a": floats(brier_weak),
    "b": floats(brier_strong),
    "level": 0.9,
    "resamples": B,
    "low": float(gap.confidence_interval.low),
    "high": float(gap.confidence_interval.high),
}

# ---------------------------------------------------------------------------
# Adaptive conformal coverage (Gibbs and Candes 2021). The score of a past forecast is
# one minus the probability it gave what happened. At each step the threshold is the
# conformal quantile of the scores before it at level 1 - alpha_t; a miss is a score
# above it; alpha_{t+1} = alpha_t + step * (target - miss). The display threshold is
# the threshold after the last forecast, read as a probability and kept within 0 to 1.
# The forecaster is informative for the first 200 forecasts and guesses for the next 200.

TARGET, STEP = 0.2, 0.01
forecasts, scores = [], []
for t in range(400):
    p = float(rng.uniform(0.05, 0.95))
    happened = rng.uniform() < (p if t < 200 else 0.5)
    outcome = "yes" if happened else "no"
    forecasts.append({"p": {"yes": p, "no": 1 - p}, "outcome": outcome})
    scores.append(1 - (p if happened else 1 - p))


def conformal_quantile(past, alpha):
    n = len(past)
    k = int(np.ceil((1.0 - alpha) * (n + 1)))
    if k > n:
        return np.inf
    if k <= 0:
        return -np.inf
    return float(np.sort(past)[k - 1])


alpha, alphas, thresholds, missed = TARGET, [], [], []
for t, s in enumerate(scores):
    q = conformal_quantile(scores[:t], alpha)
    miss = 1.0 if s > q else 0.0
    alphas.append(alpha)
    thresholds.append(min(max(q, 0.0), 1.0))
    missed.append(bool(miss))
    alpha = alpha + STEP * (TARGET - miss)
final = min(max(conformal_quantile(scores, alpha), 0.0), 1.0)
out["conformal"] = {
    "target": TARGET,
    "step": STEP,
    "forecasts": forecasts,
    "scores": scores,
    "alpha": alphas,
    "threshold": thresholds,
    "missed": missed,
    "final_alpha": alpha,
    "display_threshold": final,
    "threshold_at_half": thresholds[200],
}

path = Path(__file__).with_name("reference.json")
path.write_text(json.dumps(out, indent=1) + "\n")
print(f"wrote {path}")
