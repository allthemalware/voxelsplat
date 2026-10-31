# Benchmarks

Reproduce with `python3 tools/bench_corpus.py [--iterations N]` from
the repository root. It generates procedural UV-sphere scenes under
`target/bench-corpus/` (not committed), builds the CLI in release mode and runs
`voxelsplat-cli bench` on each. `solid_required` topology, 0.1 voxel size, default
iso render settings.

Baseline (5 iterations, median):

- Hardware: AMD FX-6300 six-core (6 logical CPUs), Linux 7.2.11
- Build profile: release

| scene | triangles | exposed cells | voxelize ms | render ms | peak RSS MB |
|---|---|---|---|---|---|
| sphere-small | 224 | 1112 | 3.9 | 0.8 | 36 |
| sphere-medium | 2208 | 4368 | 21.4 | 3.2 | 36 |
| sphere-large | 9024 | 17096 | 106.4 | 13.1 | 45 |
| sphere-xl | 25280 | 67640 | 559.2 | 53.6 | 167 |
| crowd-32 | 16896 | 36096 | 40.3 | 33.1 | 167 |

Peak RSS is the high-water mark of all benchmark child processes so far, so it
only grows down the table. Voxelization (SAT shell plus solid flood fill) dominates;
rendering is roughly an order of magnitude cheaper. Parts voxelize in parallel (one worker per part, output independent of thread
count), which cut crowd-32 from 150 ms to 40 ms; a single large part does not
benefit, so splitting one part's cell range is the next target. If the benchmark
is run right after a cargo rebuild, peak RSS also includes the build's children. No
throughput claims beyond these measurements are made.
