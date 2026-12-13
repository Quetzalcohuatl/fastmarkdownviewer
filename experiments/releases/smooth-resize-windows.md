# Large-document resize on Windows

Measured December 13, 2026 on Windows 11 Pro build 26300 with an AMD Ryzen 9
9950X, OpenGL, and 150% display scaling. The baseline is main at `c88eeac`.
The candidate is `cf7bf81`. The same dense 2 MiB fixture and heading-pixel
readback method were used in [the earlier comparison](paint-resize-windows.md).

Each case used three fresh locked release processes. Isolated resizes
alternated between 680 and 900 logical points, with 250 ms to settle.
Rapid resizes stepped between those widths in 20-point increments, issuing
each resize after the preceding readback. The near-end run started one page
above the end of the document. Timing ends at OpenGL readback of a frame that
contains the fixture heading. The hidden native window excludes desktop
compositor delivery, and Find was closed during the timings.

## Dense 2 MiB fixture

| Case | Median resize | p95 resize | Under 50 ms |
| --- | ---: | ---: | ---: |
| Baseline, isolated | 269.8 ms | 305.5 ms | 0/18 |
| Candidate, isolated | 46.0 ms | 62.5 ms | 16/18 |
| Candidate, rapid | 45.7 ms | 46.5 ms | 66/66 |
| Candidate, rapid near the end | 46.3 ms | 49.7 ms | 65/66 |

Median time in the viewer UI call during isolated dense resizes fell from
246.8 ms to 7.6 ms. Median isolated resize stayed near 50 ms for the 5 KiB
control and near 47 ms for the 100 KiB control in both builds. Offscreen
chunks retain their earlier geometry until visited. Saved reading positions
use a Markdown source location so reopening can recover the same text when
the full document is measured at the new width.

[Isolated samples](smooth-resize-settled.csv) · [Rapid samples](smooth-resize-rapid.csv) ·
[Rapid samples near the end](smooth-resize-rapid-end.csv)

## Reproduce

Build [paint_resize_benchmark.rs](../../examples/paint_resize_benchmark.rs)
with `cargo build --release --locked --example paint_resize_benchmark` and
generate the same [fixtures](../architecture/fixtures/generate.ps1). Use the
[measurement runner](measure-paint-resize.py) for the comparisons.

```powershell
python experiments/releases/measure-paint-resize.py --baseline $Before --candidate $After --fixtures $Fixtures --output settled.csv
python experiments/releases/measure-paint-resize.py --candidate $After --fixtures $Fixtures --fixture stress-2m.md --mode rapid --output rapid.csv
python experiments/releases/measure-paint-resize.py --candidate $After --fixtures $Fixtures --fixture stress-2m.md --mode rapid-end --output rapid-end.csv
```
