"""Draws docs/maxsat-scores.png from runs/test.jsonl and runs/follow.jsonl.

usage: plot.py        (no arguments; needs numpy, pandas and matplotlib)

One panel per problem set. Dots are files, sorted by score; diamonds are means with a 95% bootstrap interval
over files (10,000 resamples). The 200 s series holds the files rerun in the follow-up and, for the scored
files that were not rerun, their 20 s score.
"""
import os

import matplotlib

matplotlib.use("Agg")
import analyze as an
import matplotlib.pyplot as plt
import numpy as np

OUT = os.path.join(an.HERE, "..", "..", "docs", "maxsat-scores.png")
SPIN, NUWLS, CPSAT, GREY = "#C2410C", "#1F4E79", "#6B6B6B", "#6B6B6B"
SERIES = [
    ("spinsat1", "SpinSAT\n20 s", SPIN, "o", True),
    ("spinsat200", "SpinSAT\n200 s", SPIN, "o", False),
    ("nuwls", "NuWLS\n20 s", NUWLS, "s", True),
    ("cpsat", "CP-SAT\n20 s", CPSAT, "^", True),
]
NAMES = {
    "A": "A: Evaluation files, no hard clauses",
    "B": "B: 2024 anytime files, hard clauses",
    "C": "C: delta-Max-E3SAT",
    "D": "D: frustrated loops",
}


def score_frames():
    """Score per file for the four plotted series, with the best known cost the write-up uses."""
    df = an.load("test.jsonl")
    cost = an.cost_table(df)
    planted = an.planted_costs([f for f in cost.index if f.startswith("D")])
    fo = an.load("follow.jsonl").set_index("file").cost.reindex(cost.index)
    best, _ = an.best_known(cost, df, planted, extra=fo)
    sc = an.scores(cost, best)
    rerun = an.load("follow.jsonl").file
    s200 = ((1 + best) / (1 + fo)).where(fo.notna(), 0.0)
    keep = ~cost.index.isin(rerun)
    s200[keep] = sc.spinsat1[keep]
    s200[best.isna()] = np.nan
    return {"spinsat1": sc.spinsat1, "spinsat200": s200, "nuwls": sc.nuwls, "cpsat": sc.cpsat}


def draw(frames):
    plt.rcParams.update({
        "font.size": 9, "axes.titlesize": 9, "axes.labelsize": 9, "legend.fontsize": 8,
        "xtick.labelsize": 7, "ytick.labelsize": 7, "axes.titlelocation": "left",
        "axes.spines.top": False, "axes.spines.right": False,
        "xtick.direction": "out", "ytick.direction": "out",
        "savefig.dpi": 400, "savefig.bbox": "tight",
    })
    fig, axs = plt.subplots(2, 2, figsize=(7.08, 5.0), sharey=True, sharex=True, layout="constrained")
    rng = np.random.default_rng(11)
    summary = []
    for ax, s in zip(axs.ravel(), "ABCD"):
        for k, (key, _, col, mk, filled) in enumerate(SERIES):
            y = frames[key]
            y = y[y.index.str.startswith(s)].dropna().sort_values().values
            xs = k - 0.30 + 0.36 * (np.arange(len(y)) / max(len(y) - 1, 1))
            ax.scatter(xs, y, s=9, marker=mk, facecolors=col if filled else "none", edgecolors=col,
                       linewidths=0.6, alpha=0.8, zorder=2)
            m = y.mean()
            lo, hi = np.percentile(y[rng.integers(0, len(y), size=(10000, len(y)))].mean(axis=1), [2.5, 97.5])
            ax.errorbar([k + 0.25], [m], yerr=[[m - lo], [hi - m]], fmt="D", ms=4, color=col,
                        mfc=col if filled else "white", elinewidth=1.1, capsize=2.5, zorder=3)
            summary.append((s, key, len(y), round(float(m), 3), round(float(lo), 3), round(float(hi), 3)))
        n = int(frames["spinsat1"][frames["spinsat1"].index.str.startswith(s)].notna().sum())
        ax.set_title(f"{NAMES[s]} (n = {n})")
        ax.set_xticks(range(len(SERIES)), [label for _, label, *_ in SERIES])
        ax.set_xlim(-0.6, len(SERIES) - 0.4)
        ax.set_ylim(-0.04, 1.04)
        ax.yaxis.grid(True, color="#DDDDDD", lw=0.5, zorder=0)
        ax.set_axisbelow(True)
    axs[1, 1].text(0.99, 0.02, "\u2191 higher = better", transform=axs[1, 1].transAxes, ha="right", va="bottom",
                   fontsize=8, color=GREY)
    fig.supylabel("Score per file: (1 + best known) / (1 + cost)", fontsize=9)
    fig.suptitle("SpinSAT's MaxSAT mode scores below NuWLS on every problem set, also with 10 times the time",
                 x=0.01, ha="left", fontsize=9)
    fig.supxlabel("Dots: one file each. Diamonds: mean with 95% bootstrap interval. Open marks: SpinSAT given 200 s.",
                  fontsize=8, x=0.01, ha="left", color=GREY)
    return fig, summary


def main():
    fig, summary = draw(score_frames())
    fig.savefig(OUT)
    plt.close(fig)
    for row in summary:
        print(*row)
    print("wrote", os.path.normpath(OUT))


if __name__ == "__main__":
    main()
