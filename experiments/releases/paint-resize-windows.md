# Windows first paint and resize latency

Measured December 12, 2026 on Windows 11 Pro build 26300, an AMD Ryzen 9
9950X, OpenGL, and 150% display scaling. Both probes were built in release
mode with Rust 1.95 and the locked dependencies. The baseline, `d992c1c`,
includes the graphics update and the v0.2.9 docs. The candidate is `aae55e7`,
the checked head of the viewport layout change. Its tree matches merge commit `c88eeac`. The comparison ran after that merge.

## Method

Each fixture and revision ran in three fresh, interleaved processes. The probe
opens a hidden native window at 900 × 700 logical points and alternates between
900 and 680 points wide for six resizes, allowing 250 ms to settle between
requests. Each measurement ends at the renderer's OpenGL readback of a frame
with the fixture heading visible. A pixel check confirms that the captured
heading area contains ink. Resize samples also record the time inside the
viewer UI call on the captured frame.

First-paint timing starts at the benchmark executable's entry point. The probe
uses the app's document and rendering code with a fresh viewer instance. It
excludes session handoff, process startup before Rust main, and display
compositor latency. Resize timing includes request delivery, layout, rendering,
and readback. The measurements reflect discrete width changes with Find closed.

## Results

All times are milliseconds. First paint uses the median of three processes.
Resize uses the median and the nearest-rank p95 of 18 requests per fixture and
revision. All 126 captures passed the heading check.

| Fixture | First paint before → after | Resize median before → after | Resize p95 before → after |
| --- | ---: | ---: | ---: |
| Ordinary 5 KiB | 135.4 → 141.9 | 4.1 → 4.1 | 4.6 → 4.5 |
| Rich 100 KiB | 190.4 → 158.6 | 20.7 → 20.9 | 24.4 → 45.0 |
| Dense 2 MiB | 713.3 → 423.3 | 481.8 → 253.7 | 506.2 → 361.2 |

For the dense fixture, median first-paint latency fell 41% and median resize
latency fell 47%. The viewer UI call on the resized frame still took 230.5 ms
median. Typical resize latency for the 100 KiB fixture stayed near 21 ms, with
one 45 ms candidate sample. The [raw samples](paint-resize-windows.csv) include
binary and fixture hashes, renderer, and capture dimensions.

## Reproduce

Build the same [paint and resize probe](../../examples/paint_resize_benchmark.rs)
with `cargo build --release --locked --example paint_resize_benchmark` in both
checkouts. Generate the fixtures with [generate.ps1](../architecture/fixtures/generate.ps1),
then run the [measurement script](measure-paint-resize.py).

```powershell
python experiments/releases/measure-paint-resize.py --baseline $BaselineExe --candidate $ViewportExe --fixtures $Fixtures --output windows.csv
```
