# bench-data

The history of `main`'s instruction-count benchmarks, written by the `history` job of
`.github/workflows/bench.yml` with `scripts/bench_history.py`. Not code: do not branch from it.

- `runs/<sha>-<environment>.json`: one record per commit and environment, written once.
- `history.json`: every record in the order of main's first-parent history, which the
  dashboard (`docs/bench/index.html`, terrio.dev/bench/) reads.

The first two records (d195571, v0.14.2, and 612c09c) come from a local run with the
workflow's commands and Callgrind cache arguments; later ones from the scheduled workflow.
